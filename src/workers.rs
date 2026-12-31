//! The background workers `main` starts: payment windows, orders still without an address and
//! retention (`start`), source syncs and outboxes (`start_sync`) and events
//! (`start_events`). Each is a loop of bounded ticks that logs a failure and goes on.
use crate::{App, commerce::order::MapError, stores::StoreId};
use sqlx::Row;

/// Every second: orders whose deadline or hold end has passed, and orders whose payment
/// address is still being created. Once a minute: what is forgotten (see [`crate::retention`]).
async fn commerce_tick(app: &App, last_retention: &mut i64) -> anyhow::Result<()> {
    crate::commerce::payment::settle_due(app).await?;
    let rows = sqlx::query(
        "SELECT store_id,id,connection_id FROM orders WHERE status='creating' AND created_at<? LIMIT 10",
    )
    .bind(crate::time::now() - 30)
    .fetch_all(&app.db)
    .await?;
    for r in rows {
        let store = StoreId(r.get("store_id"));
        let id: String = r.get("id");
        let result = async {
            let c = crate::payroof::client::by_id(app, &store, r.get("connection_id")).await?;
            match crate::commerce::order::map(app, &store, &id, &c).await {
                Err(error @ MapError::Unavailable(_)) => {
                    anyhow::bail!("payment server unavailable: {error:?}")
                }
                Err(error) => crate::commerce::order::abandon(app, &store, &id, &c, &error).await,
                Ok(()) => Ok(()),
            }
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(worker = "commerce", operation = "map", %error, "order mapping pending");
        }
    }
    let now = crate::time::now();
    if now - *last_retention >= RETENTION_SECONDS {
        *last_retention = now;
        crate::retention::tick(app).await?;
    }
    Ok(())
}
/// Seconds between passes of the retention rules.
const RETENTION_SECONDS: i64 = 60;
pub fn start(app: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_retention = 0;
        loop {
            if let Err(error) = commerce_tick(&app, &mut last_retention).await {
                tracing::error!(worker = "commerce", %error, "worker tick unavailable");
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    })
}

/// Stores due for a sync, a few at a time and never one store twice at once. Then the
/// Orders and Access rows waiting to be appended, and the orders of codes waiting to be
/// written into the Codes tab.
async fn sync_tick(app: &App) -> anyhow::Result<()> {
    let due: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM stores WHERE status='active' AND next_sync<=? ORDER BY next_sync LIMIT 32",
    )
    .bind(crate::time::now())
    .fetch_all(&app.db)
    .await?;
    let mut tasks = tokio::task::JoinSet::new();
    for id in due {
        sqlx::query("UPDATE stores SET next_sync=? WHERE id=?")
            .bind(crate::time::now() + app.config.sync_seconds)
            .bind(&id)
            .execute(&app.db)
            .await?;
        let app = app.clone();
        tasks.spawn(async move {
            if let Err(error) = crate::source::sync(&app, &StoreId(id)).await {
                tracing::warn!(worker = "sync", %error, "source unavailable, last catalog kept");
            }
        });
        while tasks.len() >= 8 {
            tasks.join_next().await;
        }
    }
    tasks.join_all().await;
    crate::source::orders::tick(app).await?;
    crate::source::access::tick(app).await?;
    crate::source::codes::tick(app).await
}
pub fn start_sync(app: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Err(error) = sync_tick(&app).await {
                tracing::error!(worker = "sync", %error, "worker tick unavailable");
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    })
}

/// Every two seconds: the events due to be sent to the stores' own systems (see
/// [`crate::events`]).
pub fn start_events(app: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if let Err(error) = crate::events::tick(&app).await {
                tracing::error!(worker = "events", %error, "worker tick unavailable");
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    })
}
