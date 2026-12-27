//! The Codes tab: a pool of per-unit deliveries (license keys, vouchers, links, seats).
//! The merchant adds rows; Stor reads them at every sync, hands one to each unit sold, and
//! writes the order into the row's Order cell.
//!
//! A code Stor assigned counts as taken from Stor's own record until a read that began
//! after the write has taken the tab in, so a code is never delivered twice between the
//! two, and from then on only the tab decides. The tab is optional and never made by
//! Stor: with it deleted, the products that had codes can't be sold.
use super::{
    Change, Source,
    sheet::{self, CodeRow, Tab, text},
};
use crate::{App, commerce::codes, stores::StoreId, time::now};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

/// Takes in the Codes tab (`tab`) as read from a read that began at `read_at`: its rows
/// replace the pool, and the assignments written before `read_at` are the tab's from now
/// on. Codes already there are left as they are, so only what changed is sealed again.
pub async fn publish(
    app: &App,
    store: &StoreId,
    tab: i64,
    rows: &[CodeRow],
    read_at: i64,
) -> anyhow::Result<()> {
    let hashed: Vec<(Vec<u8>, &CodeRow)> = rows
        .iter()
        .map(|row| (codes::hash(app, store, &row.code), row))
        .collect();
    let mut tx = crate::db::write(&app.db).await?;
    let known: HashMap<Vec<u8>, (String, String, i64)> =
        sqlx::query("SELECT hash,sku,order_id,row FROM codes WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("hash"),
                    (r.get("sku"), r.get("order_id"), r.get("row")),
                )
            })
            .collect();
    for (hash, row) in &hashed {
        match known.get(hash) {
            None => {
                sqlx::query(
                    "INSERT INTO codes(store_id,hash,sku,row,ciphertext,order_id)
                     VALUES(?,?,?,?,?,?)",
                )
                .bind(&store.0)
                .bind(hash)
                .bind(&row.sku)
                .bind(row.at as i64)
                .bind(codes::seal(app, store, hash, &row.code)?)
                .bind(&row.order)
                .execute(&mut *tx)
                .await?;
            }
            Some((sku, order, at))
                if *sku != row.sku || *order != row.order || *at != row.at as i64 =>
            {
                sqlx::query("UPDATE codes SET sku=?,row=?,order_id=? WHERE store_id=? AND hash=?")
                    .bind(&row.sku)
                    .bind(row.at as i64)
                    .bind(&row.order)
                    .bind(&store.0)
                    .bind(hash)
                    .execute(&mut *tx)
                    .await?;
            }
            Some(_) => {}
        }
    }
    let kept: HashSet<&Vec<u8>> = hashed.iter().map(|(hash, _)| hash).collect();
    for gone in known.keys().filter(|hash| !kept.contains(hash)) {
        sqlx::query("DELETE FROM codes WHERE store_id=? AND hash=?")
            .bind(&store.0)
            .bind(gone)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE stores SET codes_tab=?,codes_read_at=? WHERE id=?")
        .bind(tab)
        .bind(read_at)
        .bind(&store.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM code_outbox WHERE store_id=? AND written_at<?")
        .bind(&store.0)
        .bind(read_at)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// The sheet has no Codes tab (any more). The pool stays as it was read, for orders
/// already paid, but the products that have codes stop being sold. Returns how many
/// products those are.
pub async fn missing(app: &App, store: &StoreId) -> anyhow::Result<i64> {
    sqlx::query("UPDATE stores SET codes_tab=NULL WHERE id=? AND codes_tab IS NOT NULL")
        .bind(&store.0)
        .execute(&app.db)
        .await?;
    Ok(
        sqlx::query_scalar("SELECT COUNT(DISTINCT sku) FROM codes WHERE store_id=?")
            .bind(&store.0)
            .fetch_one(&app.db)
            .await?,
    )
}

/// Stores served per tick, and codes written per store.
const STORES: i64 = 20;
const BATCH: i64 = 100;
/// Seconds before a failed write is tried again.
const RETRY: i64 = 300;

/// Writes the order of each code assigned since into its row's Order cell, a batch per
/// store. The row is found by its code when writing, since rows move: the tab is read
/// whole first. A code no longer in the tab has nothing to write. A row someone else
/// already gave another order is left as it is. A store whose tab can't be written delays
/// only itself.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let stores = sqlx::query(
        "SELECT s.id,s.source_kind,s.source_id,s.codes_tab FROM stores s
         WHERE s.status='active' AND s.codes_tab IS NOT NULL
           AND EXISTS(SELECT 1 FROM code_outbox o
                      WHERE o.store_id=s.id AND o.written_at IS NULL AND o.next_attempt<=?)
         LIMIT ?",
    )
    .bind(now())
    .bind(STORES)
    .fetch_all(&app.db)
    .await?;
    for r in stores {
        let store = StoreId(r.get("id"));
        let Some(source) = app.source(r.get("source_kind")) else {
            continue;
        };
        let (id, tab): (String, i64) = (r.get("source_id"), r.get("codes_tab"));
        let waiting: Vec<(Vec<u8>, String)> = sqlx::query_as(
            "SELECT o.hash,o.order_id FROM code_outbox o JOIN orders d
               ON d.store_id=o.store_id AND d.id=o.order_id
             WHERE o.store_id=? AND o.written_at IS NULL AND o.next_attempt<=?
             ORDER BY d.created_at,o.sku LIMIT ?",
        )
        .bind(&store.0)
        .bind(now())
        .bind(BATCH)
        .fetch_all(&app.db)
        .await?;
        let written = match write(app, source, &id, tab, &store, &waiting).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(worker = "sync", operation = "codes", %error, "codes write pending");
                false
            }
        };
        // Recorded once the write is done, so only a read that began later counts it.
        for (hash, _) in &waiting {
            let query = if written {
                sqlx::query(
                    "UPDATE code_outbox SET written_at=? WHERE store_id=? AND hash=? AND written_at IS NULL",
                )
                .bind(now())
            } else {
                sqlx::query(
                    "UPDATE code_outbox SET next_attempt=? WHERE store_id=? AND hash=? AND written_at IS NULL",
                )
                .bind(now() + RETRY)
            };
            query.bind(&store.0).bind(hash).execute(&app.db).await?;
        }
    }
    Ok(())
}

async fn write(
    app: &App,
    source: &dyn Source,
    id: &str,
    tab: i64,
    store: &StoreId,
    waiting: &[(Vec<u8>, String)],
) -> anyhow::Result<()> {
    let rows = super::whole(source, id, tab, sheet::CODES_ROWS).await?;
    let table = Tab {
        id: tab,
        title: String::new(),
        rows,
    };
    let columns = table.table(&sheet::CODES)?;
    let order_column = columns
        .column("Order")
        .ok_or_else(|| anyhow::anyhow!("no Order column"))?;
    let at: HashMap<Vec<u8>, usize> = columns
        .filled()
        .filter_map(|i| {
            let code = columns.get(i, "Code");
            (!code.is_empty()).then(|| (codes::hash(app, store, code), i))
        })
        .collect();
    let changes: Vec<Change> = waiting
        .iter()
        .filter_map(|(hash, order)| {
            let row = *at.get(hash)?;
            let taken = columns.get(row, "Order");
            (taken.is_empty() || taken == order).then(|| Change::Write {
                tab,
                row,
                column: order_column,
                rows: vec![vec![text(order)]],
            })
        })
        .collect();
    if !changes.is_empty() {
        source.apply(id, &changes).await?;
    }
    Ok(())
}
