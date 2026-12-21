//! The store's connection to its payment server, from the source's Payments URL and KEY.
//! A new URL or KEY registers a webhook with the server and becomes the active
//! connection. The previous one is retired but keeps its webhook secret, so its open
//! orders still settle.
use super::client;
use crate::{App, stores::StoreId};
use serde_json::{Value, json};
use sqlx::Row;

/// How long the server's view of its tokens is trusted before it is read again. Stores
/// sync every couple of minutes: asking the server each time would make it the busiest
/// thing Stor does for the least reason, since its tokens rarely change.
const VIEW_SECONDS: i64 = 15 * 60;

/// The server's current view of its tokens, connecting first when the URL or KEY changed.
/// An unchanged connection's view is reused for [`VIEW_SECONDS`].
pub async fn ensure(app: &App, store: &StoreId, url: &str, key: &str) -> anyhow::Result<Value> {
    let (origin, project) = client::server(app, url)?;
    let key_hash = crate::crypto::hash(key);
    let current = sqlx::query(
        "SELECT id,origin,project,key_hash,view_json,viewed_at FROM connections
         WHERE store_id=? AND status='active'",
    )
    .bind(&store.0)
    .fetch_optional(&app.db)
    .await?;
    let same = current.as_ref().filter(|c| {
        c.get::<String, _>("origin") == origin
            && c.get::<String, _>("project") == project
            && c.get::<Vec<u8>, _>("key_hash") == key_hash
    });
    let now = crate::time::now();
    if let Some(c) = same
        && now - c.get::<i64, _>("viewed_at") < VIEW_SECONDS
    {
        return Ok(serde_json::from_str(c.get("view_json"))?);
    }
    // Proves the key works for this project, and reads its tokens.
    let (_, view) = client::server_view(app, url, key).await?;
    if let Some(c) = same {
        sqlx::query("UPDATE connections SET view_json=?,viewed_at=? WHERE store_id=? AND id=?")
            .bind(view.to_string())
            .bind(now)
            .bind(&store.0)
            .bind(c.get::<String, _>("id"))
            .execute(&app.db)
            .await?;
        return Ok(view);
    }
    let id = crate::crypto::id("con_")?;
    let hook = crate::crypto::id("hook_")?;
    let webhook = client::call(
        app,
        &origin,
        key,
        reqwest::Method::POST,
        &format!("/v1/projects/{project}/webhooks"),
        Some(json!({
            "url": format!("{}/v1/webhooks/{hook}", app.config.origin.trim_end_matches('/')),
            // The server sends `orphaned` to whoever got the `seen` it retracts, unasked.
            "events": ["seen", "confirmed"]
        })),
    )
    .await
    .map_err(|_| anyhow::anyhow!("the KEY can't register payment notifications"))?;
    let webhook_id = webhook["id"]
        .as_str()
        .filter(|w| !w.is_empty() && w.len() <= 128)
        .ok_or_else(|| anyhow::anyhow!("invalid webhook"))?;
    let secret = webhook["secret"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("invalid webhook"))?;
    super::signature::decode_webhook_secret(secret)?;
    let mut tx = crate::db::write(&app.db).await?;
    // Same project, new key: the new webhook reports every order of the project, so
    // the previous one is removed instead of piling up on the server.
    let replaced = current
        .filter(|c| {
            c.get::<String, _>("origin") == origin && c.get::<String, _>("project") == project
        })
        .map(|c| c.get::<String, _>("id"));
    sqlx::query("UPDATE connections SET status='retired' WHERE store_id=? AND status='active'")
        .bind(&store.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO connections
         (store_id,id,origin,project,key_hash,access_ciphertext,webhook_id,webhook_ciphertext,
          hook_id,status,view_json,created_at,viewed_at)
         VALUES(?,?,?,?,?,?,?,?,?,'active',?,?,?)",
    )
    .bind(&store.0)
    .bind(&id)
    .bind(&origin)
    .bind(&project)
    .bind(key_hash)
    .bind(client::encrypt(app, store, &id, "access", key)?)
    .bind(webhook_id)
    .bind(client::encrypt(app, store, &id, "webhook", secret)?)
    .bind(&hook)
    .bind(view.to_string())
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Some(previous) = replaced {
        let old: Option<String> =
            sqlx::query_scalar("SELECT webhook_id FROM connections WHERE store_id=? AND id=?")
                .bind(&store.0)
                .bind(previous)
                .fetch_optional(&app.db)
                .await?;
        if let Some(old) = old {
            let _ = client::call(
                app,
                &origin,
                key,
                reqwest::Method::DELETE,
                &format!("/v1/projects/{project}/webhooks/{old}"),
                None,
            )
            .await;
        }
    }
    Ok(view)
}
