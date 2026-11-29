//! The Access tab: who holds access. It is the record Stor answers access checks from.
//! Paid orders' grants are appended to it. What the merchant changes there (a ticked
//! Revoked, another Until, a deleted or hand-written row) takes effect at the next read.
//!
//! A grant Stor appended counts from Stor's own record until a read that began after
//! the append has taken the tab in, so a sale is never lost between the two, and from
//! then on only the tab decides.
use super::{
    Change,
    sheet::{self, Cell, Grant},
};
use crate::{
    App,
    commerce::access::{self, GRANTS},
    stores::StoreId,
    time::now,
};
use sha2::{Digest, Sha256};
use sqlx::Row;
use zeroize::Zeroizing;

/// Takes in the Access tab as read from a read that began at `read_at`: its grants
/// replace the last ones when they changed, and the grants appended before `read_at`
/// are the tab's from now on.
pub async fn publish(
    app: &App,
    store: &StoreId,
    grants: &[Grant],
    read_at: i64,
) -> anyhow::Result<()> {
    let mut digest = Sha256::new();
    for grant in grants {
        let line = Zeroizing::new(serde_json::to_vec(&(
            grant.key.as_str(),
            &grant.sku,
            grant.starts_at,
            grant.ends_at,
            &grant.order,
        ))?);
        digest.update(&*line);
        digest.update(b"\n");
    }
    let digest = digest.finalize().to_vec();
    let mut tx = crate::db::write(&app.db).await?;
    let last: Option<Vec<u8>> = sqlx::query_scalar("SELECT access_digest FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&mut *tx)
        .await?;
    if last.as_deref() != Some(digest.as_slice()) {
        sqlx::query("DELETE FROM access_grants WHERE store_id=?")
            .bind(&store.0)
            .execute(&mut *tx)
            .await?;
        for (row, grant) in grants.iter().enumerate() {
            sqlx::query(
                "INSERT INTO access_grants
                 (store_id,row,key_hash,key_ciphertext,sku,starts_at,ends_at,order_id)
                 VALUES(?,?,?,?,?,?,?,?)",
            )
            .bind(&store.0)
            .bind(row as i64)
            .bind(access::hash(&grant.key))
            .bind(access::seal(app, store, GRANTS, &grant.key)?)
            .bind(&grant.sku)
            .bind(grant.starts_at)
            .bind(grant.ends_at)
            .bind(&grant.order)
            .execute(&mut *tx)
            .await?;
        }
    }
    sqlx::query("UPDATE stores SET access_digest=?,access_read_at=? WHERE id=?")
        .bind(&digest)
        .bind(read_at)
        .bind(&store.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM access_outbox WHERE store_id=? AND appended_at<?")
        .bind(&store.0)
        .bind(read_at)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// The rows a recreated Access tab starts with: every grant Stor knows to be in the tab
/// (as last read, and appended since). Grants still waiting are appended after it.
pub async fn known(app: &App, store: &StoreId) -> anyhow::Result<Vec<Vec<Cell>>> {
    let titles = titles(app, store).await?;
    let mut rows = Vec::new();
    for r in sqlx::query(
        "SELECT key_ciphertext,sku,starts_at,ends_at,order_id FROM access_grants
         WHERE store_id=? ORDER BY row",
    )
    .bind(&store.0)
    .fetch_all(&app.db)
    .await?
    {
        let grant = Grant {
            key: access::open(app, store, GRANTS, r.get("key_ciphertext"))?,
            sku: r.get("sku"),
            starts_at: r.get("starts_at"),
            ends_at: r.get("ends_at"),
            order: r.get("order_id"),
        };
        rows.push(sheet::access_row(&grant, title(&titles, &grant.sku)));
    }
    for order in sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT order_id FROM access_outbox WHERE store_id=? AND appended_at IS NOT NULL",
    )
    .bind(&store.0)
    .fetch_all(&app.db)
    .await?
    {
        rows.extend(order_rows(app, store, &order, true).await?);
    }
    Ok(rows)
}

/// Appends the grants waiting for each store's Access tab, a batch per store.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let stores = sqlx::query(
        "SELECT DISTINCT s.id,s.source_kind,s.source_id,s.access_tab FROM access_outbox a
         JOIN stores s ON s.id=a.store_id
         WHERE a.appended_at IS NULL AND a.next_attempt<=? AND s.status='active'
           AND s.access_tab IS NOT NULL LIMIT 20",
    )
    .bind(now())
    .fetch_all(&app.db)
    .await?;
    for r in stores {
        let store = StoreId(r.get("id"));
        let Some(source) = app.source(r.get("source_kind")) else {
            continue;
        };
        let orders: Vec<String> = sqlx::query_scalar(
            "SELECT a.order_id FROM access_outbox a
             JOIN orders o ON o.store_id=a.store_id AND o.id=a.order_id
             WHERE a.store_id=? AND a.appended_at IS NULL AND a.next_attempt<=?
             GROUP BY a.order_id ORDER BY MIN(o.created_at) LIMIT 100",
        )
        .bind(&store.0)
        .bind(now())
        .fetch_all(&app.db)
        .await?;
        let mut rows = Vec::new();
        for order in &orders {
            rows.extend(order_rows(app, &store, order, false).await?);
        }
        let change = Change::Append {
            tab: r.get("access_tab"),
            rows,
        };
        let id: String = r.get("source_id");
        let appended = source
            .apply(&id, std::slice::from_ref(&change))
            .await
            .is_ok();
        // Recorded once the append is done, so only a read that began later counts it.
        let query = if appended {
            sqlx::query(
                "UPDATE access_outbox SET appended_at=?
                 WHERE store_id=? AND order_id IN (SELECT value FROM json_each(?)) AND appended_at IS NULL",
            )
            .bind(now())
        } else {
            sqlx::query(
                "UPDATE access_outbox SET next_attempt=?
                 WHERE store_id=? AND order_id IN (SELECT value FROM json_each(?)) AND appended_at IS NULL",
            )
            .bind(now() + 300)
        };
        query
            .bind(&store.0)
            .bind(serde_json::to_string(&orders)?)
            .execute(&app.db)
            .await?;
        if !appended {
            tracing::warn!(
                worker = "sync",
                operation = "access",
                "access append pending"
            );
        }
    }
    Ok(())
}

/// An order's grants as Access rows: those waiting, or (`appended`) those appended and
/// not in the tab as last read.
async fn order_rows(
    app: &App,
    store: &StoreId,
    order: &str,
    appended: bool,
) -> anyhow::Result<Vec<Vec<Cell>>> {
    let o =
        sqlx::query("SELECT access_ciphertext,items_json FROM orders WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(order)
            .fetch_one(&app.db)
            .await?;
    let key = access::open(
        app,
        store,
        &access::order_purpose(order),
        o.get::<Option<String>, _>("access_ciphertext")
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("order without a key"))?,
    )?;
    let items: Vec<serde_json::Value> = serde_json::from_str(o.get("items_json"))?;
    let mut rows = Vec::new();
    // An appended grant the last read took in is that read's row, as the merchant left it.
    for r in sqlx::query(
        "SELECT sku,starts_at,ends_at FROM access_outbox o
         WHERE store_id=? AND order_id=? AND (appended_at IS NOT NULL)=?
           AND NOT (appended_at IS NOT NULL AND EXISTS(SELECT 1 FROM access_grants g
               WHERE g.store_id=o.store_id AND g.order_id=o.order_id AND g.sku=o.sku))
         ORDER BY sku",
    )
    .bind(&store.0)
    .bind(order)
    .bind(appended)
    .fetch_all(&app.db)
    .await?
    {
        let grant = Grant {
            key: key.clone(),
            sku: r.get("sku"),
            starts_at: r.get("starts_at"),
            ends_at: r.get("ends_at"),
            order: order.into(),
        };
        let product = items
            .iter()
            .find(|item| item["sku"] == grant.sku.as_str())
            .and_then(|item| item["title"].as_str())
            .unwrap_or_default();
        rows.push(sheet::access_row(&grant, product));
    }
    Ok(rows)
}

async fn titles(app: &App, store: &StoreId) -> anyhow::Result<Vec<(String, String)>> {
    Ok(
        sqlx::query_as("SELECT sku,title FROM products WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&app.db)
            .await?,
    )
}
fn title<'a>(titles: &'a [(String, String)], sku: &str) -> &'a str {
    titles
        .iter()
        .find(|(s, _)| s == sku)
        .map_or("", |(_, title)| title)
}
