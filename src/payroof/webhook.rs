//! `POST /v1/webhooks/{hook}`: a signed report of a transfer, applied to its order.
use crate::{
    App,
    commerce::payment::{self, Block, State, Transfer},
    http::error::{Error, Result},
    stores::StoreId,
};
use axum::{
    body::Bytes,
    extract::{Path, State as AppState},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use sqlx::Row;
/// A webhook body: a transfer and the event that reports it (`seen`, `confirmed`, or
/// `orphaned` when a reorg takes back a `seen` one). Fields the server adds later are
/// ignored, since the signature already vouches for the whole body.
#[derive(Deserialize)]
pub struct Event {
    pub id: String,
    pub event: State,
    pub project: String,
    pub reference: String,
    pub chain: String,
    pub asset: String,
    pub address: String,
    #[serde(default)]
    pub from: Option<String>,
    pub transfer: String,
    pub transaction: String,
    pub amount: String,
    pub block: Block,
}
pub async fn receive(
    AppState(app): AppState<App>,
    Path(hook): Path<String>,
    h: HeaderMap,
    body: Bytes,
) -> Result<StatusCode> {
    let c = sqlx::query(
        "SELECT c.store_id,c.id,c.origin,c.project,c.webhook_ciphertext FROM connections c
         JOIN stores s ON s.id=c.store_id WHERE c.hook_id=? AND s.status='active'",
    )
    .bind(&hook)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(Error::not_found)?;
    let store = StoreId(c.get("store_id"));
    let connection: String = c.get("id");
    let timestamp: i64 = h
        .get("payroof-timestamp")
        .and_then(|s| s.to_str().ok())
        .ok_or_else(Error::unauthorized)?
        .parse()
        .map_err(|_| Error::unauthorized())?;
    let signature = h
        .get("payroof-signature")
        .and_then(|s| s.to_str().ok())
        .ok_or_else(Error::unauthorized)?;
    let secret = crate::crypto::open(
        &app.master,
        super::client::aad(&store, &connection, "webhook").as_bytes(),
        c.get("webhook_ciphertext"),
    )?;
    let key = super::signature::decode_webhook_secret(
        std::str::from_utf8(&secret).map_err(|_| Error::internal())?,
    )?;
    super::signature::verify_webhook(&key, timestamp, &body, signature, crate::time::now())
        .map_err(|_| Error::unauthorized())?;
    let event: Event = serde_json::from_slice(&body).map_err(|_| Error::bad("invalid_event"))?;
    if h.get("payroof-id").and_then(|s| s.to_str().ok()) != Some(&event.id)
        || event.project != c.get::<String, _>("project")
    {
        return Err(Error::bad("invalid_event"));
    }
    let (id, reference) = (event.id, event.reference);
    let transfer = Transfer {
        transfer: event.transfer,
        chain: event.chain,
        asset: event.asset,
        address: event.address,
        from: event.from,
        transaction: event.transaction,
        amount: event.amount,
        state: event.event,
        block: event.block,
    };
    transfer.checked()?;
    let mut tx = crate::db::write(&app.db).await?;
    let previous: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT body_hash FROM received_events WHERE store_id=? AND connection_id=? AND id=?",
    )
    .bind(&store.0)
    .bind(&connection)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(&body).to_vec();
    if let Some(previous) = previous {
        if previous != digest {
            return Err(Error::conflict("event_identity_collision"));
        }
        return Ok(StatusCode::NO_CONTENT);
    }
    // Any order of this project: a store that changed its key keeps one webhook per
    // project, and older orders settle through the newer one.
    let order: Option<String> = sqlx::query_scalar(
        "SELECT id FROM orders
         WHERE store_id=? AND reference=? AND connection_id IN
               (SELECT id FROM connections WHERE store_id=? AND origin=? AND project=?)",
    )
    .bind(&store.0)
    .bind(&reference)
    .bind(&store.0)
    .bind(c.get::<String, _>("origin"))
    .bind(c.get::<String, _>("project"))
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(order) = order
        && payment::apply(&app, &mut tx, &store, &order, &[transfer]).await? > 0
    {
        return Err(Error::bad("invalid_event"));
    }
    sqlx::query(
        "INSERT INTO received_events(store_id,connection_id,id,body_hash,received_at)
         VALUES(?,?,?,?,?)",
    )
    .bind(&store.0)
    .bind(&connection)
    .bind(&id)
    .bind(digest)
    .bind(crate::time::now())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
