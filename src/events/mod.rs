//! Events: telling the seller's own systems what happened. Stor implements no Telegram,
//! Discord or email: when the Payments tab names an `EVENTS` URL, each paid order, late
//! payment, order left for review, stray payment (another token or network, to refund) and
//! unclaimed payment (it fits no order) is POSTed there as signed JSON, and whatever the
//! seller connects (a bot, a mailer, a script) takes it from there.
//!
//! An event is queued in the transaction that changes the order's status (see the
//! `event_order_status` trigger), only while the store has a URL. Its payload is made when
//! it is sent, from the order, so it never holds what changed since or what is the
//! buyer's alone (the codes and the delivery text). Delivery is signed as Payroof signs
//! webhooks, retried with exponential backoff for a day, and never blocks another store.
//! The queue is read by store and by sequence number, so its length costs nothing.
pub mod relay;
pub mod ssrf;
use crate::{App, commerce, crypto, payroof::signature, stores::StoreId, time::now};
use serde_json::{Value, json};
use sqlx::Row;
use std::time::Duration;
use zeroize::Zeroizing;

/// How long an event is retried before it is given up on (and marked failed).
const HORIZON: i64 = 86_400;
/// How long a failed event is kept to be looked at.
const KEEP_FAILED: i64 = 30 * 86_400;
/// Stores served in one tick, the ones waiting longest first.
const STORES: i64 = 32;
/// Most events one store gets in a tick, so one busy store can't take a whole tick.
const PER_STORE: i64 = 10;
/// Stores delivered to at once. One store's events go out one after another.
const PARALLEL: usize = 8;
/// Failed events forgotten per batch.
const PRUNE_BATCH: i64 = 500;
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
    sqlx::query(
        "UPDATE stores SET events_url=?,events_secret_ciphertext=?,events_after=0 WHERE id=?",
    )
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
        "UPDATE stores SET events_url=NULL,events_secret_ciphertext=NULL,events_after=0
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

/// What an event of `kind` says the order's status is. `None`: the order's own, as it is
/// when the event is sent (a stray payment doesn't change the order).
fn status(kind: &str) -> anyhow::Result<Option<&'static str>> {
    Ok(Some(match kind {
        "order.stray_payment" => return Ok(None),
        "order.paid" => "delivered",
        "order.late_payment" => "late_payment",
        "order.manual_review" => "manual_review",
        _ => anyhow::bail!("unknown event {kind}"),
    }))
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
    transfer: &str,
) -> anyhow::Result<String> {
    if kind == "payment.unclaimed" {
        return unclaimed(app, store, slug, (id, created_at), transfer).await;
    }
    let o = sqlx::query(
        "SELECT o.created_at,o.status,o.items_json,o.chain,o.asset,o.expected_amount,
                o.transaction_id,o.access_ciphertext,c.view_json
         FROM orders o JOIN connections c ON c.store_id=o.store_id AND c.id=o.connection_id
         WHERE o.store_id=? AND o.id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&app.db)
    .await?;
    let asset: String = o.get("asset");
    let view: Value = serde_json::from_str(o.get("view_json"))?;
    // A token's symbol and decimals as the payment server described it (else the asset id and 0).
    let describe = |asset: &str| {
        let known = crate::payroof::client::display_assets(&view)
            .into_iter()
            .find(|a| a["id"] == asset);
        (
            known
                .as_ref()
                .and_then(|a| a["symbol"].as_str())
                .unwrap_or(asset)
                .to_string(),
            known
                .as_ref()
                .and_then(|a| a["decimals"].as_u64())
                .unwrap_or(0) as usize,
        )
    };
    let (token, decimals) = describe(&asset);
    let atomic: String = o.get("expected_amount");
    // Whom the confirmed transfers came from, when the payment server said.
    let payers: Vec<String> = sqlx::query_scalar(
        "SELECT payer FROM payments WHERE store_id=? AND order_id=? AND confirmed=1
           AND payer IS NOT NULL GROUP BY payer ORDER BY MIN(rowid)",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_all(&app.db)
    .await?;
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
    // What a stray payment brought, in its own token and network.
    let stray = if kind == "order.stray_payment" {
        let s = sqlx::query(
            "SELECT chain,asset,amount,transaction_id,payer FROM stray_payments
             WHERE store_id=? AND order_id=? AND transfer=?",
        )
        .bind(&store.0)
        .bind(order)
        .bind(transfer)
        .fetch_one(&app.db)
        .await?;
        let (token, decimals) = describe(s.get("asset"));
        let atomic: String = s.get("amount");
        Some(json!({
            "chain": s.get::<String, _>("chain"), "asset": s.get::<String, _>("asset"),
            "token": token,
            "amount": crate::source::orders::decimal(&atomic, decimals),
            "amount_atomic": atomic,
            "transaction": s.get::<String, _>("transaction_id"),
            "payer": s.get::<Option<String>, _>("payer"),
        }))
    } else {
        None
    };
    let mut body = json!({
        "id": id, "type": kind, "created_at": crate::time::rfc(created_at), "store": slug,
        "order": {
            "id": order,
            "status": match status(kind)? { Some(status) => status.to_string(), None => o.get("status") },
            "created_at": crate::time::rfc(o.get("created_at")),
            "items": items,
            "payment": {
                "chain": o.get::<String, _>("chain"), "asset": asset, "token": token,
                "amount": crate::source::orders::decimal(&atomic, decimals),
                "amount_atomic": atomic,
                "transaction": o.get::<Option<String>, _>("transaction_id"),
                "payers": payers,
            },
            "access_key": key.as_deref().map(String::as_str),
        },
    });
    if let Some(stray) = stray {
        body["order"]["stray_payment"] = stray;
    }
    Ok(serde_json::to_string(&body)?)
}

/// The JSON body of a `payment.unclaimed`: what reached a product's address and fits no
/// order. `sku` is that product (null: the store's common address).
async fn unclaimed(
    app: &App,
    store: &StoreId,
    slug: &str,
    (id, created_at): (&str, i64),
    transfer: &str,
) -> anyhow::Result<String> {
    let p = sqlx::query(
        "SELECT u.reference,u.chain,u.asset,u.address,u.amount,u.transaction_id,u.payer,
                u.block_time,c.view_json
         FROM unclaimed_payments u JOIN connections c ON c.store_id=u.store_id AND c.id=u.connection_id
         WHERE u.store_id=? AND u.transfer=?",
    )
    .bind(&store.0)
    .bind(transfer)
    .fetch_one(&app.db)
    .await?;
    let asset: String = p.get("asset");
    let known = crate::payroof::client::display_assets(&serde_json::from_str(p.get("view_json"))?)
        .into_iter()
        .find(|a| a["id"] == asset.as_str())
        .unwrap_or_default();
    let atomic: String = p.get("amount");
    let decimals = known["decimals"].as_u64().unwrap_or(0) as usize;
    Ok(serde_json::to_string(&json!({
        "id": id, "type": "payment.unclaimed", "created_at": crate::time::rfc(created_at),
        "store": slug,
        "payment": {
            "sku": commerce::address::product(slug, p.get("reference")),
            "chain": p.get::<String, _>("chain"), "asset": asset,
            "token": known["symbol"].as_str().unwrap_or(&asset),
            "amount": crate::source::orders::decimal(&atomic, decimals),
            "amount_atomic": atomic,
            "address": p.get::<String, _>("address"),
            "transaction": p.get::<String, _>("transaction_id"),
            "payer": p.get::<Option<String>, _>("payer"),
            "paid_at": crate::time::rfc(p.get("block_time")),
        },
    }))?)
}

/// An event due to be sent.
struct Due {
    seq: i64,
    id: String,
    /// Empty for a `payment.unclaimed`.
    order: String,
    kind: String,
    /// The payment an `order.stray_payment` or `payment.unclaimed` is about, else empty.
    transfer: String,
    created_at: i64,
    attempts: i64,
}

/// A store with events waiting, and where they go.
struct Target {
    store: StoreId,
    slug: String,
    url: String,
    secret: String,
}

/// Forgets the events that failed more than [`KEEP_FAILED`] ago. Returns how many.
pub async fn prune(app: &App) -> anyhow::Result<u64> {
    let mut removed = 0;
    loop {
        let n = sqlx::query(
            "DELETE FROM event_outbox WHERE seq IN
             (SELECT seq FROM event_outbox WHERE failed_at<=? LIMIT ?)",
        )
        .bind(now() - KEEP_FAILED)
        .bind(PRUNE_BATCH)
        .execute(&app.db)
        .await?
        .rows_affected();
        removed += n;
        if (n as i64) < PRUNE_BATCH {
            return Ok(removed);
        }
    }
}

/// Sends the events that are due. Stores are independent: one with a slow, failing or
/// broken endpoint delays only its own events, and is left alone for a growing while after
/// each failure however many events it has waiting. Within a store they go out oldest
/// first, and the first failed attempt ends its turn (the endpoint is likely down).
pub async fn tick(app: &App) -> anyhow::Result<()> {
    let now = now();
    let stores = sqlx::query(
        "SELECT s.id,s.slug,s.events_url,s.events_secret_ciphertext FROM stores s
         WHERE s.status='active' AND s.events_url IS NOT NULL AND s.events_after<=?
           AND EXISTS(SELECT 1 FROM event_outbox e WHERE e.store_id=s.id AND e.failed_at IS NULL)
         ORDER BY s.events_after,s.id LIMIT ?",
    )
    .bind(now)
    .bind(STORES)
    .fetch_all(&app.db)
    .await?;
    let mut tasks = tokio::task::JoinSet::new();
    for r in stores {
        let app = app.clone();
        let target = Target {
            store: StoreId(r.get("id")),
            slug: r.get("slug"),
            url: r.get("events_url"),
            secret: r.get("events_secret_ciphertext"),
        };
        tasks.spawn(async move {
            if let Err(error) = serve(&app, &target).await {
                tracing::error!(worker = "events", %error, "events of a store unavailable");
            }
        });
        while tasks.len() >= PARALLEL {
            tasks.join_next().await;
        }
    }
    tasks.join_all().await;
    Ok(())
}

/// One store's turn: its oldest [`PER_STORE`] events, one after another.
async fn serve(app: &App, target: &Target) -> anyhow::Result<()> {
    let queue = sqlx::query(
        "SELECT seq,id,order_id,type,transfer,created_at,attempts FROM event_outbox
         WHERE store_id=? AND failed_at IS NULL ORDER BY seq LIMIT ?",
    )
    .bind(&target.store.0)
    .bind(PER_STORE)
    .fetch_all(&app.db)
    .await?;
    let mut waited = None;
    for r in queue {
        let due = Due {
            seq: r.get("seq"),
            id: r.get("id"),
            order: r.get::<Option<String>, _>("order_id").unwrap_or_default(),
            kind: r.get("type"),
            transfer: r.get("transfer"),
            created_at: r.get("created_at"),
            attempts: r.get("attempts"),
        };
        // Whatever the endpoint did, an event isn't tried for longer than a day.
        if now() >= due.created_at + HORIZON {
            fail(app, due.seq).await?;
            continue;
        }
        match deliver(app, target, &due).await {
            Ok(None) => {}
            Ok(Some(wait)) => {
                waited = Some(wait);
                break;
            }
            Err(error) => {
                tracing::error!(worker = "events", event = %due.id, %error, "event not made")
            }
        }
    }
    if let Some(wait) = waited {
        sqlx::query("UPDATE stores SET events_after=? WHERE id=?")
            .bind(now() + wait)
            .bind(&target.store.0)
            .execute(&app.db)
            .await?;
    }
    Ok(())
}

/// Gives up on an event.
async fn fail(app: &App, seq: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE event_outbox SET failed_at=? WHERE seq=?")
        .bind(now())
        .bind(seq)
        .execute(&app.db)
        .await?;
    Ok(())
}

/// Seconds to wait after the `attempts`th failure: 20 seconds doubling to four hours, with
/// up to a quarter more so stores that failed together don't come back together.
fn backoff(attempts: i64) -> anyhow::Result<i64> {
    let base = (10i64 << attempts.clamp(1, 11)).min(14_400);
    let jitter = i64::from(u16::from_be_bytes(crypto::random::<2>()?)) % (base / 4 + 1);
    Ok(base + jitter)
}

/// POSTs a signed event, through the relay if there is one: the endpoint's status, or none if
/// the relay could not reach it. The status is all that is read of an answer.
async fn send(
    app: &App,
    url: &str,
    headers: [(&str, String); 4],
    body: String,
) -> anyhow::Result<Option<u16>> {
    if let Some(relay) = &app.relay {
        let envelope = relay::Envelope {
            url: url.into(),
            headers: headers.map(|(name, value)| (name.into(), value)).into(),
            body,
        };
        return relay.post(&envelope, TIMEOUT).await;
    }
    let (http, url) = ssrf::client(url, app.config.development, TIMEOUT).await?;
    let mut request = http.post(url).body(body);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    Ok(Some(request.send().await?.status().as_u16()))
}

/// Whether an error is the database's trouble of the moment (busy, out of connections), which
/// says nothing about what was read.
fn passing(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<sqlx::Error>(),
        Some(
            sqlx::Error::Database(_)
                | sqlx::Error::Io(_)
                | sqlx::Error::PoolTimedOut
                | sqlx::Error::PoolClosed
                | sqlx::Error::WorkerCrashed
        )
    )
}

/// One attempt. `None` when the endpoint took the event, else how long to leave the store
/// alone. An error means the event can't be made: marked failed at once when it is the event
/// itself that can't be read, else tried again.
async fn deliver(app: &App, target: &Target, due: &Due) -> anyhow::Result<Option<i64>> {
    let made = async {
        let secret = crypto::open(&app.master, aad(&target.store).as_bytes(), &target.secret)?;
        let secret = Zeroizing::new(signature::decode_webhook_secret(std::str::from_utf8(
            &secret,
        )?)?);
        let body = payload(
            app,
            &target.store,
            &target.slug,
            (&due.id, &due.kind, due.created_at),
            &due.order,
            &due.transfer,
        )
        .await?;
        Ok::<_, anyhow::Error>((secret, body))
    }
    .await;
    let (secret, body) = match made {
        Ok(made) => made,
        Err(error) => {
            if !passing(&error) {
                fail(app, due.seq).await?;
            }
            return Err(error);
        }
    };
    let timestamp = now();
    let headers = [
        ("content-type", "application/json".to_string()),
        ("stor-event-id", due.id.clone()),
        ("stor-timestamp", timestamp.to_string()),
        (
            "stor-signature",
            signature::sign_webhook(&*secret, timestamp, body.as_bytes()),
        ),
    ];
    // Without an answer there is no status, whatever the reason.
    let status = send(app, &target.url, headers, body).await.ok().flatten();
    if status.is_some_and(|s| (200..300).contains(&s)) {
        sqlx::query("DELETE FROM event_outbox WHERE seq=?")
            .bind(due.seq)
            .execute(&app.db)
            .await?;
        return Ok(None);
    }
    let attempts = due.attempts + 1;
    sqlx::query("UPDATE event_outbox SET attempts=?,last_status=?,failed_at=? WHERE seq=?")
        .bind(attempts)
        .bind(status)
        .bind((now() >= due.created_at + HORIZON).then(now))
        .bind(due.seq)
        .execute(&app.db)
        .await?;
    tracing::warn!(worker = "events", event = %due.id, attempts, "event not delivered, will retry");
    Ok(Some(backoff(attempts)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_double_up_to_four_hours() {
        for (attempts, base) in [(1, 20), (2, 40), (10, 10_240), (11, 14_400), (500, 14_400)] {
            let wait = backoff(attempts).unwrap();
            assert!(
                (base..=base + base / 4).contains(&wait),
                "{attempts}: {wait}"
            );
        }
    }

    #[test]
    fn only_the_databases_own_trouble_passes() {
        assert!(passing(&sqlx::Error::PoolTimedOut.into()));
        assert!(!passing(&sqlx::Error::RowNotFound.into()));
        assert!(!passing(&anyhow::anyhow!("not a sealed secret")));
    }
}
