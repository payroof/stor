//! Events: telling the seller's own systems what happened. Stor implements no Telegram,
//! Discord or email: when the Payments tab names an `EVENTS` URL, each paid order, late
//! payment and order left for review is POSTed there as signed JSON, and whatever the
//! seller connects (a bot, a mailer, a script) takes it from there.
//!
//! An event is queued in the transaction that changes the order's status (see the
//! `event_order_status` trigger), only while the store has a URL. Its payload is made when
//! it is sent, from the order, so it never holds what changed since or what is the
//! buyer's alone (the codes and the delivery text). Delivery is signed as Payroof signs
//! webhooks, retried with exponential backoff for a day, and never blocks another store.
pub mod ssrf;
use crate::{App, commerce, crypto, payroof::signature, stores::StoreId, time::now};
use serde_json::{Value, json};
use sqlx::Row;
use std::{collections::BTreeMap, time::Duration};
use zeroize::Zeroizing;

/// How long an event is retried before it is given up on (and marked failed).
const HORIZON: i64 = 86_400;
/// How long a failed event is kept to be looked at.
const KEEP_FAILED: i64 = 30 * 86_400;
/// Events read in one tick.
const BATCH: i64 = 200;
/// Most events one store gets in a tick, so one busy store can't take a whole tick.
const PER_STORE: usize = 10;
/// Stores delivered to at once. One store's events go out one after another.
const PARALLEL: usize = 8;
/// Seconds one delivery may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Where a store's events secret is sealed.
pub fn aad(store: &StoreId) -> String {
    format!("stortop:v1:{}:events:secret", store.0)
}

/// Starts (or changes) the store's events: `url` and the signing `secret` (`whsec_…`),
/// both already checked, replace what was kept. Unchanged, nothing is written.
pub async fn publish(app: &App, store: &StoreId, url: &str, secret: &str) -> anyhow::Result<()> {
    let kept = sqlx::query("SELECT events_url,events_secret_ciphertext FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&app.db)
        .await?;
    if let (Some(kept_url), Some(sealed)) = (
        kept.get::<Option<String>, _>("events_url"),
        kept.get::<Option<String>, _>("events_secret_ciphertext"),
    ) && kept_url == url
        && crypto::open(&app.master, aad(store).as_bytes(), &sealed)
            .is_ok_and(|kept| *kept == secret.as_bytes())
    {
        return Ok(());
    }
    sqlx::query("UPDATE stores SET events_url=?,events_secret_ciphertext=? WHERE id=?")
        .bind(url)
        .bind(crypto::seal(
            &app.master,
            aad(store).as_bytes(),
            secret.as_bytes(),
        )?)
        .bind(&store.0)
        .execute(&app.db)
        .await?;
    Ok(())
}

/// Ends the store's events: none is queued from now on, and the ones waiting are given up
/// on rather than sent to an address the seller took away.
pub async fn disable(app: &App, store: &StoreId) -> anyhow::Result<()> {
    let mut tx = crate::db::write(&app.db).await?;
    let ended = sqlx::query(
        "UPDATE stores SET events_url=NULL,events_secret_ciphertext=NULL
         WHERE id=? AND events_url IS NOT NULL",
    )
    .bind(&store.0)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if ended > 0 {
        sqlx::query("UPDATE event_outbox SET failed_at=? WHERE store_id=? AND failed_at IS NULL")
            .bind(now())
            .bind(&store.0)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// What an event of `kind` says the order's status is.
fn status(kind: &str) -> anyhow::Result<&'static str> {
    Ok(match kind {
        "order.paid" => "delivered",
        "order.late_payment" => "late_payment",
        "order.manual_review" => "manual_review",
        _ => anyhow::bail!("unknown event {kind}"),
    })
}

/// The JSON body of an event, made from the order as it was bought. The buyer's codes
/// and the delivery text are not in it: they are the buyer's, and the seller has them in
/// the sheet. The access key is, for a paid order, as the seller's app is to check it.
pub async fn payload(
    app: &App,
    store: &StoreId,
    slug: &str,
    (id, kind, created_at): (&str, &str, i64),
    order: &str,
) -> anyhow::Result<String> {
    let o = sqlx::query(
        "SELECT o.created_at,o.items_json,o.chain,o.asset,o.expected_amount,o.transaction_id,
                o.access_ciphertext,c.view_json
         FROM orders o JOIN connections c ON c.store_id=o.store_id AND c.id=o.connection_id
         WHERE o.store_id=? AND o.id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&app.db)
    .await?;
    let asset: String = o.get("asset");
    let known = crate::payroof::client::display_assets(&serde_json::from_str(o.get("view_json"))?)
        .into_iter()
        .find(|a| a["id"] == asset.as_str());
    let decimals = known
        .as_ref()
        .and_then(|a| a["decimals"].as_u64())
        .unwrap_or(0) as usize;
    let token = known
        .as_ref()
        .and_then(|a| a["symbol"].as_str())
        .unwrap_or(&asset)
        .to_string();
    let atomic: String = o.get("expected_amount");
    let answers = commerce::ask::of_order(app, store, order).await?;
    let mut items = Vec::new();
    for item in serde_json::from_str::<Vec<Value>>(o.get("items_json"))? {
        let asked = item["sku"]
            .as_str()
            .and_then(|sku| answers.get(sku))
            .map_or(Ok(json!([])), serde_json::to_value)?;
        items.push(json!({
            "sku": item["sku"], "title": item["title"], "quantity": item["quantity"],
            "access": item["access"], "answers": asked,
        }));
    }
    let key = match o.get::<Option<String>, _>("access_ciphertext") {
        Some(sealed) if kind == "order.paid" => Some(commerce::access::open(
            app,
            store,
            &commerce::access::order_purpose(order),
            &sealed,
        )?),
        _ => None,
    };
    Ok(serde_json::to_string(&json!({
        "id": id, "type": kind, "created_at": crate::time::rfc(created_at), "store": slug,
        "order": {
            "id": order, "status": status(kind)?,
            "created_at": crate::time::rfc(o.get("created_at")),
            "items": items,
            "payment": {
                "chain": o.get::<String, _>("chain"), "asset": asset, "token": token,
                "amount": crate::source::history::decimal(&atomic, decimals),
                "amount_atomic": atomic,
                "transaction": o.get::<Option<String>, _>("transaction_id"),
            },
            "access_key": key.as_deref().map(String::as_str),
        },
    }))?)
}

/// An event due to be sent, with where.
struct Due {
    seq: i64,
    id: String,
    store: StoreId,
    slug: String,
    order: String,
    kind: String,
    created_at: i64,
    attempts: i64,
    url: String,
    secret: String,
}

/// Sends the events that are due. Stores are independent: one with a slow, failing or
/// broken endpoint delays only its own events. Within a store they go out oldest first, and
/// the first failed attempt ends its turn (the endpoint is likely down), so after a retry
/// events can arrive out of order: `created_at` and `id` say which came first.
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let now = now();
    sqlx::query("UPDATE event_outbox SET failed_at=? WHERE failed_at IS NULL AND created_at<=?")
        .bind(now)
        .bind(now - HORIZON)
        .execute(&app.db)
        .await?;
    sqlx::query("DELETE FROM event_outbox WHERE failed_at<=?")
        .bind(now - KEEP_FAILED)
        .execute(&app.db)
        .await?;
    let rows = sqlx::query(
        "SELECT e.seq,e.id,e.store_id,e.order_id,e.type,e.created_at,e.attempts,
                s.slug,s.events_url,s.events_secret_ciphertext
         FROM event_outbox e JOIN stores s ON s.id=e.store_id
         WHERE e.failed_at IS NULL AND e.next_attempt<=? AND s.status='active'
           AND s.events_url IS NOT NULL
         ORDER BY e.next_attempt,e.seq LIMIT ?",
    )
    .bind(now)
    .bind(BATCH)
    .fetch_all(&app.db)
    .await?;
    let mut stores: BTreeMap<String, Vec<Due>> = BTreeMap::new();
    for r in rows {
        let queue = stores.entry(r.get("store_id")).or_default();
        if queue.len() < PER_STORE {
            queue.push(Due {
                seq: r.get("seq"),
                id: r.get("id"),
                store: StoreId(r.get("store_id")),
                slug: r.get("slug"),
                order: r.get("order_id"),
                kind: r.get("type"),
                created_at: r.get("created_at"),
                attempts: r.get("attempts"),
                url: r.get("events_url"),
                secret: r.get("events_secret_ciphertext"),
            });
        }
    }
    let mut tasks = tokio::task::JoinSet::new();
    for queue in stores.into_values() {
        let app = app.clone();
        tasks.spawn(async move {
            for due in queue {
                match deliver(&app, &due).await {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(error) => {
                        tracing::error!(worker = "events", event = %due.id, %error, "event unreadable, marked failed")
                    }
                }
            }
        });
        while tasks.len() >= PARALLEL {
            tasks.join_next().await;
        }
    }
    tasks.join_all().await;
    Ok(())
}

/// One attempt. Whether the endpoint took the event; an error means the event itself
/// can't be read, which is not an outage: it is marked failed at once.
async fn deliver(app: &App, due: &Due) -> anyhow::Result<bool> {
    let made = async {
        let secret = crypto::open(&app.master, aad(&due.store).as_bytes(), &due.secret)?;
        let secret = Zeroizing::new(signature::decode_webhook_secret(std::str::from_utf8(
            &secret,
        )?)?);
        let body = payload(
            app,
            &due.store,
            &due.slug,
            (&due.id, &due.kind, due.created_at),
            &due.order,
        )
        .await?;
        Ok::<_, anyhow::Error>((secret, body))
    }
    .await;
    let (secret, body) = match made {
        Ok(made) => made,
        Err(error) => {
            sqlx::query("UPDATE event_outbox SET failed_at=? WHERE seq=?")
                .bind(now())
                .bind(due.seq)
                .execute(&app.db)
                .await?;
            return Err(error);
        }
    };
    let timestamp = now();
    let sent = async {
        let (http, url) = ssrf::client(&due.url, app.config.development, TIMEOUT).await?;
        // The answer's status is all that is read: its body never is.
        let response = http
            .post(url)
            .header("content-type", "application/json")
            .header("stor-event-id", &due.id)
            .header("stor-timestamp", timestamp)
            .header(
                "stor-signature",
                signature::sign_webhook(&*secret, timestamp, body.as_bytes()),
            )
            .body(body)
            .send()
            .await?;
        Ok::<_, anyhow::Error>(response.status().as_u16())
    }
    .await;
    let status = sent.as_ref().ok().copied();
    if status.is_some_and(|s| (200..300).contains(&s)) {
        sqlx::query("DELETE FROM event_outbox WHERE seq=?")
            .bind(due.seq)
            .execute(&app.db)
            .await?;
        return Ok(true);
    }
    let attempts = due.attempts + 1;
    let base = (10i64 << attempts.min(10)).min(14_400);
    let jitter = i64::from(u16::from_be_bytes(crypto::random::<2>()?)) % (base / 4 + 1);
    sqlx::query(
        "UPDATE event_outbox SET attempts=?,last_status=?,next_attempt=?,failed_at=? WHERE seq=?",
    )
    .bind(attempts)
    .bind(status)
    .bind(now() + base + jitter)
    .bind((now() >= due.created_at + HORIZON).then(now))
    .bind(due.seq)
    .execute(&app.db)
    .await?;
    tracing::warn!(worker = "events", event = %due.id, attempts, "event not delivered, will retry");
    Ok(false)
}
