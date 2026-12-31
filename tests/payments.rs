//! How payments reach an order. Signed webhooks are the only source of payment events;
//! what an order becomes of them is `commerce::rules`, applied here to real orders, stock
//! and time: the deadline is set by each order's `expires_at`, and whether a transfer was
//! in time by its block's time.
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, atomic::AtomicUsize, atomic::Ordering};
use stortop::{App, State as StorState, commerce::order::MapError, stores::StoreId};
use zeroize::Zeroizing;

const ETH: &str = "eip155:1/slip44:60";
/// Whom the server says transfers came from.
const PAYER: &str = "0xfeed";
/// The order's addresses on the two chains it has one on, as the payment server gave them.
const MAINNET: &str = "0x1111111111111111111111111111111111111111";
const BASE: &str = "0x2222222222222222222222222222222222222222";
const HOUR: i64 = 3600;
/// The default `inclusion_grace_minutes`.
const GRACE: i64 = 5 * 60;

fn config(origin: &str) -> stortop::config::Config {
    toml::from_str(&format!(
        r#"bind="0.0.0.0:8081"
origin="http://stor:8081"
store_suffix="stor.localhost:8081"
database="sqlite::memory:"
payroof_origins=["{origin}"]
development=true
"#
    ))
    .unwrap()
}

async fn state(origin: &str, db: sqlx::SqlitePool) -> App {
    StorState::new(
        config(origin),
        db,
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        None,
        Vec::new(),
    )
}

/// Store `a` with an order `order` awaiting 10 wei, payable for an hour, and a unit of
/// stock held for it.
async fn seed(app: &App, origin: &str) {
    sqlx::query("INSERT INTO stores(id,slug,source_kind,source_id,metadata_json,created_at) VALUES('a','alpha','google','sheet-a',?,0)")
        .bind(serde_json::to_string(&stortop::commerce::catalog::Metadata::new("alpha")).unwrap())
        .execute(&app.db)
        .await
        .unwrap();
    let id = StoreId("a".into());
    let secret = stortop::payroof::signature::encode_webhook_secret(&[1; 32]);
    let webhook = stortop::payroof::client::encrypt(app, &id, "conn", "webhook", &secret).unwrap();
    let access = stortop::payroof::client::encrypt(app, &id, "conn", "access", "prf_key").unwrap();
    sqlx::query("INSERT INTO connections(store_id,id,origin,project_id,key_hash,access_ciphertext,webhook_id,webhook_ciphertext,hook_id,status,view_json,created_at) VALUES('a','conn',?,'project',?,?,'wh',?,'hook-a','active','{\"chains\":[]}',0)")
        .bind(origin)
        .bind(stortop::crypto::hash("prf_key"))
        .bind(access)
        .bind(webhook)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO customers(store_id,id_hash,created_at) VALUES('a',?,0)")
        .bind(stortop::crypto::hash("customer"))
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO products(store_id,sku,kind,title,description,capacity,reserved,delivery_ciphertext,source_revision) VALUES('a','sku','goods','Title','',1,1,'unused',1)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at,due_at) VALUES('a','order',?,'conn','ref','awaiting_payment','eip155:1',?,'10','[]','unused',0,?,?)")
        .bind(stortop::crypto::hash("customer"))
        .bind(ETH)
        .bind(stortop::time::now() + HOUR)
        .bind(stortop::time::now() + HOUR + GRACE + 1)
        .execute(&app.db)
        .await
        .unwrap();
    for (chain, address) in [("eip155:1", MAINNET), ("eip155:8453", BASE)] {
        sqlx::query(
            "INSERT INTO order_addresses(store_id,order_id,chain,address) VALUES('a','order',?,?)",
        )
        .bind(chain)
        .bind(address)
        .execute(&app.db)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO allocations(store_id,order_id,sku,quantity,state) VALUES('a','order','sku',1,'reserved')")
        .execute(&app.db)
        .await
        .unwrap();
}
async fn fixture() -> App {
    let db = stortop::db::connect("sqlite::memory:").await.unwrap();
    let app = state("http://api:8080", db).await;
    seed(&app, "http://api:8080").await;
    app
}

/// Ends the order's window `ago` seconds ago.
async fn window_ended(app: &App, ago: i64) {
    let expires = stortop::time::now() - ago;
    sqlx::query("UPDATE orders SET expires_at=?,due_at=CASE WHEN due_at IS NULL THEN NULL ELSE ? END WHERE id='order'")
        .bind(expires)
        .bind(expires + GRACE + 1)
        .execute(&app.db)
        .await
        .unwrap();
}
async fn settle(app: &App) {
    stortop::commerce::payment::settle_due(app).await.unwrap();
}

/// A transfer as a webhook reports it: in the order's token to its address, in a block
/// made now, unless changed.
fn transfer(event: &str, id: &str, amount: &str) -> Value {
    static SENT: AtomicUsize = AtomicUsize::new(0);
    json!({"id":format!("evt-{}", SENT.fetch_add(1, Ordering::Relaxed)),"event":event,
        "project_id":"project","reference":"ref","chain":"eip155:1","asset":ETH,"address":MAINNET,
        "from":PAYER,"transfer":id,"transaction":format!("tx-{id}"),"amount":amount,"index":3,
        "block":{"height": 1,"hash":"hash","time":stortop::time::rfc(stortop::time::now())},
        "future":{"field":1}})
}
/// The same in a block made `ago` seconds ago.
fn mined(event: &str, id: &str, amount: &str, ago: i64) -> Value {
    let mut t = transfer(event, id, amount);
    t["block"]["time"] = json!(stortop::time::rfc(stortop::time::now() - ago));
    t
}
/// The same on another `(chain, asset, address)`.
fn on(mut t: Value, chain: &str, asset: &str, address: &str) -> Value {
    t["chain"] = json!(chain);
    t["asset"] = json!(asset);
    t["address"] = json!(address);
    t
}
fn other_token(event: &str, id: &str, amount: &str) -> Value {
    on(
        transfer(event, id, amount),
        "eip155:1",
        "eip155:1/slip44:1",
        MAINNET,
    )
}

async fn send(app: &App, event: &Value) -> Result<StatusCode, stortop::http::error::Error> {
    let body = serde_json::to_vec(event).unwrap();
    let now = stortop::time::now();
    let mut h = HeaderMap::new();
    h.insert("payroof-timestamp", now.to_string().parse().unwrap());
    h.insert("payroof-id", event["id"].as_str().unwrap().parse().unwrap());
    h.insert(
        "payroof-signature",
        stortop::payroof::signature::sign_webhook(&[1; 32], now, &body)
            .parse()
            .unwrap(),
    );
    stortop::payroof::webhook::receive(
        State(app.clone()),
        Path("hook-a".into()),
        h,
        Bytes::from(body),
    )
    .await
}
/// Sends a webhook that must be accepted.
async fn hear(app: &App, event: Value) {
    assert_eq!(send(app, &event).await.unwrap(), StatusCode::NO_CONTENT);
}
async fn refused(app: &App, event: &Value) -> (u16, &'static str) {
    let error = send(app, event).await.expect_err("refused");
    (error.0.as_u16(), error.1)
}

async fn status(app: &App) -> String {
    sqlx::query_scalar("SELECT status FROM orders WHERE id='order'")
        .fetch_one(&app.db)
        .await
        .unwrap()
}
/// What the order has received: `transfer:amount:confirmed`, in order.
async fn payments(app: &App) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT transfer||':'||amount||':'||confirmed FROM payments ORDER BY transfer",
    )
    .fetch_all(&app.db)
    .await
    .unwrap()
}
async fn count(app: &App, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.db).await.unwrap()
}
/// The product's units `(reserved, sold)`.
async fn units(app: &App) -> (i64, i64) {
    sqlx::query_as("SELECT reserved,sold FROM products")
        .fetch_one(&app.db)
        .await
        .unwrap()
}
/// Someone else takes the one unit.
async fn sold_out(app: &App) {
    sqlx::query("UPDATE products SET sold=1-reserved")
        .execute(&app.db)
        .await
        .unwrap();
}
/// Every Orders row waiting, as `status`, sorted.
async fn history(app: &App) -> Vec<String> {
    sqlx::query_scalar("SELECT status FROM sales_outbox ORDER BY status")
        .fetch_all(&app.db)
        .await
        .unwrap()
}
/// The stray transfers the seller is to be told of.
async fn flagged(app: &App) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT transfer FROM sales_outbox WHERE status='stray_payment' ORDER BY transfer",
    )
    .fetch_all(&app.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn partial_transfers_add_up_and_a_repeat_never_credits_twice() {
    let app = fixture().await;
    let first = transfer("seen", "t1", "4");
    hear(&app, first.clone()).await;
    assert_eq!(status(&app).await, "partial");
    // The same event, then the same transfer under a new event id.
    hear(&app, first.clone()).await;
    hear(&app, transfer("seen", "t1", "4")).await;
    assert_eq!(payments(&app).await, ["t1:4:0"]);
    // The same id with another body is someone's mistake, for good.
    let mut changed = first;
    changed["amount"] = json!("6");
    assert_eq!(
        refused(&app, &changed).await,
        (409, "event_identity_collision")
    );
    hear(&app, transfer("seen", "t2", "6")).await;
    assert_eq!(status(&app).await, "seen");
    hear(&app, transfer("confirmed", "t1", "4")).await;
    // Seen after confirmed changes nothing.
    hear(&app, transfer("seen", "t1", "4")).await;
    assert_eq!(payments(&app).await, ["t1:4:1", "t2:6:0"]);
    assert_eq!(status(&app).await, "seen");
    hear(&app, transfer("confirmed", "t2", "6")).await;
    hear(&app, transfer("confirmed", "t2", "6")).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(units(&app).await, (0, 1));
    assert_eq!(history(&app).await, ["delivered"]);
    let (transaction, due): (String, Option<i64>) =
        sqlx::query_as("SELECT transaction_id,due_at FROM orders")
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!((transaction.as_str(), due), ("tx-t2", None));
    let payer: String = sqlx::query_scalar("SELECT DISTINCT payer FROM payments")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(payer, PAYER);
}

#[tokio::test]
async fn an_orphaned_transfer_is_taken_back_unless_it_is_confirmed() {
    let app = fixture().await;
    hear(&app, transfer("seen", "t1", "4")).await;
    hear(&app, transfer("seen", "t2", "6")).await;
    assert_eq!(status(&app).await, "seen");
    hear(&app, transfer("orphaned", "t2", "6")).await;
    assert_eq!(status(&app).await, "partial");
    hear(&app, transfer("orphaned", "t1", "4")).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    assert!(payments(&app).await.is_empty());
    // Taking back what was never seen is nothing.
    hear(&app, transfer("orphaned", "t9", "1")).await;
    // Seen again in a later block, then confirmed: a confirmed transfer is never orphaned.
    hear(&app, transfer("seen", "t1", "4")).await;
    hear(&app, transfer("confirmed", "t1", "4")).await;
    assert_eq!(
        refused(&app, &transfer("orphaned", "t1", "4")).await,
        (400, "invalid_event")
    );
    assert_eq!(payments(&app).await, ["t1:4:1"]);
}

#[tokio::test]
async fn a_body_that_can_never_be_valid_is_refused() {
    let app = fixture().await;
    for (pointer, value, code) in [
        ("/block/time", json!("yesterday"), "invalid_block"),
        ("/block/time", Value::Null, "invalid_event"),
        ("/block/height", json!(-1), "invalid_event"),
        ("/index", Value::Null, "invalid_event"),
        ("/amount", json!("04"), "invalid_amount"),
        ("/from", json!("a\u{7}b"), "invalid_event"),
        ("/event", json!("final"), "invalid_event"),
    ] {
        let mut bad = transfer("confirmed", "t1", "10");
        *bad.pointer_mut(pointer).unwrap() = value;
        assert_eq!(refused(&app, &bad).await, (400, code), "{pointer}");
    }
    assert!(payments(&app).await.is_empty());
    assert_eq!(count(&app, "SELECT COUNT(*) FROM received_events").await, 0);
}

#[tokio::test]
async fn an_order_still_getting_its_address_asks_for_the_event_again() {
    let app = fixture().await;
    sqlx::query("UPDATE orders SET status='creating'")
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(
        refused(&app, &transfer("seen", "t1", "10")).await,
        (503, "order_initializing")
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM received_events").await, 0);
}

#[tokio::test]
async fn a_transfer_counts_only_at_the_address_of_its_own_chain() {
    let app = fixture().await;
    let mismatches = [
        // Base's address on mainnet, mainnet's on Base, a chain the order has no address on.
        on(transfer("confirmed", "t1", "10"), "eip155:1", ETH, BASE),
        on(
            transfer("confirmed", "t2", "10"),
            "eip155:8453",
            "eip155:8453/slip44:60",
            MAINNET,
        ),
        on(
            transfer("confirmed", "t3", "10"),
            "eip155:10",
            "eip155:10/slip44:60",
            MAINNET,
        ),
        {
            let mut unknown = transfer("confirmed", "t4", "10");
            unknown["reference"] = json!("another");
            unknown
        },
    ];
    for event in &mismatches {
        // Retrying can't help: taken as received, counting for nothing.
        hear(&app, event.clone()).await;
    }
    assert_eq!(status(&app).await, "awaiting_payment");
    assert!(payments(&app).await.is_empty());
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 0);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM received_events").await, 4);
    // Addresses are compared whatever their case.
    let mut shouted = transfer("confirmed", "t5", "10");
    shouted["address"] = json!(MAINNET.to_uppercase().replace("0X", "0x"));
    hear(&app, shouted).await;
    assert_eq!(status(&app).await, "delivered");
}

#[tokio::test]
async fn another_token_or_network_is_flagged_and_never_blocks_a_correct_payment() {
    let app = fixture().await;
    let base = |event, id| {
        on(
            transfer(event, id, "7"),
            "eip155:8453",
            "eip155:8453/slip44:60",
            BASE,
        )
    };
    // Seen only: recorded, and nothing else happens. Taken back, it is gone.
    hear(&app, other_token("seen", "w1", "100")).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 1);
    assert!(flagged(&app).await.is_empty());
    hear(&app, other_token("orphaned", "w1", "100")).await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 0);
    // Confirmed on another network: the seller is told, the order stays payable.
    hear(&app, base("seen", "w2")).await;
    assert!(flagged(&app).await.is_empty(), "not before it confirms");
    hear(&app, base("confirmed", "w2")).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    assert_eq!(units(&app).await, (1, 0));
    assert_eq!(flagged(&app).await, ["w2"]);
    let view = stortop::commerce::order::view(
        &app,
        &StoreId("a".into()),
        &stortop::crypto::hash("customer"),
        "order",
        "",
    )
    .await
    .unwrap();
    assert_eq!(view["address"], MAINNET);
    assert_eq!(view["paid"], "0");
    assert_eq!(view["remaining"], "10");
    assert_eq!(
        view["stray"],
        json!([{"chain":"eip155:8453","asset":"eip155:8453/slip44:60","amount":"7","confirmed":true,"asset_display":null}])
    );
    // A confirmed transfer can't be taken back; reporting it again flags nothing twice.
    assert_eq!(
        refused(&app, &base("orphaned", "w2")).await.1,
        "invalid_event"
    );
    hear(&app, base("confirmed", "w2")).await;
    assert_eq!(flagged(&app).await, ["w2"]);
    // The buyer then pays correctly: delivered, the stray stays for the seller.
    hear(&app, transfer("confirmed", "t1", "10")).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(units(&app).await, (0, 1));
    assert_eq!(history(&app).await, ["delivered", "stray_payment"]);
    // One to a delivered order is flagged without changing it.
    hear(&app, other_token("confirmed", "w3", "3")).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(flagged(&app).await, ["w2", "w3"]);
}

#[tokio::test]
async fn an_unpaid_order_expires_after_its_deadline_and_releases_its_stock() {
    let app = fixture().await;
    // Within the grace after the window it is still open.
    window_ended(&app, GRACE - 30).await;
    settle(&app).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    window_ended(&app, GRACE + 30).await;
    settle(&app).await;
    assert_eq!(status(&app).await, "expired");
    assert_eq!(units(&app).await, (0, 0));
    assert_eq!(count(&app, "SELECT COUNT(due_at) FROM orders").await, 0);
    assert!(history(&app).await.is_empty());
}

#[tokio::test]
async fn a_confirmed_part_or_stray_payment_leaves_an_expired_order_to_the_merchant() {
    for event in [
        transfer("confirmed", "t1", "4"),
        other_token("confirmed", "w1", "100"),
    ] {
        let app = fixture().await;
        hear(&app, event).await;
        window_ended(&app, GRACE + 30).await;
        settle(&app).await;
        assert_eq!(status(&app).await, "manual_review");
        assert_eq!(units(&app).await, (0, 0));
    }
    // Money only seen, or a stray only seen, doesn't; once it confirms, it does.
    let app = fixture().await;
    hear(&app, transfer("seen", "t1", "4")).await;
    hear(&app, other_token("seen", "w1", "100")).await;
    window_ended(&app, GRACE + 30).await;
    settle(&app).await;
    assert_eq!(status(&app).await, "expired");
    hear(&app, other_token("confirmed", "w1", "100")).await;
    assert_eq!(status(&app).await, "manual_review");
}

#[tokio::test]
async fn a_payment_made_in_time_is_delivered_however_late_the_webhook_comes() {
    for state in ["expired", "manual_review"] {
        let app = fixture().await;
        if state == "manual_review" {
            hear(&app, other_token("confirmed", "w1", "1")).await;
        }
        window_ended(&app, 3 * 86400).await;
        settle(&app).await;
        assert_eq!(status(&app).await, state);
        // In the last moment of the grace: timely.
        hear(&app, mined("confirmed", "t1", "10", 3 * 86400 - GRACE + 1)).await;
        assert_eq!(status(&app).await, "delivered");
        assert_eq!(units(&app).await, (0, 1));
    }
    // With nothing left, it is a late payment.
    let app = fixture().await;
    window_ended(&app, 3 * 86400).await;
    settle(&app).await;
    sold_out(&app).await;
    hear(&app, mined("confirmed", "t1", "10", 3 * 86400)).await;
    assert_eq!(status(&app).await, "late_payment");
    assert_eq!(units(&app).await, (0, 1));
    assert_eq!(history(&app).await, ["late_payment"]);
}

#[tokio::test]
async fn a_late_transfer_is_never_delivered_automatically() {
    // All late: from an expired order, and before the worker got to it.
    for swept in [true, false] {
        let app = fixture().await;
        window_ended(&app, 2 * HOUR).await;
        if swept {
            settle(&app).await;
        }
        hear(&app, mined("confirmed", "t1", "10", HOUR)).await;
        assert_eq!(status(&app).await, "manual_review");
        assert_eq!(units(&app).await, (0, 0));
        assert_eq!(history(&app).await, ["manual_review"]);
    }
    // A timely part and a late rest: the same. A timely whole still delivers.
    let app = fixture().await;
    hear(&app, transfer("confirmed", "t1", "4")).await;
    window_ended(&app, 2 * HOUR).await;
    hear(&app, mined("confirmed", "t2", "6", 0)).await;
    // t1's block is after the new window too; it is moved back into it.
    hear(&app, mined("confirmed", "t1", "4", 3 * HOUR)).await;
    assert_eq!(status(&app).await, "manual_review");
    assert_eq!(units(&app).await, (0, 0));
    hear(&app, mined("confirmed", "t3", "6", 3 * HOUR)).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(units(&app).await, (0, 1));
}

#[tokio::test]
async fn a_transfer_mined_again_takes_its_new_blocks_time() {
    let app = fixture().await;
    window_ended(&app, 2 * HOUR).await;
    hear(&app, mined("seen", "t1", "10", 3 * HOUR)).await;
    assert_eq!(status(&app).await, "seen");
    // The reorg put it in a block after the deadline.
    hear(&app, mined("seen", "t1", "10", 0)).await;
    assert_eq!(status(&app).await, "expired");
    hear(&app, mined("confirmed", "t1", "10", 0)).await;
    assert_eq!(status(&app).await, "manual_review");
    // A repeat of an older `seen` doesn't move a confirmed transfer.
    hear(&app, mined("seen", "t1", "10", 3 * HOUR)).await;
    assert_eq!(status(&app).await, "manual_review");
}

#[tokio::test]
async fn a_timely_seen_payment_keeps_its_stock_until_confirmed() {
    let app = fixture().await;
    hear(&app, transfer("seen", "t1", "10")).await;
    window_ended(&app, HOUR).await;
    // Its block is inside the window now that the window is in the past.
    hear(&app, mined("seen", "t1", "10", 2 * HOUR)).await;
    settle(&app).await;
    assert_eq!(status(&app).await, "seen");
    assert_eq!(units(&app).await, (1, 0));
    let due = count(&app, "SELECT due_at-expires_at FROM orders").await;
    assert_eq!(due, GRACE + 24 * HOUR, "looked at again at the hold end");
    hear(&app, mined("confirmed", "t1", "10", 2 * HOUR)).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(units(&app).await, (0, 1));
}

#[tokio::test]
async fn a_seen_payment_taken_back_after_the_deadline_expires_the_order() {
    let app = fixture().await;
    window_ended(&app, HOUR).await;
    hear(&app, mined("seen", "t1", "10", 2 * HOUR)).await;
    assert_eq!(status(&app).await, "seen");
    hear(&app, transfer("orphaned", "t1", "10")).await;
    assert_eq!(status(&app).await, "expired");
    assert_eq!(units(&app).await, (0, 0));
    assert_eq!(count(&app, "SELECT COUNT(due_at) FROM orders").await, 0);
}

#[tokio::test]
async fn a_delayed_seen_reserves_the_stock_of_an_expired_order_again_if_it_is_there() {
    for stock in [true, false] {
        let app = fixture().await;
        window_ended(&app, HOUR).await;
        settle(&app).await;
        assert_eq!(
            (status(&app).await, units(&app).await),
            ("expired".into(), (0, 0))
        );
        if !stock {
            sold_out(&app).await;
        }
        hear(&app, mined("seen", "t1", "10", 2 * HOUR)).await;
        if stock {
            assert_eq!(status(&app).await, "seen");
            assert_eq!(units(&app).await, (1, 0));
            assert_eq!(
                count(&app, "SELECT due_at-expires_at FROM orders").await,
                GRACE + 24 * HOUR
            );
        } else {
            assert_eq!(status(&app).await, "expired");
            assert_eq!(units(&app).await, (0, 1));
        }
        hear(&app, mined("confirmed", "t1", "10", 2 * HOUR)).await;
        assert_eq!(
            status(&app).await,
            if stock { "delivered" } else { "late_payment" }
        );
    }
}

#[tokio::test]
async fn at_the_hold_end_an_unconfirmed_payment_is_the_merchants_and_still_delivers() {
    for stock in [true, false] {
        let app = fixture().await;
        window_ended(&app, HOUR).await;
        hear(&app, mined("seen", "t1", "10", 2 * HOUR)).await;
        // A day later.
        window_ended(&app, 25 * HOUR).await;
        sqlx::query("UPDATE payments SET block_time=block_time-86400")
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("UPDATE orders SET due_at=1")
            .execute(&app.db)
            .await
            .unwrap();
        settle(&app).await;
        assert_eq!(status(&app).await, "manual_review");
        assert_eq!(units(&app).await, (0, 0));
        assert_eq!(history(&app).await, ["manual_review"]);
        if !stock {
            sold_out(&app).await;
        }
        hear(&app, mined("confirmed", "t1", "10", 26 * HOUR)).await;
        assert_eq!(
            status(&app).await,
            if stock { "delivered" } else { "late_payment" }
        );
        assert_eq!(units(&app).await, (0, 1));
    }
}

#[tokio::test]
async fn the_worker_settles_a_bounded_batch_the_longest_due_first() {
    let app = fixture().await;
    sqlx::query("UPDATE orders SET due_at=NULL")
        .execute(&app.db)
        .await
        .unwrap();
    for n in 0..130i64 {
        sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at,due_at) VALUES('a',?,?,'conn',?,'awaiting_payment','eip155:1',?,'10','[]','unused',0,0,?)")
            .bind(format!("o{n}"))
            .bind(stortop::crypto::hash("customer"))
            .bind(format!("r{n}"))
            .bind(ETH)
            .bind(n + 1)
            .execute(&app.db)
            .await
            .unwrap();
    }
    settle(&app).await;
    let open = "SELECT COUNT(*) FROM orders WHERE due_at IS NOT NULL";
    assert_eq!(count(&app, open).await, 30);
    assert_eq!(count(&app, "SELECT MIN(due_at) FROM orders").await, 101);
    settle(&app).await;
    assert_eq!(count(&app, open).await, 0);
}

/// The state nothing of a refused webhook may have changed.
async fn untouched(app: &App) {
    assert_eq!(status(app).await, "awaiting_payment");
    assert!(payments(app).await.is_empty());
    assert_eq!(units(app).await, (1, 0));
    assert!(history(app).await.is_empty());
}

#[tokio::test]
async fn a_failure_halfway_applies_nothing_and_the_retry_is_accepted() {
    let app = fixture().await;
    // The last write of the transaction fails: everything before it is rolled back.
    sqlx::query("CREATE TRIGGER broken BEFORE INSERT ON received_events BEGIN SELECT RAISE(ABORT,'broken'); END")
        .execute(&app.db)
        .await
        .unwrap();
    let event = transfer("confirmed", "t1", "10");
    assert_eq!(refused(&app, &event).await.0, 500);
    untouched(&app).await;
    // Even a broken uniqueness is the server's to send again, never a 4xx.
    sqlx::query("DROP TRIGGER broken")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("CREATE UNIQUE INDEX broken ON payments(amount)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO payments(store_id,order_id,transfer,amount,confirmed,block_time) VALUES('a','order','old','10',0,0)")
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(refused(&app, &event).await.0, 500);
    sqlx::query("DELETE FROM payments")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("DROP INDEX broken")
        .execute(&app.db)
        .await
        .unwrap();
    hear(&app, event).await;
    assert_eq!(status(&app).await, "delivered");
}

#[tokio::test]
async fn a_full_database_answers_5xx_and_the_event_is_accepted_once_space_returns() {
    // One connection: the page limit is a setting of the connection.
    let path = std::env::temp_dir().join(format!("stortop-full-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .foreign_keys(true);
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&db).await.unwrap();
    let app = state("http://api:8080", db).await;
    seed(&app, "http://api:8080").await;
    let pages = count(&app, "PRAGMA page_count").await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "PRAGMA max_page_count = {}",
        pages + 2
    )))
    .execute(&app.db)
    .await
    .unwrap();
    // Fill the table the webhook writes last until not even a small row fits.
    let mut n = 0;
    for size in [1000, 100, 1] {
        loop {
            n += 1;
            let full = sqlx::query("INSERT INTO received_events(store_id,connection_id,id,body_hash,received_at) VALUES('a','conn',?,zeroblob(?),?)")
                .bind(format!("filler-{n:08}"))
                .bind(size)
                .bind(stortop::time::now())
                .execute(&app.db)
                .await;
            if let Err(error) = full {
                assert!(error.to_string().contains("full"), "{error}");
                break;
            }
        }
    }
    let event = transfer("confirmed", "t1", "10");
    for _ in 0..3 {
        assert_eq!(refused(&app, &event).await.0, 500);
        untouched(&app).await;
    }
    sqlx::query("PRAGMA max_page_count = 1000000")
        .execute(&app.db)
        .await
        .unwrap();
    hear(&app, event).await;
    assert_eq!(status(&app).await, "delivered");
    assert_eq!(units(&app).await, (0, 1));
    app.db.close().await;
    std::fs::remove_file(path).unwrap();
}

/// A payment server whose answer to `PUT /references` is set by the test.
async fn payment_server() -> (String, Arc<Mutex<(u16, Value)>>) {
    let answer = Arc::new(Mutex::new((200, Value::Null)));
    let server = Router::new()
        .route(
            "/v1/references/{reference}",
            axum::routing::put(
                |State(answer): State<Arc<Mutex<(u16, Value)>>>| async move {
                    let (status, body) = answer.lock().unwrap().clone();
                    (StatusCode::from_u16(status).unwrap(), Json(body))
                },
            ),
        )
        .with_state(answer.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    (origin, answer)
}
/// An order `creating`, with its unit held, and its connection to the server at `origin`.
async fn creating(origin: &str) -> (App, stortop::payroof::client::Connection) {
    let db = stortop::db::connect("sqlite::memory:").await.unwrap();
    let app = state(origin, db).await;
    seed(&app, origin).await;
    sqlx::query("DELETE FROM order_addresses")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE orders SET status='creating'")
        .execute(&app.db)
        .await
        .unwrap();
    let connection = stortop::payroof::client::by_id(&app, &StoreId("a".into()), "conn")
        .await
        .unwrap();
    (app, connection)
}

#[tokio::test]
async fn every_destination_is_kept_and_the_orders_own_network_must_be_among_them() {
    let (origin, answer) = payment_server().await;
    let (app, connection) = creating(&origin).await;
    let store = StoreId("a".into());
    let map = || stortop::commerce::order::map(&app, &store, "order", &connection);
    let mainnet = json!({"chain":"eip155:1","address":MAINNET});
    let base = json!({"chain":"eip155:8453","address":BASE});
    for unusable in [
        json!([base]),
        json!([mainnet, mainnet]),
        json!([mainnet, {"chain":"eip155:8453","address":"0x12"}]),
        json!([]),
    ] {
        *answer.lock().unwrap() = (201, json!({"destinations":unusable}));
        assert!(matches!(map().await, Err(MapError::Unusable)), "{unusable}");
        assert_eq!(status(&app).await, "creating");
        assert_eq!(count(&app, "SELECT COUNT(*) FROM order_addresses").await, 0);
    }
    *answer.lock().unwrap() = (500, json!({"error":"internal"}));
    assert!(matches!(map().await, Err(MapError::Unavailable(_))));
    *answer.lock().unwrap() = (201, json!({"destinations":[mainnet, base]}));
    map().await.unwrap();
    assert_eq!(status(&app).await, "awaiting_payment");
    let kept: Vec<(String, String)> =
        sqlx::query_as("SELECT chain,address FROM order_addresses ORDER BY chain")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(
        kept,
        [
            ("eip155:1".into(), MAINNET.into()),
            ("eip155:8453".into(), BASE.into())
        ]
    );
}

#[tokio::test]
async fn a_server_that_takes_no_orders_releases_the_stock_and_says_why() {
    let (origin, answer) = payment_server().await;
    for (code, http) in [
        ("address_quota_exceeded", 409),
        ("address_capacity", 503),
        ("chains_not_ready", 503),
        ("storage_low", 507),
    ] {
        let (app, connection) = creating(&origin).await;
        let store = StoreId("a".into());
        *answer.lock().unwrap() = (http, json!({"error":code}));
        let error = stortop::commerce::order::map(&app, &store, "order", &connection)
            .await
            .unwrap_err();
        let MapError::Refused(reason) = error else {
            panic!("{code}: {error:?}");
        };
        stortop::commerce::order::abandon(&app, &store, "order", &connection, &error)
            .await
            .unwrap();
        assert_eq!(status(&app).await, "failed", "{code}");
        assert_eq!(units(&app).await, (0, 0));
        assert_eq!(
            stortop::payroof::client::refusal(&app, &store)
                .await
                .unwrap()
                .as_deref(),
            Some(reason)
        );
        // The next order it takes clears the line.
        sqlx::query("UPDATE orders SET status='creating'")
            .execute(&app.db)
            .await
            .unwrap();
        *answer.lock().unwrap() = (
            201,
            json!({"destinations":[{"chain":"eip155:1","address":MAINNET}]}),
        );
        stortop::commerce::order::map(&app, &store, "order", &connection)
            .await
            .unwrap();
        assert_eq!(
            stortop::payroof::client::refusal(&app, &store)
                .await
                .unwrap(),
            None
        );
    }
}

#[tokio::test]
async fn the_worker_finishes_or_ends_an_order_left_creating() {
    let (origin, answer) = payment_server().await;
    for (http, body, expected) in [
        (503, json!({"error":"address_capacity"}), "failed"),
        (201, json!({"destinations":[]}), "failed"),
        (500, json!({"error":"internal"}), "creating"),
        (
            201,
            json!({"destinations":[{"chain":"eip155:1","address":MAINNET}]}),
            "awaiting_payment",
        ),
    ] {
        let (app, _) = creating(&origin).await;
        *answer.lock().unwrap() = (http, body);
        let worker = stortop::workers::start(app.clone());
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if status(&app).await != "creating" {
                break;
            }
        }
        worker.abort();
        assert_eq!(status(&app).await, expected);
    }
}

/// Makes the fixture's order one of many paid to a shared address, asked for exactly 10.
async fn shared(app: &App) {
    for sql in [
        "DROP TRIGGER immutable_order",
        "UPDATE orders SET shared=1,reference='alpha.sku'",
        "UPDATE order_quotes SET reference='alpha.sku'",
    ] {
        sqlx::query(sql).execute(&app.db).await.unwrap();
    }
}
fn at(reference: &str, mut t: Value) -> Value {
    t["reference"] = json!(reference);
    t
}

#[tokio::test]
async fn a_transfer_to_a_shared_address_stays_with_its_order_whatever_becomes_of_it() {
    let app = fixture().await;
    shared(&app).await;
    let to = |t: Value| at("alpha.sku", t);
    hear(&app, to(transfer("seen", "t1", "10"))).await;
    assert_eq!(status(&app).await, "seen");
    // Another of the same amount is not this order's: it has its own.
    hear(&app, to(transfer("seen", "t2", "10"))).await;
    assert_eq!(payments(&app).await, ["t1:10:0"]);
    // Taken back by a reorg, the order waits again. An unclaimed one is forgotten.
    hear(&app, to(transfer("orphaned", "t1", "10"))).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    let unclaimed = "SELECT COUNT(*) FROM unclaimed_payments";
    assert_eq!(count(&app, unclaimed).await, 1);
    hear(&app, to(transfer("orphaned", "t2", "10"))).await;
    assert_eq!(count(&app, unclaimed).await, 0);
    // Another amount, token or network counts for nothing here.
    hear(&app, to(transfer("confirmed", "t3", "9"))).await;
    hear(&app, to(other_token("confirmed", "t4", "10"))).await;
    assert_eq!(status(&app).await, "awaiting_payment");
    assert_eq!(count(&app, unclaimed).await, 2);
    assert_eq!(
        refused(&app, &to(transfer("orphaned", "t3", "9"))).await,
        (400, "invalid_event")
    );
    hear(&app, to(transfer("confirmed", "t5", "10"))).await;
    assert_eq!(status(&app).await, "delivered");
    // Another store of the same project has its own addresses.
    hear(&app, at("alpha-2.sku", transfer("confirmed", "t6", "10"))).await;
    assert_eq!(count(&app, unclaimed).await, 2);
}

#[tokio::test]
async fn a_late_payment_to_a_shared_address_finds_its_expired_order() {
    let app = fixture().await;
    shared(&app).await;
    window_ended(&app, HOUR).await;
    settle(&app).await;
    assert_eq!(status(&app).await, "expired");
    hear(&app, at("alpha.sku", transfer("confirmed", "t1", "10"))).await;
    assert_eq!(status(&app).await, "manual_review");
    assert_eq!(
        count(&app, "SELECT COUNT(*) FROM unclaimed_payments").await,
        0
    );
}
