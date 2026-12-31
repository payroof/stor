//! The Orders tab: one row per product line of every paid order, appended once the
//! payment confirms, again when an order is left for the merchant to review, and one row
//! for each confirmed stray payment (another token or network) to refund. Stor never
//! rewrites a row there.
use super::{
    Change,
    sheet::{Cell, ORDERS, text},
};
use crate::{App, stores::StoreId, time::now};
use serde_json::Value;
use sqlx::Row;

/// Stores served per tick, and orders appended per store: what a sync pass may spend on
/// Orders however much is waiting.
const STORES: i64 = 20;
const BATCH: i64 = 100;
/// Seconds before a failed append is tried again, and before an order that can't be
/// written at all (it is logged) is tried again.
const RETRY: i64 = 300;
const POISON_RETRY: i64 = 3600;

/// Appends the paid orders waiting for each store's Orders tab, a batch per store. A store
/// whose tab can't be written, or an order that can't be turned into rows, delays only
/// itself.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let stores = sqlx::query(
        "SELECT s.id,s.source_kind,s.source_id,s.orders_tab FROM stores s
         WHERE s.status='active' AND s.orders_tab IS NOT NULL
           AND EXISTS(SELECT 1 FROM sales_outbox h WHERE h.store_id=s.id AND h.next_attempt<=?)
         LIMIT ?",
    )
    .bind(now())
    .bind(STORES)
    .fetch_all(&app.db)
    .await?;
    unclaimed(app).await?;
    for r in stores {
        let store = StoreId(r.get("id"));
        let Some(source) = app.source(r.get("source_kind")) else {
            continue;
        };
        let (id, tab): (String, i64) = (r.get("source_id"), r.get("orders_tab"));
        if let Err(error) = append(app, source, &store, &id, tab).await {
            tracing::warn!(worker = "sync", operation = "orders", %error, "orders append pending");
            sqlx::query(
                "UPDATE sales_outbox SET next_attempt=? WHERE store_id=? AND next_attempt<=?",
            )
            .bind(now() + RETRY)
            .bind(&store.0)
            .bind(now())
            .execute(&app.db)
            .await?;
        }
    }
    Ok(())
}

/// Appends a row for each confirmed payment that fits no order, a batch per store.
async fn unclaimed(app: &App) -> anyhow::Result<()> {
    let stores = sqlx::query(
        "SELECT s.id,s.slug,s.source_kind,s.source_id,s.orders_tab FROM stores s
         WHERE s.status='active' AND s.orders_tab IS NOT NULL
           AND EXISTS(SELECT 1 FROM unclaimed_payments u WHERE u.store_id=s.id AND u.confirmed=1
                      AND u.written_at IS NULL AND u.next_attempt<=?)
         LIMIT ?",
    )
    .bind(now())
    .bind(STORES)
    .fetch_all(&app.db)
    .await?;
    for s in stores {
        let Some(source) = app.source(s.get("source_kind")) else {
            continue;
        };
        let (store, id): (String, String) = (s.get("id"), s.get("source_id"));
        let waiting = sqlx::query(
            "SELECT u.transfer,u.reference,u.chain,u.asset,u.amount,u.transaction_id,u.block_time,
                    c.view_json
             FROM unclaimed_payments u
             JOIN connections c ON c.store_id=u.store_id AND c.id=u.connection_id
             WHERE u.store_id=? AND u.confirmed=1 AND u.written_at IS NULL AND u.next_attempt<=?
             ORDER BY u.next_attempt,u.block_time LIMIT ?",
        )
        .bind(&store)
        .bind(now())
        .bind(BATCH)
        .fetch_all(&app.db)
        .await?;
        let written = async {
            let rows = waiting
                .iter()
                .map(|p| unclaimed_line(s.get("slug"), p))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let tab = s.get("orders_tab");
            let rows = super::arranged(source, &id, tab, &ORDERS, rows).await?;
            source.apply(&id, &[Change::Append { tab, rows }]).await
        }
        .await;
        if let Err(error) = &written {
            tracing::warn!(worker = "sync", operation = "orders", %error, "unclaimed payments pending");
        }
        for p in &waiting {
            sqlx::query(if written.is_ok() {
                "UPDATE unclaimed_payments SET written_at=? WHERE store_id=? AND transfer=?"
            } else {
                "UPDATE unclaimed_payments SET next_attempt=? WHERE store_id=? AND transfer=?"
            })
            .bind(if written.is_ok() {
                now()
            } else {
                now() + RETRY
            })
            .bind(&store)
            .bind(p.get::<String, _>("transfer"))
            .execute(&app.db)
            .await?;
        }
    }
    Ok(())
}
/// The row of a payment that fits no order: what arrived, and at which product's address.
fn unclaimed_line(slug: &str, p: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Vec<Cell>> {
    let asset: String = p.get("asset");
    let known = crate::payroof::client::display_assets(&serde_json::from_str(p.get("view_json"))?)
        .into_iter()
        .find(|a| a["id"] == asset.as_str())
        .unwrap_or_default();
    let decimals = known["decimals"].as_u64().unwrap_or(0) as usize;
    Ok(vec![
        Cell::Date(p.get("block_time")),
        text(""),
        text(crate::commerce::address::product(slug, p.get("reference")).unwrap_or_default()),
        text("No order asked for this amount: refund it, or give access"),
        Cell::Number(0.0),
        Cell::Number(
            decimal(p.get("amount"), decimals)
                .parse()
                .unwrap_or_default(),
        ),
        text(known["symbol"].as_str().unwrap_or(&asset)),
        text(known["network"].as_str().unwrap_or(p.get("chain"))),
        text("unclaimed payment"),
        text(p.get::<String, _>("transaction_id")),
        text(""),
    ])
}

/// One store's batch: the oldest orders waiting, appended in one change.
async fn append(
    app: &App,
    source: &dyn super::Source,
    store: &StoreId,
    id: &str,
    tab: i64,
) -> anyhow::Result<()> {
    let orders = sqlx::query(
        "SELECT h.order_id,h.status,h.transfer FROM sales_outbox h
         JOIN orders o ON o.store_id=h.store_id AND o.id=h.order_id
         WHERE h.store_id=? AND h.next_attempt<=? ORDER BY o.created_at,h.rowid LIMIT ?",
    )
    .bind(&store.0)
    .bind(now())
    .bind(BATCH)
    .fetch_all(&app.db)
    .await?;
    let (mut rows, mut written) = (Vec::new(), Vec::new());
    for o in &orders {
        let (order, status, transfer): (String, String, String) =
            (o.get("order_id"), o.get("status"), o.get("transfer"));
        match lines(app, store, &order, &status, &transfer).await {
            Ok(lines) => {
                rows.extend(lines);
                written.push((order, status, transfer));
            }
            Err(error) => {
                tracing::error!(worker = "sync", operation = "orders", %error, "order can't be written");
                sqlx::query(
                    "UPDATE sales_outbox SET next_attempt=?
                     WHERE store_id=? AND order_id=? AND status=? AND transfer=?",
                )
                .bind(now() + POISON_RETRY)
                .bind(&store.0)
                .bind(&order)
                .bind(&status)
                .bind(&transfer)
                .execute(&app.db)
                .await?;
            }
        }
    }
    if written.is_empty() {
        return Ok(());
    }
    let rows = super::arranged(source, id, tab, &ORDERS, rows).await?;
    let change = Change::Append { tab, rows };
    source.apply(id, std::slice::from_ref(&change)).await?;
    for (order, status, transfer) in &written {
        sqlx::query(
            "DELETE FROM sales_outbox WHERE store_id=? AND order_id=? AND status=? AND transfer=?",
        )
        .bind(&store.0)
        .bind(order)
        .bind(status)
        .bind(transfer)
        .execute(&app.db)
        .await?;
    }
    Ok(())
}

/// The order's rows for the moment it was `status` (paid, paid late, or left for the
/// merchant), or the one row of the stray payment `transfer` (`stray_payment`: the
/// product columns are empty and the amount, token and network are what arrived): `Date | Order | SKU | Product | Quantity | Amount | Token | Network |
/// Status | Transaction | Answers`. No delivery contents. The buyer's answers to the
/// product's questions are there, as `Question: answer` lines, and are data like every
/// cell Stor writes. Amounts are in the token's unit, as numbers the Stats formulas can
/// add up.
pub async fn lines(
    app: &App,
    store: &StoreId,
    order: &str,
    status: &str,
    transfer: &str,
) -> anyhow::Result<Vec<Vec<Cell>>> {
    let o = sqlx::query(
        "SELECT o.created_at,o.items_json,o.asset,o.transaction_id,c.view_json
         FROM orders o JOIN connections c ON c.store_id=o.store_id AND c.id=o.connection_id
         WHERE o.store_id=? AND o.id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&app.db)
    .await?;
    if status == "stray_payment" {
        return stray_line(app, store, order, transfer, &o).await;
    }
    let asset: String = o.get("asset");
    let view: Value = serde_json::from_str(o.get("view_json"))?;
    let known = crate::payroof::client::display_assets(&view)
        .into_iter()
        .find(|a| a["id"] == asset.as_str());
    let field = |key: &str| {
        known
            .as_ref()
            .and_then(|a| a[key].as_str())
            .unwrap_or(&asset)
            .to_string()
    };
    let decimals = known
        .as_ref()
        .and_then(|a| a["decimals"].as_u64())
        .unwrap_or(0) as usize;
    let items: Vec<Value> = serde_json::from_str(o.get("items_json"))?;
    let answers = crate::commerce::ask::of_order(app, store, order).await?;
    let mut rows = Vec::new();
    for item in &items {
        let quantity = item["quantity"].as_u64().unwrap_or(0);
        let total = match crate::commerce::order::unit_amount(item, &asset) {
            Some(unit) => crate::commerce::amount::multiply(unit, quantity as u32)?.to_string(),
            None => "0".into(),
        };
        rows.push(vec![
            Cell::Date(o.get("created_at")),
            text(order),
            text(item["sku"].as_str().unwrap_or_default()),
            text(item["title"].as_str().unwrap_or_default()),
            Cell::Number(quantity as f64),
            Cell::Number(decimal(&total, decimals).parse().unwrap_or(0.0)),
            text(field("symbol")),
            text(field("network")),
            text(status.replace('_', " ")),
            text(
                o.get::<Option<String>, _>("transaction_id")
                    .unwrap_or_default(),
            ),
            text(crate::commerce::ask::lines(
                item["sku"]
                    .as_str()
                    .and_then(|sku| answers.get(sku))
                    .map_or(&[][..], Vec::as_slice),
            )),
        ]);
    }
    Ok(rows)
}

/// The row of a stray payment: what arrived, in its own token and network (as exact units
/// when the payment server doesn't describe the token), and the transaction to refund.
async fn stray_line(
    app: &App,
    store: &StoreId,
    order: &str,
    transfer: &str,
    o: &sqlx::sqlite::SqliteRow,
) -> anyhow::Result<Vec<Vec<Cell>>> {
    let s = sqlx::query(
        "SELECT asset,chain,amount,transaction_id FROM stray_payments
         WHERE store_id=? AND order_id=? AND transfer=? AND confirmed=1",
    )
    .bind(&store.0)
    .bind(order)
    .bind(transfer)
    .fetch_one(&app.db)
    .await?;
    let asset: String = s.get("asset");
    let view: Value = serde_json::from_str(o.get("view_json"))?;
    let known = crate::payroof::client::display_assets(&view)
        .into_iter()
        .find(|a| a["id"] == asset.as_str());
    let field = |key: &str| {
        known
            .as_ref()
            .and_then(|a| a[key].as_str())
            .map(str::to_string)
    };
    let decimals = known
        .as_ref()
        .and_then(|a| a["decimals"].as_u64())
        .unwrap_or(0) as usize;
    let amount: String = s.get("amount");
    Ok(vec![vec![
        Cell::Date(o.get("created_at")),
        text(order),
        text(""),
        text("Payment in another token or network: refund it"),
        Cell::Number(0.0),
        Cell::Number(decimal(&amount, decimals).parse().unwrap_or(0.0)),
        text(field("symbol").unwrap_or_else(|| asset.clone())),
        text(field("network").unwrap_or_else(|| s.get::<String, _>("chain"))),
        text("stray payment"),
        text(s.get::<String, _>("transaction_id")),
        text(""),
    ]])
}

/// An exact decimal from a smallest-unit integer: ("1500000", 6) is "1.5".
pub fn decimal(atomic: &str, decimals: usize) -> String {
    if decimals == 0 {
        return atomic.to_string();
    }
    let padded = format!("{atomic:0>width$}", width = decimals + 1);
    let (whole, fraction) = padded.split_at(padded.len() - decimals);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{fraction}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts_are_exact_decimals() {
        assert_eq!(decimal("1500000", 6), "1.5");
        assert_eq!(decimal("1", 18), "0.000000000000000001");
        assert_eq!(decimal("2000", 3), "2");
        assert_eq!(decimal("0", 6), "0");
        assert_eq!(decimal("123", 0), "123");
    }
}
