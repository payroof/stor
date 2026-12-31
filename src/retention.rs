//! Retention: what a server that runs for years forgets, so the database grows with what
//! is live and not with what ever happened.
//!
//! | Kept | For |
//! |---|---|
//! | paid orders, their payments, codes and access | for good: they are the records |
//! | orders that expired or failed with nothing paid | [`EXPIRED_KEEP_DAYS`] after their window |
//! | customers with no order, and their bags | [`CUSTOMER_KEEP_DAYS`] after they were last seen |
//! | customers with nothing at all (no bag, order or key) | [`IDLE_KEEP_DAYS`] after they were last seen |
//! | received webhooks (to answer repeats) | `received_events_days` |
//! | failed events | see [`crate::events`] |
//! | times to book that nobody bought ([`crate::commerce::hours`]) | a day after they came |
//! | seats of a block nobody has ([`crate::commerce::seats`]) | until the next pass |
//! | proofs and rate-limit counters | until they expire |
//!
//! Each pass deletes at most [`BATCH`] rows of a kind (and at most [`PASSES`] batches), each
//! batch in its own short transaction, so catching up after a long gap never holds the
//! writer for long. Every selection is by an index (see `migrations/0001_initial.sql`).
use crate::{App, time::now};

/// Days an order that expired or failed unpaid is kept after its window: longer than the
/// payment server retries a webhook, so a payment made in time still finds its order.
pub const EXPIRED_KEEP_DAYS: i64 = 30;
/// Days a customer with no order is kept after they were last seen.
pub const CUSTOMER_KEEP_DAYS: i64 = 30;
/// Days a customer who did nothing (no bag, no order, no access key) is kept: a visitor
/// costs a row, and rows are limited per store (`customers_per_store`), so empty ones go fast.
pub const IDLE_KEEP_DAYS: i64 = 1;
/// Seconds an anti-abuse record is kept after it expired.
const GRACE: i64 = 300;
/// Rows deleted per batch, and batches per kind per pass.
const BATCH: i64 = 500;
const PASSES: usize = 20;

/// One pass over everything that is forgotten. Returns the rows removed.
pub async fn tick(app: &App) -> anyhow::Result<u64> {
    let now = now();
    let day = 86_400;
    let mut removed = 0;
    removed += batches(app, "DELETE FROM altcha_replay WHERE rowid IN (SELECT rowid FROM altcha_replay WHERE expires_at<?1 LIMIT ?2)", now - GRACE).await?;
    removed += batches(app, "DELETE FROM rate_limits WHERE rowid IN (SELECT rowid FROM rate_limits WHERE expires_at<?1 LIMIT ?2)", now - GRACE).await?;
    removed += batches(app, "DELETE FROM received_events WHERE rowid IN (SELECT rowid FROM received_events WHERE received_at<?1 LIMIT ?2)", now - app.config.received_events_days * day).await?;
    removed += crate::events::prune(app).await?;
    removed += orders(app, now - EXPIRED_KEEP_DAYS * day).await?;
    removed += customers(app, now - CUSTOMER_KEEP_DAYS * day).await?;
    removed += batches(app, "DELETE FROM customers WHERE rowid IN (SELECT c.rowid FROM customers c WHERE c.seen_at<?1 AND c.access_hash IS NULL AND NOT EXISTS(SELECT 1 FROM carts k WHERE k.store_id=c.store_id AND k.customer_hash=c.id_hash) AND NOT EXISTS(SELECT 1 FROM orders o WHERE o.store_id=c.store_id AND o.customer_hash=c.id_hash) LIMIT ?2)", now - IDLE_KEEP_DAYS * day).await?;
    removed += batches(app, "DELETE FROM products WHERE rowid IN (SELECT p.rowid FROM products p WHERE p.parent IS NOT NULL AND p.active=0 AND p.sale_until IS NOT NULL AND p.sale_until<?1 AND NOT EXISTS(SELECT 1 FROM carts k WHERE k.store_id=p.store_id AND k.sku=p.sku) AND NOT EXISTS(SELECT 1 FROM allocations a WHERE a.store_id=p.store_id AND a.sku=p.sku) LIMIT ?2)", now - day).await?;
    removed += batches(app, "DELETE FROM products WHERE rowid IN (SELECT p.rowid FROM products p WHERE p.block<>'' AND p.sold=0 AND p.reserved=0 AND NOT EXISTS(SELECT 1 FROM carts k WHERE k.store_id=p.store_id AND k.sku=p.sku) AND NOT EXISTS(SELECT 1 FROM allocations a WHERE a.store_id=p.store_id AND a.sku=p.sku) AND NOT EXISTS(SELECT 1 FROM access_grants g WHERE g.store_id=p.store_id AND g.sku=p.sku) LIMIT ?2)", now).await?;
    Ok(removed)
}

/// Runs a `DELETE … LIMIT ?2` (bound `?1 = before`) until it removes less than a batch.
async fn batches(app: &App, sql: &'static str, before: i64) -> anyhow::Result<u64> {
    let mut removed = 0;
    for _ in 0..PASSES {
        let n = sqlx::query(sql)
            .bind(before)
            .bind(BATCH)
            .execute(&app.db)
            .await?
            .rows_affected();
        removed += n;
        if (n as i64) < BATCH {
            break;
        }
    }
    Ok(removed)
}

/// Orders that expired or failed with nothing paid into them and nothing left to tell of
/// them, whose window ended before `before`, with their addresses, quotes and stock holds.
async fn orders(app: &App, before: i64) -> anyhow::Result<u64> {
    macro_rules! dead {
        () => {
            "SELECT store_id,id FROM orders o
             WHERE status IN ('expired','failed') AND expires_at<?1
               AND NOT EXISTS(SELECT 1 FROM payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM stray_payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM sales_outbox h WHERE h.store_id=o.store_id AND h.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM event_outbox e WHERE e.store_id=o.store_id AND e.order_id=o.id)
             LIMIT ?2"
        };
    }
    let mut removed = 0;
    for _ in 0..PASSES {
        let mut tx = crate::db::write(&app.db).await?;
        sqlx::query(concat!(
            "DELETE FROM allocations WHERE (store_id,order_id) IN (",
            dead!(),
            ")"
        ))
        .bind(before)
        .bind(BATCH)
        .execute(&mut *tx)
        .await?;
        for sql in [
            concat!(
                "DELETE FROM order_addresses WHERE (store_id,order_id) IN (",
                dead!(),
                ")"
            ),
            concat!(
                "DELETE FROM order_quotes WHERE (store_id,order_id) IN (",
                dead!(),
                ")"
            ),
        ] {
            sqlx::query(sql)
                .bind(before)
                .bind(BATCH)
                .execute(&mut *tx)
                .await?;
        }
        let n = sqlx::query(concat!(
            "DELETE FROM orders WHERE (store_id,id) IN (",
            dead!(),
            ")"
        ))
        .bind(before)
        .bind(BATCH)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        removed += n;
        if (n as i64) < BATCH {
            break;
        }
    }
    Ok(removed)
}

/// Customers last seen before `before` who never ordered, and their bags.
async fn customers(app: &App, before: i64) -> anyhow::Result<u64> {
    macro_rules! gone {
        () => {
            "SELECT store_id,id_hash FROM customers c WHERE seen_at<?1
               AND NOT EXISTS(SELECT 1 FROM orders o WHERE o.store_id=c.store_id AND o.customer_hash=c.id_hash)
             LIMIT ?2"
        };
    }
    let mut removed = 0;
    for _ in 0..PASSES {
        let mut tx = crate::db::write(&app.db).await?;
        sqlx::query(concat!(
            "DELETE FROM carts WHERE (store_id,customer_hash) IN (",
            gone!(),
            ")"
        ))
        .bind(before)
        .bind(BATCH)
        .execute(&mut *tx)
        .await?;
        let n = sqlx::query(concat!(
            "DELETE FROM customers WHERE (store_id,id_hash) IN (",
            gone!(),
            ")"
        ))
        .bind(before)
        .bind(BATCH)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        removed += n;
        if (n as i64) < BATCH {
            break;
        }
    }
    Ok(removed)
}
