//! The History tab: one row per product line of every paid order, appended once the
//! payment confirms, and again when an order is left for the merchant to review. Stor
//! never rewrites a row there.
use super::{
    Change,
    sheet::{Cell, text},
};
use crate::{App, stores::StoreId, time::now};
use serde_json::Value;
use sqlx::Row;

/// Appends the paid orders waiting for each store's History tab, a batch per store.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let stores = sqlx::query(
        "SELECT DISTINCT s.id,s.source_kind,s.source_id,s.history_tab FROM history_outbox h
         JOIN stores s ON s.id=h.store_id
         WHERE h.next_attempt<=? AND s.status='active' AND s.history_tab IS NOT NULL LIMIT 20",
    )
    .bind(now())
    .fetch_all(&app.db)
    .await?;
    for r in stores {
        let store = StoreId(r.get("id"));
        let Some(source) = app.source(r.get("source_kind")) else {
            continue;
        };
        let orders = sqlx::query(
            "SELECT h.order_id,h.status FROM history_outbox h
             JOIN orders o ON o.store_id=h.store_id AND o.id=h.order_id
             WHERE h.store_id=? AND h.next_attempt<=? ORDER BY o.created_at,h.rowid LIMIT 100",
        )
        .bind(&store.0)
        .bind(now())
        .fetch_all(&app.db)
        .await?;
        let mut rows = Vec::new();
        for o in &orders {
            rows.extend(lines(app, &store, o.get("order_id"), o.get("status")).await?);
        }
        let change = Change::Append {
            tab: r.get("history_tab"),
            rows,
        };
        let id: String = r.get("source_id");
        let appended = source
            .apply(&id, std::slice::from_ref(&change))
            .await
            .is_ok();
        for o in &orders {
            let query = if appended {
                sqlx::query(
                    "DELETE FROM history_outbox WHERE store_id=? AND order_id=? AND status=?",
                )
            } else {
                sqlx::query(
                    "UPDATE history_outbox SET next_attempt=? WHERE store_id=? AND order_id=? AND status=?",
                )
                .bind(now() + 300)
            };
            query
                .bind(&store.0)
                .bind(o.get::<String, _>("order_id"))
                .bind(o.get::<String, _>("status"))
                .execute(&app.db)
                .await?;
        }
        if !appended {
            tracing::warn!(
                worker = "sync",
                operation = "history",
                "history append pending"
            );
        }
    }
    Ok(())
}

/// The order's rows for the moment it was `status` (paid, paid late, or left for the
/// merchant): `Date | Order | SKU | Product | Quantity | Amount | Token | Network |
/// Status | Transaction | Answers`. No delivery contents. The buyer's answers to the
/// product's questions are there, as `Question: answer` lines, and are data like every
/// cell Stor writes. Amounts are in the token's unit, as numbers the Stats formulas can
/// add up.
pub async fn lines(
    app: &App,
    store: &StoreId,
    order: &str,
    status: &str,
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
        let total = match item["unit_amount"].as_str() {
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
