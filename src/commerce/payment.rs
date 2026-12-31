//! The one path payments take into an order. Payroof reports every transfer to an order's
//! address by signed webhook: `seen`, `confirmed`, or `orphaned` when a reorg takes it
//! back. The webhooks are the only source of payment events. Each is [`apply`]'d here, and
//! the order then becomes what [`rules::decide`] says, as it also does when its deadline or
//! hold end passes ([`settle_due`]).
use super::{
    access, address, amount, inventory,
    rules::{self, Facts, Status, Times},
};
use crate::{
    App,
    http::error::{Error, Result},
    stores::StoreId,
};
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
    pub height: u64,
    pub hash: String,
    /// The block's timestamp (RFC 3339): what says whether a payment was in time.
    pub time: String,
}

/// One transfer to an order's address, as a webhook reports it.
pub struct Transfer {
    pub transfer: String,
    pub chain: String,
    pub asset: String,
    pub address: String,
    /// The address the transfer came from, when the server says.
    pub from: Option<String>,
    pub transaction: String,
    pub amount: String,
    pub state: State,
    pub block: Block,
}
/// A transfer's amount in the token's smallest unit, and its block's time.
pub struct Checked {
    amount: BigUint,
    block_time: i64,
}
impl Transfer {
    /// What is used of the transfer, once it is known to be well formed.
    pub fn checked(&self) -> Result<Checked> {
        let text = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        if !text(&self.transfer)
            || !text(&self.transaction)
            || self.from.as_deref().is_some_and(|from| !text(from))
        {
            return Err(Error::bad("invalid_event"));
        }
        let block_time = chrono::DateTime::parse_from_rfc3339(&self.block.time)
            .map_err(|_| Error::bad("invalid_block"))?
            .timestamp();
        let amount = amount::atomic(&self.amount).map_err(|_| Error::bad("invalid_amount"))?;
        Ok(Checked { amount, block_time })
    }
}

/// What became of a reported transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// Taken in (or already known).
    Done,
    /// The order has no such address on this chain: it counts for nothing.
    Elsewhere,
    /// The order's addresses are not recorded yet: report it again.
    Initializing,
    /// A confirmed transfer was reported orphaned, which can't happen: a payment server
    /// halts instead of orphaning what it confirmed.
    Refused,
}

/// The address a transfer reached, as the payment server knows it.
pub struct Address<'a> {
    pub store: &'a StoreId,
    pub slug: &'a str,
    pub connection: &'a str,
    pub reference: &'a str,
}
/// Seconds a block's clock may be behind Stor's.
const SKEW: i64 = 15 * 60;

/// Takes in a transfer to an address many orders are paid to. It is for the order that
/// asked for exactly this amount of this token there, and stays with it whatever is
/// reported of it later. An order takes one transfer: a second of the same amount is
/// someone else's, or a mistake. What fits no order credits nobody. It is kept, and once
/// confirmed the seller is told.
pub async fn apply_shared(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    at: &Address<'_>,
    t: &Transfer,
    checked: &Checked,
) -> anyhow::Result<Applied> {
    let store = at.store;
    if !address::is_shared(at.slug, at.reference) {
        return Ok(Applied::Elsewhere);
    }
    let known: Option<String> = sqlx::query_scalar(
        "SELECT p.order_id FROM payments p INDEXED BY payment_transfer JOIN orders o ON o.store_id=p.store_id AND o.id=p.order_id
         WHERE p.store_id=? AND p.transfer=? AND o.reference=?",
    )
    .bind(&store.0)
    .bind(&t.transfer)
    .bind(at.reference)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(order) = known {
        return apply(app, tx, store, &order, t, checked).await;
    }
    let unclaimed: Option<bool> = sqlx::query_scalar(
        "SELECT confirmed FROM unclaimed_payments WHERE store_id=? AND transfer=?",
    )
    .bind(&store.0)
    .bind(&t.transfer)
    .fetch_optional(&mut **tx)
    .await?;
    if t.state == State::Orphaned {
        return Ok(match unclaimed {
            Some(true) => Applied::Refused,
            Some(false) => {
                sqlx::query("DELETE FROM unclaimed_payments WHERE store_id=? AND transfer=?")
                    .bind(&store.0)
                    .bind(&t.transfer)
                    .execute(&mut **tx)
                    .await?;
                Applied::Done
            }
            None => Applied::Done,
        });
    }
    if unclaimed.is_none() {
        let order: Option<String> = sqlx::query_scalar(
            "SELECT o.id FROM order_quotes q CROSS JOIN orders o ON o.store_id=q.store_id AND o.id=q.order_id
             WHERE q.store_id=? AND q.reference=? AND q.asset=? AND q.amount=?
               AND o.shared=1 AND o.status<>'failed' AND o.created_at<=?
               AND NOT EXISTS(SELECT 1 FROM payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
             ORDER BY o.created_at DESC LIMIT 1",
        )
        .bind(&store.0)
        .bind(at.reference)
        .bind(&t.asset)
        .bind(checked.amount.to_string())
        .bind(checked.block_time + SKEW)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(order) = order {
            return apply(app, tx, store, &order, t, checked).await;
        }
    }
    sqlx::query(
        "INSERT INTO unclaimed_payments(store_id,connection_id,transfer,reference,chain,asset,
                                        address,amount,transaction_id,payer,confirmed,block_time)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(store_id,transfer)
         DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed),
                       payer=COALESCE(excluded.payer,payer),
                       block_time=CASE WHEN confirmed>excluded.confirmed THEN block_time
                                  ELSE excluded.block_time END",
    )
    .bind(&store.0)
    .bind(at.connection)
    .bind(&t.transfer)
    .bind(at.reference)
    .bind(&t.chain)
    .bind(&t.asset)
    .bind(&t.address)
    .bind(checked.amount.to_string())
    .bind(&t.transaction)
    .bind(&t.from)
    .bind(t.state == State::Confirmed)
    .bind(checked.block_time)
    .execute(&mut **tx)
    .await?;
    Ok(Applied::Done)
}

/// Takes in a transfer to `order`, in the caller's transaction. Idempotent per transfer: a
/// transfer is one row however often and in whatever order it is reported, and a
/// `confirmed` one never goes back to `seen`. A transfer mined again after a reorg takes
/// its new block's time.
///
/// - The transfer must be to the address the order has on its chain.
/// - One of the order's own token and network counts. So does the first in a token the buyer
///   had picked before (`order_quotes`): the order goes back to it. Any other is a
///   stray: recorded apart, counting toward nothing. Once it confirms the seller is told,
///   to refund it (an Orders row and an `order.stray_payment` event, queued by the
///   database).
/// - An `orphaned` transfer is taken back. One never heard of is nothing to take back.
pub async fn apply(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    t: &Transfer,
    checked: &Checked,
) -> anyhow::Result<Applied> {
    let r = sqlx::query("SELECT status,chain,asset FROM orders WHERE store_id=? AND id=?")
        .bind(&store.0)
        .bind(order)
        .fetch_one(&mut **tx)
        .await?;
    if Status::parse(r.get("status"))? == Status::Creating {
        return Ok(Applied::Initializing);
    }
    let address: Option<String> = sqlx::query_scalar(
        "SELECT address FROM order_addresses WHERE store_id=? AND order_id=? AND chain=?",
    )
    .bind(&store.0)
    .bind(order)
    .bind(&t.chain)
    .fetch_optional(&mut **tx)
    .await?;
    if !address.is_some_and(|a| a.eq_ignore_ascii_case(&t.address)) {
        return Ok(Applied::Elsewhere);
    }
    let own = r.get::<String, _>("chain") == t.chain && r.get::<String, _>("asset") == t.asset
        || t.state != State::Orphaned && return_to(tx, store, order, t).await?;
    if t.state == State::Orphaned {
        let confirmed: Option<bool> = sqlx::query_scalar(if own {
            "SELECT confirmed FROM payments WHERE store_id=? AND order_id=? AND transfer=?"
        } else {
            "SELECT confirmed FROM stray_payments WHERE store_id=? AND order_id=? AND transfer=?"
        })
        .bind(&store.0)
        .bind(order)
        .bind(&t.transfer)
        .fetch_optional(&mut **tx)
        .await?;
        match confirmed {
            Some(true) => return Ok(Applied::Refused),
            None => return Ok(Applied::Done),
            Some(false) => {
                sqlx::query(if own {
                    "DELETE FROM payments WHERE store_id=? AND order_id=? AND transfer=?"
                } else {
                    "DELETE FROM stray_payments WHERE store_id=? AND order_id=? AND transfer=?"
                })
                .bind(&store.0)
                .bind(order)
                .bind(&t.transfer)
                .execute(&mut **tx)
                .await?;
            }
        }
    } else if own {
        sqlx::query(
            "INSERT INTO payments(store_id,order_id,transfer,amount,payer,confirmed,block_time)
             VALUES(?,?,?,?,?,?,?)
             ON CONFLICT(store_id,order_id,transfer)
             DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed),
                           payer=COALESCE(excluded.payer,payer),
                           block_time=CASE WHEN confirmed>excluded.confirmed THEN block_time
                                      ELSE excluded.block_time END",
        )
        .bind(&store.0)
        .bind(order)
        .bind(&t.transfer)
        .bind(checked.amount.to_string())
        .bind(&t.from)
        .bind(t.state == State::Confirmed)
        .bind(checked.block_time)
        .execute(&mut **tx)
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO stray_payments(store_id,order_id,transfer,chain,asset,amount,transaction_id,payer,confirmed,block_time)
             VALUES(?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(store_id,order_id,transfer)
             DO UPDATE SET confirmed=MAX(confirmed,excluded.confirmed),
                           payer=COALESCE(excluded.payer,payer),
                           block_time=CASE WHEN confirmed>excluded.confirmed THEN block_time
                                      ELSE excluded.block_time END",
        )
        .bind(&store.0)
        .bind(order)
        .bind(&t.transfer)
        .bind(&t.chain)
        .bind(&t.asset)
        .bind(checked.amount.to_string())
        .bind(&t.transaction)
        .bind(&t.from)
        .bind(t.state == State::Confirmed)
        .bind(checked.block_time)
        .execute(&mut **tx)
        .await?;
    }
    // The transaction that settles the order is the last confirmed one of its own.
    let transaction = (own && t.state == State::Confirmed).then_some(t.transaction.as_str());
    settle(app, tx, store, order, transaction).await?;
    Ok(Applied::Done)
}

/// Makes a token the buyer had picked before the order's own again, when nothing is paid yet
/// and `t` is in it. Whether it is.
async fn return_to(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    t: &Transfer,
) -> sqlx::Result<bool> {
    let changed = sqlx::query(
        "UPDATE orders SET chain=q.chain,asset=q.asset,expected_amount=q.amount
         FROM order_quotes q
         WHERE q.store_id=?1 AND q.order_id=?2 AND q.asset=?3 AND q.chain=?4
           AND orders.store_id=?1 AND orders.id=?2
           AND NOT EXISTS(SELECT 1 FROM payments WHERE store_id=?1 AND order_id=?2)
           AND NOT EXISTS(SELECT 1 FROM stray_payments WHERE store_id=?1 AND order_id=?2 AND transfer=?5)",
    )
    .bind(&store.0)
    .bind(order)
    .bind(&t.asset)
    .bind(&t.chain)
    .bind(&t.transfer)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(changed == 1)
}

/// Brings the order in line with the rules: its status, its stock, codes and access, and
/// when it is to be looked at again. `transaction` is kept with an order that closes.
async fn settle(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    transaction: Option<&str>,
) -> anyhow::Result<()> {
    let r = sqlx::query(
        "SELECT status,expected_amount,expires_at FROM orders WHERE store_id=? AND id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?;
    let status = Status::parse(r.get("status"))?;
    if status.is_final() {
        return Ok(());
    }
    let times = Times::new(
        r.get("expires_at"),
        app.config.inclusion_grace_minutes,
        app.config.seen_hold_hours,
    );
    let (mut timely_confirmed, mut timely, mut confirmed) =
        (BigUint::default(), BigUint::default(), BigUint::default());
    for p in sqlx::query(
        "SELECT amount,confirmed,block_time FROM payments WHERE store_id=? AND order_id=?",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_all(&mut **tx)
    .await?
    {
        let n = amount::atomic(p.get("amount"))?;
        let in_time = p.get::<i64, _>("block_time") <= times.deadline;
        if p.get::<bool, _>("confirmed") {
            confirmed = amount::add(confirmed, n.clone())?;
            if in_time {
                timely_confirmed = amount::add(timely_confirmed, n.clone())?;
            }
        }
        if in_time {
            timely = amount::add(timely, n)?;
        }
    }
    let stray_confirmed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stray_payments WHERE store_id=? AND order_id=? AND confirmed=1)",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?;
    let now = crate::time::now();
    let mut facts = Facts {
        status,
        expected: amount::atomic(r.get("expected_amount"))?,
        timely_confirmed,
        timely,
        confirmed,
        stray_confirmed,
        now,
        times,
        stock: true,
    };
    let mut next = rules::decide(&facts);
    if !carry_out(app, tx, store, order, status, next).await? {
        // The stock isn't there after all.
        facts.stock = false;
        next = rules::decide(&facts);
        anyhow::ensure!(
            carry_out(app, tx, store, order, status, next).await?,
            "order can't be settled"
        );
    }
    let closed = matches!(
        next,
        Status::Delivered | Status::LatePayment | Status::ManualReview
    );
    sqlx::query(
        "UPDATE orders SET status=?,due_at=?,transaction_id=COALESCE(?,transaction_id)
         WHERE store_id=? AND id=?",
    )
    .bind(next.name())
    .bind(times.due(next, now))
    .bind(transaction.filter(|_| closed))
    .bind(&store.0)
    .bind(order)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Moves the stock, codes and access as going from `status` to `next` needs. False, with
/// nothing changed, when the stock that needs isn't there.
async fn carry_out(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    status: Status,
    next: Status,
) -> anyhow::Result<bool> {
    Ok(match next {
        // Paid: the order takes its stock and grants its access, or neither.
        Status::Delivered => {
            let Some(plan) = access::plan(tx, store, order, crate::time::now()).await? else {
                return Ok(false);
            };
            if !inventory::take(app, tx, store, order).await? {
                return Ok(false);
            }
            access::record(tx, store, order, &plan).await?;
            true
        }
        Status::Seen if matches!(status, Status::Expired | Status::ManualReview) => {
            inventory::hold(tx, store, order).await?
        }
        Status::LatePayment | Status::ManualReview | Status::Expired => {
            inventory::transition(tx, store, order, false).await?;
            true
        }
        Status::Creating
        | Status::AwaitingPayment
        | Status::Partial
        | Status::Seen
        | Status::Failed => true,
    })
}

/// Most orders settled in one pass.
const DUE_BATCH: i64 = 100;

/// Settles the orders whose deadline or hold end has passed, the longest due first, each
/// in its own transaction so one that fails holds back no other. Reads without taking the
/// writer, so a quiet second costs a read.
pub async fn settle_due(app: &App) -> anyhow::Result<()> {
    let due = sqlx::query("SELECT store_id,id FROM orders WHERE due_at<=? ORDER BY due_at LIMIT ?")
        .bind(crate::time::now())
        .bind(DUE_BATCH)
        .fetch_all(&app.db)
        .await?;
    for r in due {
        let store = StoreId(r.get("store_id"));
        let id: String = r.get("id");
        let settled = async {
            let mut tx = crate::db::write(&app.db).await?;
            settle(app, &mut tx, &store, &id, None).await?;
            tx.commit().await?;
            anyhow::Ok(())
        }
        .await;
        if let Err(error) = settled {
            tracing::warn!(worker = "commerce", operation = "settle", %error, "order not settled");
        }
    }
    Ok(())
}
