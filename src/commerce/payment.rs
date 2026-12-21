//! The one path payments take into an order. A transfer is reported to Stor three ways: a
//! `seen` or `confirmed` webhook, an `orphaned` one when a reorg takes it back, and the
//! list the payment server gives when asked (reconciliation, for the webhooks that never
//! came). All three become [`Transfer`]s and are [`apply`]'d here, so they can't disagree.
use super::{access, amount, inventory};
use crate::{
    App,
    http::error::{Error, Result},
    stores::StoreId,
};
use axum::http::StatusCode;
use num_bigint::BigUint;
use serde::Deserialize;
use sqlx::Row;

/// Where a transfer is, as the payment server reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Seen,
    Confirmed,
    /// Its block left the canonical chain.
    Orphaned,
}

/// The block a transfer is in. Fields the payment server adds later are ignored.
#[derive(Deserialize)]
pub struct Block {
    pub height: String,
    pub hash: String,
}

/// One transfer to an order's address, in the shape the payment server gives it in
/// webhooks and in its list of transfers. Every field Stor uses is checked; fields it
/// doesn't know (a newer server adds some) are ignored.
#[derive(Deserialize)]
pub struct Transfer {
    pub transfer: String,
    pub chain: String,
    pub asset: String,
    pub address: String,
    /// The address the transfer came from, when the server says.
    #[serde(default)]
    pub from: Option<String>,
    pub transaction: String,
    pub amount: String,
    pub state: State,
    pub block: Block,
}
impl Transfer {
    /// The amount in the token's smallest unit, once the transfer is known to be well
    /// formed.
    pub fn checked(&self) -> Result<BigUint> {
        let text = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if !text(&self.transfer) || self.from.as_deref().is_some_and(|from| !text(from)) {
            return Err(Error::bad("invalid_event"));
        }
        self.block
            .height
            .parse::<u64>()
            .map_err(|_| Error::bad("invalid_block"))?;
        amount::atomic(&self.amount).map_err(|_| Error::bad("invalid_amount"))
    }
}

/// Takes in what is known of the transfers to `order`'s address, in the caller's
/// transaction. Idempotent per transfer: a transfer is one row however often and in
/// whatever order it is reported, and a `confirmed` one never goes back to `seen`.
///
/// - A transfer of the order's own token and network counts. Once the confirmed ones
///   reach the amount the order takes its stock, codes and access in this transaction
///   (or is a `late_payment` when nothing is left), and is delivered.
/// - A transfer to the address in another token or on another network is a stray: recorded
///   apart, counting toward nothing. Once it confirms the seller is told, to refund it (a
///   History row and an `order.stray_payment` event, queued by the database), and the order
///   goes on as before: a correct payment, even a later one, still pays it.
/// - An `orphaned` transfer is taken back unless it is confirmed, which can't happen: a
///   payment server halts instead of orphaning what it confirmed. Such a report is refused.
///
/// Returns how many transfers were refused as invalid, which a caller reporting one at a
/// time (a webhook) answers as an error and one reading a list logs. Transfers to some
/// other address are ignored.
pub async fn apply(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    transfers: &[Transfer],
) -> Result<usize> {
    let r = sqlx::query(
        "SELECT status,chain,asset,address,expected_amount FROM orders WHERE store_id=? AND id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?;
    let status: String = r.get("status");
    if status == "creating" {
        return Err(Error(StatusCode::SERVICE_UNAVAILABLE, "order_initializing"));
    }
    let (mut refused, mut touched) = (0, false);
    let mut transaction = None;
    for t in transfers {
        let amount = t.checked()?;
        if r.get::<Option<String>, _>("address").as_deref() != Some(&t.address) {
            continue;
        }
        touched = true;
        let own = r.get::<String, _>("chain") == t.chain && r.get::<String, _>("asset") == t.asset;
        if t.state == State::Orphaned {
            let held: Option<bool> = if own {
                sqlx::query_scalar(
                    "SELECT confirmed FROM payments WHERE store_id=? AND order_id=? AND transfer=?",
                )
            } else {
                sqlx::query_scalar(
                    "SELECT confirmed FROM stray_payments WHERE store_id=? AND order_id=? AND transfer=?",
                )
            }
            .bind(&store.0)
            .bind(order)
            .bind(&t.transfer)
            .fetch_optional(&mut **tx)
            .await?;
            match held {
                Some(true) => {
                    refused += 1;
                    tracing::warn!(
                        worker = "payments",
                        "a confirmed transfer was reported orphaned: refused"
                    );
                }
                Some(false) => {
                    if own {
                        sqlx::query(
                            "DELETE FROM payments WHERE store_id=? AND order_id=? AND transfer=?",
                        )
                    } else {
                        sqlx::query(
                            "DELETE FROM stray_payments WHERE store_id=? AND order_id=? AND transfer=?",
                        )
                    }
                    .bind(&store.0)
                    .bind(order)
                    .bind(&t.transfer)
                    .execute(&mut **tx)
                    .await?;
                }
                None => {}
            }
            continue;
        }
        let confirmed = t.state == State::Confirmed;
        if own {
            sqlx::query(
                "INSERT INTO payments(store_id,order_id,transfer,amount,payer,confirmed) VALUES(?,?,?,?,?,?)
                 ON CONFLICT(store_id,order_id,transfer)
                 DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed),
                               payer=COALESCE(excluded.payer,payer)",
            )
            .bind(&store.0)
            .bind(order)
            .bind(&t.transfer)
            .bind(amount.to_string())
            .bind(&t.from)
            .bind(confirmed)
            .execute(&mut **tx)
            .await?;
            // The one that settles the order is the last confirmed one reported.
            if confirmed || transaction.is_none() {
                transaction = Some(&t.transaction);
            }
        } else {
            sqlx::query(
                "INSERT INTO stray_payments(store_id,order_id,transfer,chain,asset,amount,transaction_id,payer,confirmed)
                 VALUES(?,?,?,?,?,?,?,?,?)
                 ON CONFLICT(store_id,order_id,transfer)
                 DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed),
                               payer=COALESCE(excluded.payer,payer)",
            )
            .bind(&store.0)
            .bind(order)
            .bind(&t.transfer)
            .bind(&t.chain)
            .bind(&t.asset)
            .bind(amount.to_string())
            .bind(&t.transaction)
            .bind(&t.from)
            .bind(confirmed)
            .execute(&mut **tx)
            .await?;
        }
    }
    if touched && status != "delivered" {
        settle(app, tx, store, order, &r, &status, transaction).await?;
    }
    Ok(refused)
}

/// Brings the order's status in line with what it has received.
async fn settle(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    r: &sqlx::sqlite::SqliteRow,
    status: &str,
    transaction: Option<&String>,
) -> Result<()> {
    let expected = amount::atomic(r.get("expected_amount"))?;
    let (mut received, mut confirmed) = (BigUint::default(), BigUint::default());
    for p in sqlx::query("SELECT amount,confirmed FROM payments WHERE store_id=? AND order_id=?")
        .bind(&store.0)
        .bind(order)
        .fetch_all(&mut **tx)
        .await?
    {
        let n = amount::atomic(p.get("amount"))?;
        if p.get::<bool, _>("confirmed") {
            confirmed = amount::add(confirmed, n.clone())?;
        }
        received = amount::add(received, n)?;
    }
    if confirmed >= expected {
        // Paid: the order takes its stock and grants its access, or neither and is left
        // for the merchant (a late payment once the stock is gone).
        let plan = access::plan(tx, store, order, crate::time::now()).await?;
        let taken = match &plan {
            Some(_) => inventory::take(app, tx, store, order).await?,
            None => false,
        };
        match plan {
            Some(plan) if taken => access::record(tx, store, order, &plan).await?,
            _ => inventory::transition(tx, store, order, false).await?,
        }
        let next = if taken { "delivered" } else { "late_payment" };
        set(tx, store, order, next, transaction).await?;
    } else if status == "expired" && stray_confirmed(tx, store, order).await? {
        // The window was over when it arrived: like any payment into an expired order, it is
        // left to the merchant (a correct payment, even a later one, still delivers it).
        set(tx, store, order, "manual_review", None).await?;
    } else if matches!(status, "awaiting_payment" | "partial" | "seen") {
        // Also back down: a retracted transfer takes `seen` back to `partial`.
        let next = if received >= expected {
            "seen"
        } else if received > BigUint::default() {
            "partial"
        } else {
            "awaiting_payment"
        };
        if next != status {
            set(tx, store, order, next, None).await?;
        }
    }
    Ok(())
}

/// Whether a stray transfer of the order has confirmed.
async fn stray_confirmed(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stray_payments WHERE store_id=? AND order_id=? AND confirmed=1)",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?)
}

/// Sets the status, and the transaction that settled the order when there is one.
async fn set(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    status: &str,
    transaction: Option<&String>,
) -> Result<()> {
    sqlx::query(
        "UPDATE orders SET status=?,transaction_id=COALESCE(?,transaction_id)
         WHERE store_id=? AND id=?",
    )
    .bind(status)
    .bind(transaction)
    .bind(&store.0)
    .bind(order)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
