//! Reconciliation: a webhook is not the only way Stor learns of a payment. Webhooks stop
//! being retried after a while, a server can be down when one is sent, and a reorg can
//! take back what one reported. So the orders that can still change are asked about: what
//! did their address receive? The answer is applied through the same
//! [`payment::apply`](crate::commerce::payment::apply) the webhooks use, which is
//! idempotent per transfer, so a poll and a webhook racing over one transfer can't
//! disagree. (A poll's answer can be a moment older than a webhook applied since: the
//! next poll corrects that.)
//!
//! Orders awaiting payment are asked about every minute. An expired one is asked about
//! every quarter hour, until `reconcile_days` after it expired, so a late payment is found.
//! Only [`PER_TICK`] orders are asked about in a tick, and a connection whose server
//! answers `429` is left alone for as long as it asks.
use super::client::{self, Connection};
use crate::{
    App,
    commerce::payment::{self, Transfer},
    stores::StoreId,
};
use serde::Deserialize;
use sqlx::Row;
use std::collections::{BTreeMap, HashSet};

/// Seconds between questions about an order that is awaiting payment, partly paid or seen.
const OPEN_SECONDS: i64 = 60;
/// Seconds between questions about an order whose window ended.
const LATE_SECONDS: i64 = 15 * 60;
/// Most orders asked about in one tick, over all stores.
const PER_TICK: i64 = 60;
/// Connections asked at once. One connection's orders are asked one after another.
const PARALLEL: usize = 8;
/// Most transfers the payment server lists for an order.
const MOST: usize = 1000;
/// How long a connection that answered `429` is left alone: at least, and at most.
const BACKOFF_MIN: i64 = 60;
const BACKOFF_MAX: i64 = 3600;

/// What the payment server answers: the transfers its address for the reference received.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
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

/// Asks about the orders that are due, a bounded number a tick.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let now = crate::time::now();
    let rows = sqlx::query(
        "SELECT o.store_id,o.connection_id,o.id FROM orders o
         JOIN stores s ON s.id=o.store_id
         JOIN connections c ON c.store_id=o.store_id AND c.id=o.connection_id
         WHERE s.status='active' AND o.address IS NOT NULL AND c.poll_after<=? AND (
               (o.status IN ('awaiting_payment','partial','seen') AND o.checked_at<=?)
            OR (o.status IN ('expired','manual_review') AND o.expires_at>? AND o.checked_at<=?))
         ORDER BY o.checked_at LIMIT ?",
    )
    .bind(now)
    .bind(now - OPEN_SECONDS)
    .bind(now - app.config.reconcile_days * 86400)
    .bind(now - LATE_SECONDS)
    .bind(PER_TICK)
    .fetch_all(&app.db)
    .await?;
    let mut due: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for r in rows {
        due.entry((r.get("store_id"), r.get("connection_id")))
            .or_default()
            .push(r.get("id"));
    }
    let mut tasks = tokio::task::JoinSet::new();
    for ((store, connection), orders) in due {
        let app = app.clone();
        tasks.spawn(async move { ask(&app, &StoreId(store), &connection, &orders).await });
        while tasks.len() >= PARALLEL {
            tasks.join_next().await;
        }
    }
    tasks.join_all().await;
    Ok(())
}

/// One connection's due orders. Stops when the server is limiting or failing.
async fn ask(app: &App, store: &StoreId, connection: &str, orders: &[String]) {
    let connection = match client::of_order(app, store, connection).await {
        Ok(connection) => connection,
        Err(_) => {
            tracing::warn!(worker = "reconcile", "payment connection unavailable");
            return;
        }
    };
    for order in orders {
        match reconcile(app, store, &connection, order).await {
            Ok(()) => {}
            Err(Fault::Limited(seconds)) => {
                let until = crate::time::now() + seconds.clamp(BACKOFF_MIN, BACKOFF_MAX);
                let _ =
                    sqlx::query("UPDATE connections SET poll_after=? WHERE store_id=? AND id=?")
                        .bind(until)
                        .bind(&store.0)
                        .bind(&connection.id)
                        .execute(&app.db)
                        .await;
                tracing::warn!(worker = "reconcile", "payment server is rate limiting");
                return;
            }
            Err(Fault::Unavailable(error)) => {
                tracing::warn!(worker = "reconcile", %error, "payment server unavailable");
                return;
            }
            Err(Fault::Invalid(error)) => {
                tracing::warn!(worker = "reconcile", %error, "payment server's answer refused");
            }
        }
    }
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
    // Marked first: a server that fails isn't asked again before the next turn.
    sqlx::query("UPDATE orders SET checked_at=? WHERE store_id=? AND id=?")
        .bind(crate::time::now())
        .bind(&store.0)
        .bind(order)
        .execute(&app.db)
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
