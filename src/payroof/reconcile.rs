//! Reconciliation: a webhook is not the only way Stor learns of a payment. Webhooks stop
//! being retried after a while, a server can be down when one is sent, and a reorg can
//! take back what one reported. So the orders that can still change are asked about: what
//! did their address receive? The answer is applied through the same
//! [`payment::apply`](crate::commerce::payment::apply) the webhooks use, which is
//! idempotent per transfer, so a poll and a webhook racing over one transfer can't
//! disagree. (A poll's answer can be a moment older than a webhook applied since: the
//! next poll corrects that.)
//!
//! # Schedule
//!
//! Every order that can still change has a `next_check` (see [`schedule`]); the others have
//! none and cost nothing, however many there are. After each question the next is set:
//!
//! | Order | Asked again |
//! |---|---|
//! | awaiting payment, partly paid, seen | after [`OPEN_SECONDS`] |
//! | expired, in review | after half its age, between [`LATE_MIN`] and [`LATE_MAX`] |
//! | expired for `reconcile_days` | never: a payment that late is the merchant's to find |
//! | paid, paid late, failed, or without an address | never |
//!
//! # Bounds
//!
//! A tick takes the [`CONNECTIONS`] whose oldest question is the most overdue, and asks
//! [`PER_CONNECTION`] orders of each, oldest first, one after another. A connection
//! whose server answers `429` is left alone for as long as it asks, so it neither costs
//! requests nor holds back the others. Every lookup is by `order_due`, so a tick costs the
//! same with a million orders waiting as with a hundred.
use super::client::{self, Connection};
use crate::{
    App,
    commerce::payment::{self, Transfer},
    stores::StoreId,
};
use serde::Deserialize;
use sqlx::Row;
use std::collections::HashSet;

/// Seconds between questions about an order that is awaiting payment, partly paid or seen.
pub const OPEN_SECONDS: i64 = 60;
/// Seconds between questions about an order whose window ended: half its age, at least
/// this and at most [`LATE_MAX`]. The longer ago it expired, the less likely it is paid.
pub const LATE_MIN: i64 = 15 * 60;
pub const LATE_MAX: i64 = 24 * 3600;
/// Connections asked at once per tick.
const CONNECTIONS: i64 = 8;
/// Most orders asked about in one tick for one connection (they are asked one after another).
const PER_CONNECTION: i64 = 60;
/// Most transfers the payment server lists for an order.
const MOST: usize = 1000;
/// How long a connection that answered `429` is left alone: at least, and at most.
const BACKOFF_MIN: i64 = 60;
const BACKOFF_MAX: i64 = 3600;

/// What the payment server answers: the transfers its address for the reference received.
/// Fields it adds later are ignored.
#[derive(Deserialize)]
struct Listing {
    project: String,
    reference: String,
    address: String,
    transfers: Vec<Transfer>,
}

/// Why an order couldn't be reconciled now.
enum Fault {
    /// The server asked to be left alone for this many seconds.
    Limited(i64),
    /// The server didn't answer well: its other orders would fare the same.
    Unavailable(anyhow::Error),
    /// The answer, or the order, wasn't what it should be.
    Invalid(anyhow::Error),
}

/// Sets when the order is next asked about, from its status now (see the module's table).
pub async fn schedule<'e>(
    db: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    reconcile_days: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE orders SET next_check=CASE
           WHEN address IS NULL THEN NULL
           WHEN status IN ('awaiting_payment','partial','seen') THEN ?1+?2
           WHEN status IN ('expired','manual_review') AND ?1<expires_at+?3
             THEN ?1+MIN(MAX((?1-expires_at)/2,?4),?5)
           ELSE NULL END
         WHERE store_id=?6 AND id=?7",
    )
    .bind(crate::time::now())
    .bind(OPEN_SECONDS)
    .bind(reconcile_days * 86400)
    .bind(LATE_MIN)
    .bind(LATE_MAX)
    .bind(&store.0)
    .bind(order)
    .execute(db)
    .await?;
    Ok(())
}

/// Asks about the orders that are due, a bounded number a tick.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let now = crate::time::now();
    let due: Vec<(String, String)> = sqlx::query_as(
        "SELECT store_id,id FROM (
           SELECT c.store_id,c.id,(SELECT MIN(o.next_check) FROM orders o
                  WHERE o.store_id=c.store_id AND o.connection_id=c.id
                    AND o.next_check IS NOT NULL) AS due
           FROM connections c JOIN stores s ON s.id=c.store_id
           WHERE s.status='active' AND c.poll_after<=?1)
         WHERE due<=?1 ORDER BY due LIMIT ?2",
    )
    .bind(now)
    .bind(CONNECTIONS)
    .fetch_all(&app.db)
    .await?;
    let mut tasks = tokio::task::JoinSet::new();
    for (store, connection) in due {
        let app = app.clone();
        tasks.spawn(async move {
            if let Err(error) = ask(&app, &StoreId(store), &connection).await {
                tracing::warn!(worker = "reconcile", %error, "orders not asked about");
            }
        });
    }
    tasks.join_all().await;
    Ok(())
}

/// One connection's due orders, oldest first. Stops when the server is limiting or failing.
async fn ask(app: &App, store: &StoreId, connection: &str) -> anyhow::Result<()> {
    let now = crate::time::now();
    let orders: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM orders
         WHERE store_id=?1 AND connection_id=?2 AND next_check<=?3 AND address IS NOT NULL AND (
               status IN ('awaiting_payment','partial','seen')
            OR (status IN ('expired','manual_review') AND expires_at>?4))
         ORDER BY next_check LIMIT ?5",
    )
    .bind(&store.0)
    .bind(connection)
    .bind(now)
    .bind(now - app.config.reconcile_days * 86400)
    .bind(PER_CONNECTION)
    .fetch_all(&app.db)
    .await?;
    if orders.is_empty() {
        return Ok(());
    }
    let connection = match client::of_order(app, store, connection).await {
        Ok(connection) => connection,
        Err(_) => {
            // Its orders can't be asked about, so they are left for a while, not retried
            // every tick.
            for order in &orders {
                schedule(&app.db, store, order, app.config.reconcile_days).await?;
            }
            anyhow::bail!("payment connection unavailable");
        }
    };
    for order in &orders {
        match reconcile(app, store, &connection, order).await {
            Ok(()) => {}
            Err(Fault::Limited(seconds)) => {
                let until = crate::time::now() + seconds.clamp(BACKOFF_MIN, BACKOFF_MAX);
                sqlx::query("UPDATE connections SET poll_after=? WHERE store_id=? AND id=?")
                    .bind(until)
                    .bind(&store.0)
                    .bind(&connection.id)
                    .execute(&app.db)
                    .await?;
                tracing::warn!(worker = "reconcile", "payment server is rate limiting");
                return Ok(());
            }
            Err(Fault::Unavailable(error)) => {
                tracing::warn!(worker = "reconcile", %error, "payment server unavailable");
                return Ok(());
            }
            Err(Fault::Invalid(error)) => {
                tracing::warn!(worker = "reconcile", %error, "payment server's answer refused");
            }
        }
    }
    Ok(())
}

/// Asks what the order's address received and applies it.
async fn reconcile(
    app: &App,
    store: &StoreId,
    connection: &Connection,
    order: &str,
) -> Result<(), Fault> {
    let invalid = |e: sqlx::Error| Fault::Invalid(e.into());
    let r = sqlx::query("SELECT reference,address FROM orders WHERE store_id=? AND id=?")
        .bind(&store.0)
        .bind(order)
        .fetch_one(&app.db)
        .await
        .map_err(invalid)?;
    // Scheduled first: a server that fails isn't asked again before the next turn.
    schedule(&app.db, store, order, app.config.reconcile_days)
        .await
        .map_err(invalid)?;
    let (reference, address): (String, Option<String>) = (r.get("reference"), r.get("address"));
    let listing = fetch(app, connection, &reference).await?;
    // Nothing outside the shape is trusted: the answer must be about this order.
    let listing: Listing = serde_json::from_value(listing).map_err(|e| Fault::Invalid(e.into()))?;
    let mut seen = HashSet::new();
    if listing.project != connection.project
        || listing.reference != reference
        || Some(&listing.address) != address.as_ref()
        || listing.transfers.len() > MOST
        || !listing.transfers.iter().all(|t| seen.insert(&t.transfer))
    {
        return Err(Fault::Invalid(anyhow::anyhow!(
            "transfers of another project, reference or address, or too many"
        )));
    }
    let mut tx = crate::db::write(&app.db).await.map_err(invalid)?;
    let refused = payment::apply(app, &mut tx, store, order, &listing.transfers)
        .await
        .map_err(|e| Fault::Invalid(anyhow::anyhow!("{}: {}", e.0, e.1)))?;
    // What the answer changed may change when the order is asked about next.
    schedule(&mut *tx, store, order, app.config.reconcile_days)
        .await
        .map_err(invalid)?;
    tx.commit().await.map_err(invalid)?;
    if refused > 0 {
        tracing::warn!(
            worker = "reconcile",
            refused,
            "transfers refused as invalid"
        );
    }
    Ok(())
}

/// The payment server's list of what the reference's address received.
async fn fetch(
    app: &App,
    connection: &Connection,
    reference: &str,
) -> Result<serde_json::Value, Fault> {
    client::allowed(app, &connection.origin).map_err(Fault::Invalid)?;
    let response = app
        .http
        .get(format!(
            "{}/v1/projects/{}/references/{reference}/transfers",
            connection.origin.trim_end_matches('/'),
            connection.project
        ))
        .bearer_auth(&*connection.token)
        .send()
        .await
        .map_err(|e| Fault::Unavailable(e.into()))?;
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let seconds = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        return Err(Fault::Limited(seconds.unwrap_or(0)));
    }
    // A reference the server doesn't know, or a key it no longer accepts, is about this
    // order or connection only; anything else is the server's.
    let status = response.status();
    if status.is_client_error() {
        return Err(Fault::Invalid(anyhow::anyhow!(
            "payment server answered {status}"
        )));
    }
    let response = response
        .error_for_status()
        .map_err(|e| Fault::Unavailable(e.into()))?;
    crate::fetch::json(response)
        .await
        .map_err(Fault::Unavailable)
}
