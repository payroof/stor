//! How payments reach an order: webhooks and reconciliation take the same path
//! (`commerce::payment::apply`), against a fake payment server that lists transfers.
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use stortop::{App, State as StorState, stores::StoreId};
use zeroize::Zeroizing;

const ETH: &str = "eip155:1/slip44:60";
/// Whom the fake server says transfers came from.
const PAYER: &str = "0xfeed";

/// What the fake payment server answers, and what it was asked.
struct Fake {
    /// Status, `Retry-After`, and body.
    answer: Mutex<(u16, Option<&'static str>, Value)>,
    /// `<reference> <authorization>` of every request.
    calls: Mutex<Vec<String>>,
}
impl Fake {
    fn say(&self, status: u16, body: Value) {
        *self.answer.lock().unwrap() = (status, None, body);
    }
    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}
async fn payroof() -> (String, Arc<Fake>) {
    let fake = Arc::new(Fake {
        answer: Mutex::new((200, None, Value::Null)),
        calls: Mutex::default(),
    });
    let server = Router::new()
        .route(
            "/v1/projects/{project}/references/{reference}/transfers",
            axum::routing::get(
                |State(fake): State<Arc<Fake>>,
                 Path((_, reference)): Path<(String, String)>,
                 h: HeaderMap| async move {
                    fake.calls.lock().unwrap().push(format!(
                        "{reference} {}",
                        h["authorization"].to_str().unwrap()
                    ));
                    let (status, retry, body) = fake.answer.lock().unwrap().clone();
                    let mut response =
                        (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
                    if let Some(retry) = retry {
                        response
                            .headers_mut()
                            .insert("retry-after", retry.parse().unwrap());
                    }
                    response
                },
            ),
        )
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    (origin, fake)
}

/// What the server lists for the fixture's order: one transfer of `amount` (in ETH, to its
/// address) in the `state`.
fn transfer(id: &str, state: &str, amount: &str) -> Value {
    json!({"transfer":id,"chain":"eip155:1","asset":ETH,"address":"0xabc","from":PAYER,
        "transaction":format!("tx-{id}"),"amount":amount,"state":state,
        "block":{"height":"1","hash":"hash"}})
}
fn listing(transfers: &[Value]) -> Value {
    json!({"project":"project","reference":"ref","address":"0xabc","transfers":transfers})
}

/// Two stores, `a` and `b`, each with an order awaiting 10 wei on the same reference,
/// whose payment server is at `origin`.
async fn fixture(origin: &str) -> App {
    let config = toml::from_str(&format!(
        r#"bind="0.0.0.0:8081"
origin="http://stor:8081"
store_suffix="stor.localhost:8081"
database="sqlite::memory:"
payroof_origins=["{origin}"]
development=true
"#
    ))
    .unwrap();
    let app = StorState::new(
        config,
        stortop::db::connect("sqlite::memory:").await.unwrap(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        Vec::new(),
    );
    for (store, slug, key) in [("a", "alpha", [1; 32]), ("b", "beta", [2; 32])] {
        sqlx::query("INSERT INTO stores(id,slug,source_kind,source_id,metadata_json,created_at) VALUES(?,?,'google',?,?,0)")
            .bind(store)
            .bind(slug)
            .bind(format!("sheet-{store}"))
            .bind(serde_json::to_string(&stortop::commerce::catalog::Metadata::new(slug)).unwrap())
            .execute(&app.db)
            .await
            .unwrap();
        let id = StoreId(store.into());
        let secret = stortop::payroof::signature::encode_webhook_secret(&key);
        let webhook =
            stortop::payroof::client::encrypt(&app, &id, "conn", "webhook", &secret).unwrap();
        let access =
            stortop::payroof::client::encrypt(&app, &id, "conn", "access", "prf_key").unwrap();
        sqlx::query("INSERT INTO connections(store_id,id,origin,project,key_hash,access_ciphertext,webhook_id,webhook_ciphertext,hook_id,status,view_json,created_at) VALUES(?,'conn',?,'project',?,?,'wh',?,?,'active','{\"chains\":[]}',0)")
            .bind(store)
            .bind(origin)
            .bind(stortop::crypto::hash("prf_key"))
            .bind(access)
            .bind(webhook)
            .bind(format!("hook-{store}"))
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO customers(store_id,id_hash,created_at) VALUES(?,?,0)")
            .bind(store)
            .bind(stortop::crypto::hash("customer"))
            .execute(&app.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,address,items_json,delivery_ciphertext,created_at,expires_at) VALUES(?,'order',?,'conn','ref','awaiting_payment','eip155:1',?,'10','0xabc','[]','unused',0,?)")
            .bind(store)
            .bind(stortop::crypto::hash("customer"))
            .bind(ETH)
            .bind(stortop::time::now() + 3600)
            .execute(&app.db)
            .await
            .unwrap();
    }
    app
}

/// A webhook for store `a` (key `[1; 32]`) about a transfer on the order's network.
async fn hook(
    app: &App,
    event: &str,
    transfer: &str,
    asset: &str,
    amount: &str,
) -> Result<StatusCode, stortop::http::error::Error> {
    hook_on(app, event, transfer, ("eip155:1", asset), amount).await
}
/// The same on any `(chain, asset)`. Each call is an event of its own.
async fn hook_on(
    app: &App,
    event: &str,
    transfer: &str,
    (chain, asset): (&str, &str),
    amount: &str,
) -> Result<StatusCode, stortop::http::error::Error> {
    static SENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = format!(
        "evt-{}",
        SENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let body = serde_json::to_vec(
        &json!({"id":id,"event":event,"project":"project","reference":"ref",
        "chain":chain,"asset":asset,"address":"0xabc","from":PAYER,"transfer":transfer,
        "transaction":format!("tx-{transfer}"),"amount":amount,
        "block":{"height":"1","hash":"hash","time":"later"},"future":{"field":1}}),
    )
    .unwrap();
    let now = stortop::time::now();
    let mut h = HeaderMap::new();
    h.insert("payroof-timestamp", now.to_string().parse().unwrap());
    h.insert("payroof-id", id.parse().unwrap());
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

async fn status(app: &App, store: &str) -> String {
    sqlx::query_scalar("SELECT status FROM orders WHERE store_id=? AND id='order'")
        .bind(store)
        .fetch_one(&app.db)
        .await
        .unwrap()
}
/// What an order has received: `transfer:amount:confirmed`, in order.
async fn payments(app: &App, store: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT transfer||':'||amount||':'||confirmed FROM payments WHERE store_id=? ORDER BY transfer",
    )
    .bind(store)
    .fetch_all(&app.db)
    .await
    .unwrap()
}
async fn count(app: &App, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.db).await.unwrap()
}
/// Makes store `b`'s order due now, and keeps `a`'s from being asked.
async fn poll_b_only(app: &App) {
    sqlx::query("UPDATE orders SET next_check=CASE WHEN store_id='b' THEN 0 ELSE ? END")
        .bind(stortop::time::now() + 1_000_000)
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(app).await.unwrap();
}

#[tokio::test]
async fn a_webhook_and_a_poll_reach_the_same_state_at_every_step() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    // Store a hears of the transfers by webhook, store b by asking.
    let steps = [
        (
            vec![("seen", "t1", "4")],
            vec![transfer("t1", "seen", "4")],
            "partial",
        ),
        (
            vec![("seen", "t2", "6")],
            vec![transfer("t1", "seen", "4"), transfer("t2", "seen", "6")],
            "seen",
        ),
        (
            vec![("confirmed", "t1", "4"), ("confirmed", "t2", "6")],
            vec![
                transfer("t1", "confirmed", "4"),
                transfer("t2", "confirmed", "6"),
            ],
            "delivered",
        ),
    ];
    for (events, answer, expected) in steps {
        for (event, id, amount) in events {
            hook(&app, event, id, ETH, amount).await.unwrap();
        }
        fake.say(200, listing(&answer));
        poll_b_only(&app).await;
        assert_eq!(status(&app, "a").await, expected);
        assert_eq!(status(&app, "b").await, expected);
        assert_eq!(payments(&app, "a").await, payments(&app, "b").await);
    }
    let transactions: Vec<String> =
        sqlx::query_scalar("SELECT transaction_id FROM orders ORDER BY store_id")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(transactions, ["tx-t2", "tx-t2"]);
    // The poll sent the connection's key, for the order's own reference.
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .all(|c| c == "ref Bearer prf_key")
    );
    // A delivered order is no longer asked about.
    let asked = fake.calls();
    sqlx::query("UPDATE orders SET next_check=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), asked);
}

#[tokio::test]
async fn a_webhook_racing_a_poll_over_one_transfer_changes_nothing_twice() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    fake.say(200, listing(&[transfer("t1", "confirmed", "10")]));
    sqlx::query("UPDATE orders SET next_check=0 WHERE store_id='a'")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE orders SET next_check=? WHERE store_id='b'")
        .bind(stortop::time::now() + 1_000_000)
        .execute(&app.db)
        .await
        .unwrap();
    let (hooked, polled) = tokio::join!(
        hook(&app, "confirmed", "t1", ETH, "10"),
        stortop::payroof::reconcile::tick(&app)
    );
    hooked.unwrap();
    polled.unwrap();
    // Again, in both orders: the same transfer is the same row.
    hook(&app, "seen", "t1", ETH, "10").await.unwrap();
    sqlx::query("UPDATE orders SET next_check=0 WHERE store_id='a'")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    assert_eq!(payments(&app, "a").await, ["t1:10:1"]);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM history_outbox WHERE store_id='a'"
        )
        .await,
        1
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM payments").await, 1);
}

#[tokio::test]
async fn an_orphaned_transfer_is_taken_back_unless_it_is_confirmed() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    hook(&app, "seen", "t1", ETH, "4").await.unwrap();
    hook(&app, "seen", "t2", ETH, "6").await.unwrap();
    assert_eq!(status(&app, "a").await, "seen");
    hook(&app, "orphaned", "t2", ETH, "6").await.unwrap();
    assert_eq!(status(&app, "a").await, "partial");
    assert_eq!(payments(&app, "a").await, ["t1:4:0"]);
    hook(&app, "orphaned", "t1", ETH, "4").await.unwrap();
    assert_eq!(status(&app, "a").await, "awaiting_payment");
    assert!(payments(&app, "a").await.is_empty());
    // Taking back what was never seen is nothing.
    hook(&app, "orphaned", "t9", ETH, "1").await.unwrap();
    // Seen again after the reorg, then confirmed: a confirmed transfer is never orphaned.
    hook(&app, "seen", "t1", ETH, "4").await.unwrap();
    hook(&app, "confirmed", "t1", ETH, "4").await.unwrap();
    let refused = hook(&app, "orphaned", "t1", ETH, "4").await.err().unwrap();
    assert_eq!(
        (refused.0, refused.1),
        (StatusCode::BAD_REQUEST, "invalid_event")
    );
    assert_eq!(payments(&app, "a").await, ["t1:4:1"]);
    assert_eq!(status(&app, "a").await, "partial");
    // The same through a poll.
    fake.say(
        200,
        listing(&[transfer("t1", "seen", "4"), transfer("t2", "seen", "6")]),
    );
    poll_b_only(&app).await;
    assert_eq!(status(&app, "b").await, "seen");
    fake.say(
        200,
        listing(&[transfer("t1", "seen", "4"), transfer("t2", "orphaned", "6")]),
    );
    poll_b_only(&app).await;
    assert_eq!(
        (status(&app, "b").await, payments(&app, "b").await),
        ("partial".into(), vec!["t1:4:0".into()])
    );
    // A list that orphans a confirmed transfer is refused for that transfer only.
    fake.say(200, listing(&[transfer("t1", "confirmed", "4")]));
    poll_b_only(&app).await;
    fake.say(
        200,
        listing(&[transfer("t1", "orphaned", "4"), transfer("t3", "seen", "6")]),
    );
    poll_b_only(&app).await;
    assert_eq!(payments(&app, "b").await, ["t1:4:1", "t3:6:0"]);
    assert_eq!(status(&app, "b").await, "seen");
}

/// What the seller is waiting to be told about stray payments: `transfer`s in the History outbox.
async fn flagged(app: &App, store: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT transfer FROM history_outbox WHERE store_id=? AND status='stray_payment' ORDER BY transfer",
    )
    .bind(store)
    .fetch_all(&app.db)
    .await
    .unwrap()
}

/// Every History row waiting for store `a`, as `status`, sorted.
async fn history(app: &App) -> Vec<String> {
    sqlx::query_scalar("SELECT status FROM history_outbox WHERE store_id='a' ORDER BY status")
        .fetch_all(&app.db)
        .await
        .unwrap()
}

/// A unit of stock held for the order of store `a`.
async fn with_a_held_unit(app: &App) {
    sqlx::query("INSERT INTO products(store_id,sku,title,description,payments_json,capacity,reserved,delivery_ciphertext,source_revision) VALUES('a','sku','Title','','[]',1,1,'unused',1)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO allocations(store_id,order_id,sku,quantity,state) VALUES('a','order','sku',1,'reserved')")
        .execute(&app.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_transfer_of_another_token_or_network_is_flagged_and_never_blocks_a_correct_payment() {
    let (origin, _fake) = payroof().await;
    let app = fixture(&origin).await;
    let hash = stortop::crypto::hash("customer");
    let store = StoreId("a".into());
    with_a_held_unit(&app).await;
    // Seen only: recorded, and nothing else happens. Taken back, it is gone.
    hook(&app, "seen", "w1", "eip155:1/slip44:1", "100")
        .await
        .unwrap();
    assert_eq!(status(&app, "a").await, "awaiting_payment");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM stray_payments WHERE confirmed=0"
        )
        .await,
        1
    );
    assert!(flagged(&app, "a").await.is_empty());
    hook(&app, "orphaned", "w1", "eip155:1/slip44:1", "100")
        .await
        .unwrap();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 0);
    // Confirmed, on another network (the same token): the seller is told, the order is not
    // touched: still payable, its unit still held for the buyer.
    let base = ("eip155:8453", "eip155:8453/slip44:60");
    hook_on(&app, "seen", "w2", base, "7").await.unwrap();
    assert!(
        flagged(&app, "a").await.is_empty(),
        "not before it confirms"
    );
    hook_on(&app, "confirmed", "w2", base, "7").await.unwrap();
    assert_eq!(status(&app, "a").await, "awaiting_payment");
    assert_eq!(count(&app, "SELECT reserved FROM products").await, 1);
    assert_eq!(flagged(&app, "a").await, ["w2"]);
    assert!(flagged(&app, "b").await.is_empty());
    assert_eq!(history(&app).await, ["stray_payment"]);
    // The buyer is shown what arrived, exactly, and that nothing was paid toward the order.
    let view = stortop::commerce::order::view(&app, &store, &hash, "order", "")
        .await
        .unwrap();
    assert_eq!(view["status"], "awaiting_payment");
    assert_eq!(view["paid"], "0");
    assert_eq!(view["remaining"], "10");
    assert_eq!(
        view["stray"],
        json!([{"chain":"eip155:8453","asset":"eip155:8453/slip44:60","amount":"7","confirmed":true,"asset_display":null}])
    );
    // A confirmed transfer can't be taken back; reporting it again flags nothing twice.
    let refused = hook_on(&app, "orphaned", "w2", base, "7")
        .await
        .err()
        .unwrap();
    assert_eq!(refused.1, "invalid_event");
    hook_on(&app, "confirmed", "w2", base, "7").await.unwrap();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 1);
    assert_eq!(flagged(&app, "a").await, ["w2"]);
    // A second stray is flagged of its own.
    hook(&app, "confirmed", "w3", "eip155:1/slip44:1", "3")
        .await
        .unwrap();
    assert_eq!(flagged(&app, "a").await, ["w2", "w3"]);
    // The buyer then pays correctly: the order is delivered, the strays stay for the seller.
    hook(&app, "confirmed", "t1", ETH, "10").await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    assert_eq!(payments(&app, "a").await, ["t1:10:1"]);
    assert_eq!(count(&app, "SELECT sold FROM products").await, 1);
    assert_eq!(count(&app, "SELECT reserved FROM products").await, 0);
    assert_eq!(
        history(&app).await,
        ["delivered", "stray_payment", "stray_payment"]
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 2);
}

#[tokio::test]
async fn a_stray_payment_does_not_stop_a_partial_order_from_being_completed_after_review() {
    let (origin, _fake) = payroof().await;
    let app = fixture(&origin).await;
    with_a_held_unit(&app).await;
    // Wrong token first, then part of the right one: still payable, the parts add up.
    hook(&app, "confirmed", "w1", "eip155:1/slip44:1", "100")
        .await
        .unwrap();
    hook(&app, "confirmed", "t1", ETH, "4").await.unwrap();
    assert_eq!(status(&app, "a").await, "partial");
    // The window ends with the correct payment incomplete: review, as ever.
    sqlx::query("UPDATE orders SET expires_at=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::commerce::inventory::expire(&app).await.unwrap();
    assert_eq!(status(&app, "a").await, "manual_review");
    assert_eq!(count(&app, "SELECT reserved FROM products").await, 0);
    // The rest arrives late: delivered (the unit is still in stock), despite the stray.
    hook(&app, "confirmed", "t2", ETH, "6").await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    assert_eq!(count(&app, "SELECT sold FROM products").await, 1);
    assert_eq!(
        history(&app).await,
        ["delivered", "manual_review", "stray_payment"]
    );
}

#[tokio::test]
async fn an_order_that_expires_with_only_a_confirmed_stray_payment_goes_to_review() {
    let (origin, _fake) = payroof().await;
    let app = fixture(&origin).await;
    with_a_held_unit(&app).await;
    hook(&app, "confirmed", "w1", "eip155:1/slip44:1", "100")
        .await
        .unwrap();
    // A stray that is only seen doesn't count: store b's order has one, and expires.
    sqlx::query("INSERT INTO stray_payments(store_id,order_id,transfer,chain,asset,amount,transaction_id,confirmed) VALUES('b','order','s','eip155:1','x','1','tx',0)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE orders SET expires_at=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::commerce::inventory::expire(&app).await.unwrap();
    assert_eq!(status(&app, "a").await, "manual_review");
    assert_eq!(status(&app, "b").await, "expired");
    // Paid in full afterwards, it is delivered.
    hook(&app, "confirmed", "t1", ETH, "10").await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
}

#[tokio::test]
async fn a_stray_transfer_to_a_delivered_order_is_flagged_without_changing_it() {
    let (origin, _fake) = payroof().await;
    let app = fixture(&origin).await;
    hook(&app, "confirmed", "t1", ETH, "10").await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    hook(&app, "confirmed", "w1", "eip155:1/slip44:1", "3")
        .await
        .unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    assert_eq!(count(&app, "SELECT COUNT(*) FROM stray_payments").await, 1);
    assert_eq!(flagged(&app, "a").await, ["w1"]);
}

#[tokio::test]
async fn a_stray_transfer_found_by_a_poll_reviews_an_expired_order_and_a_late_payment_is_delivered()
{
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    // Both orders expired an hour ago, a's with its unit released, b's too.
    for store in ["a", "b"] {
        sqlx::query("INSERT INTO products(store_id,sku,title,description,payments_json,capacity,delivery_ciphertext,source_revision) VALUES(?,'sku','Title','','[]',1,'unused',1)")
            .bind(store).execute(&app.db).await.unwrap();
        sqlx::query("INSERT INTO allocations(store_id,order_id,sku,quantity,state) VALUES(?,'order','sku',1,'released')")
            .bind(store).execute(&app.db).await.unwrap();
    }
    sqlx::query("UPDATE orders SET status='expired',expires_at=?")
        .bind(stortop::time::now() - 3600)
        .execute(&app.db)
        .await
        .unwrap();
    // a: the buyer paid the full amount late, and the poll finds it.
    fake.say(200, listing(&[transfer("t1", "confirmed", "10")]));
    sqlx::query("UPDATE orders SET next_check=CASE WHEN store_id='a' THEN 0 ELSE ? END")
        .bind(stortop::time::now() + 1_000_000)
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(status(&app, "a").await, "delivered");
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM allocations WHERE store_id='a'")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        "sold"
    );
    // b: what arrived was another token.
    let mut stray = transfer("w1", "confirmed", "5");
    stray["asset"] = json!("eip155:1/slip44:1");
    fake.say(200, listing(&[stray]));
    poll_b_only(&app).await;
    assert_eq!(status(&app, "b").await, "manual_review");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM history_outbox WHERE store_id='b' AND status='manual_review'"
        )
        .await,
        1
    );
    assert_eq!(flagged(&app, "b").await, ["w1"]);
}

#[tokio::test]
async fn a_list_is_applied_only_when_it_is_about_this_order() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    let good = listing(&[transfer("t1", "seen", "4")]);
    let mut wrong_project = good.clone();
    wrong_project["project"] = json!("other");
    let mut wrong_reference = good.clone();
    wrong_reference["reference"] = json!("another");
    let mut wrong_address = good.clone();
    wrong_address["address"] = json!("0xdef");
    let mut no_payer = good.clone();
    no_payer["transfers"][0]["from"] = json!("a\u{7}b");
    let mut bad_amount = good.clone();
    bad_amount["transfers"][0]["amount"] = json!("04");
    let mut bad_state = good.clone();
    bad_state["transfers"][0]["state"] = json!("final");
    let mut bad_height = good.clone();
    bad_height["transfers"][0]["block"]["height"] = json!("-1");
    let twice = listing(&[transfer("t1", "seen", "4"), transfer("t1", "seen", "4")]);
    let many: Vec<Value> = (0..1001)
        .map(|n| transfer(&format!("t{n}"), "seen", "0"))
        .collect();
    for (name, bad) in [
        ("project", wrong_project),
        ("reference", wrong_reference),
        ("address", wrong_address),
        ("payer", no_payer),
        ("amount", bad_amount),
        ("state", bad_state),
        ("height", bad_height),
        ("duplicate", twice),
        ("too many", listing(&many)),
        ("not an object", json!([])),
    ] {
        fake.say(200, bad);
        poll_b_only(&app).await;
        assert_eq!(status(&app, "b").await, "awaiting_payment", "{name}");
        assert!(payments(&app, "b").await.is_empty(), "{name}");
    }
    // What a newer server adds is ignored, not refused: a field of the list, of a
    // transfer or of its block.
    let mut newer = listing(&[transfer("t1", "seen", "4")]);
    newer["extra"] = json!(1);
    newer["transfers"][0]["extra"] = json!({"nested": [1]});
    newer["transfers"][0]["block"]["time"] = json!("2026-12-21T00:00:00Z");
    fake.say(200, newer);
    poll_b_only(&app).await;
    assert_eq!(
        (status(&app, "b").await, payments(&app, "b").await),
        ("partial".into(), vec!["t1:4:0".into()])
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>("SELECT payer FROM payments WHERE store_id='b'")
            .fetch_one(&app.db)
            .await
            .unwrap()
            .as_deref(),
        Some(PAYER)
    );
    // The same order is the same again once the transfer is taken back.
    fake.say(200, listing(&[transfer("t1", "orphaned", "4")]));
    poll_b_only(&app).await;
    assert_eq!(status(&app, "b").await, "awaiting_payment");
    assert!(payments(&app, "b").await.is_empty());
    // Errors from the server are no list.
    for refusal in [401, 404, 500] {
        fake.say(refusal, json!({"error":"x"}));
        poll_b_only(&app).await;
        assert_eq!(status(&app, "b").await, "awaiting_payment");
    }
    // Transfers to another address in a good list are not this order's.
    let mut other = transfer("t2", "confirmed", "10");
    other["address"] = json!("0xdef");
    fake.say(200, listing(&[other, transfer("t1", "seen", "4")]));
    poll_b_only(&app).await;
    assert_eq!(
        (status(&app, "b").await, payments(&app, "b").await),
        ("partial".into(), vec!["t1:4:0".into()])
    );
    // Each attempt was marked, so none was asked again at once.
    let asked = fake.calls();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), asked);
}

#[tokio::test]
async fn a_rate_limited_connection_is_left_alone_for_as_long_as_it_asks() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    *fake.answer.lock().unwrap() = (429, Some("5"), json!({"error":"rate_limited"}));
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    // Each store's connection was asked once, answered 429, and waits at least a minute.
    assert_eq!(fake.calls(), 2);
    let waits: Vec<i64> = sqlx::query_scalar("SELECT poll_after-? FROM connections")
        .bind(stortop::time::now())
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert!(waits.iter().all(|w| (58..=60).contains(w)), "{waits:?}");
    sqlx::query("UPDATE orders SET next_check=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), 2, "asked again while backing off");
    // A long ask is honoured, up to an hour.
    *fake.answer.lock().unwrap() = (429, Some("100000"), Value::Null);
    sqlx::query("UPDATE connections SET poll_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    let waits: Vec<i64> = sqlx::query_scalar("SELECT poll_after-? FROM connections")
        .bind(stortop::time::now())
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert!(waits.iter().all(|w| (3598..=3600).contains(w)), "{waits:?}");
    // Once it may be asked, and answers, its orders are reconciled.
    fake.say(200, listing(&[transfer("t1", "confirmed", "10")]));
    sqlx::query("UPDATE connections SET poll_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE orders SET next_check=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(
        (status(&app, "a").await, status(&app, "b").await),
        ("delivered".into(), "delivered".into())
    );
}

#[tokio::test]
async fn orders_are_asked_about_while_they_can_change_and_for_a_bounded_time_after() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    fake.say(200, listing(&[]));
    let now = stortop::time::now();
    let day = 86400;
    // b is out of the picture. a's order goes through its life.
    sqlx::query("UPDATE orders SET next_check=? WHERE store_id='b'")
        .bind(now + day)
        .execute(&app.db)
        .await
        .unwrap();
    let asked = |status: &'static str, expires: i64, due: i64| {
        let app = app.clone();
        let fake = fake.clone();
        async move {
            sqlx::query("UPDATE orders SET status=?,expires_at=?,next_check=? WHERE store_id='a'")
                .bind(status)
                .bind(expires)
                .bind(due)
                .execute(&app.db)
                .await
                .unwrap();
            let before = fake.calls();
            stortop::payroof::reconcile::tick(&app).await.unwrap();
            fake.calls() - before
        }
    };
    let next_check = || async {
        sqlx::query_scalar::<_, Option<i64>>("SELECT next_check FROM orders WHERE store_id='a'")
            .fetch_one(&app.db)
            .await
            .unwrap()
    };
    // Open orders are asked when due, and again a minute after.
    for open in ["awaiting_payment", "partial", "seen"] {
        assert_eq!(asked(open, now + 600, now - 1).await, 1, "{open}");
        let next = next_check().await.unwrap();
        assert!(
            (now + 59..=now + 62).contains(&next),
            "{open} {}",
            next - now
        );
        assert_eq!(asked(open, now + 600, now + 30).await, 0, "{open}");
    }
    // Orders that can't change, or that never had an address, never.
    for settled in ["delivered", "late_payment", "failed"] {
        assert_eq!(asked(settled, now - 60, 0).await, 0, "{settled}");
    }
    // Expired orders: at half their age (at least a quarter hour, at most a day), until
    // the configured days after they expired, and then never.
    for late in ["expired", "manual_review"] {
        assert_eq!(asked(late, now - 3600, now - 1).await, 1, "{late}");
        let wait = next_check().await.unwrap() - now;
        assert!((1799..=1802).contains(&wait), "{late} an hour old: {wait}");
        assert_eq!(asked(late, now - 3600, now + 300).await, 0, "{late}");
        assert_eq!(asked(late, now - 6 * day, now - 1).await, 1, "{late}");
        let wait = next_check().await.unwrap() - now;
        assert!(
            (86399..=86402).contains(&wait),
            "{late} six days old: {wait}"
        );
        assert_eq!(asked(late, now - 600, now - 1).await, 1, "{late}");
        let wait = next_check().await.unwrap() - now;
        assert!(
            (899..=902).contains(&wait),
            "{late} ten minutes old: {wait}"
        );
        // Past the window the order is not asked, and an answer clears its schedule.
        assert_eq!(asked(late, now - 8 * day, now - 1).await, 0, "{late}");
        assert_eq!(asked(late, now - 7 * day + 5, now - 1).await, 1, "{late}");
        assert!(
            next_check().await.is_some(),
            "{late} still inside the window"
        );
        assert_eq!(asked(late, now - 7 * day - 5, now - 1).await, 0, "{late}");
    }
    // An order without an address (not yet made) isn't asked.
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at) VALUES('b','bare',?,'conn','bare','awaiting_payment','eip155:1',?,'10','[]','unused',0,?)")
        .bind(stortop::crypto::hash("customer"))
        .bind(ETH)
        .bind(now + 600)
        .execute(&app.db)
        .await
        .unwrap();
    let before = fake.calls();
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), before);
    // A retired connection still reads its orders.
    sqlx::query("UPDATE connections SET status='retired' WHERE store_id='a'")
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(asked("awaiting_payment", now + 600, 0).await, 1);
    // A store that ended is not asked about.
    sqlx::query("UPDATE stores SET status='inactive' WHERE id='a'")
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(asked("awaiting_payment", now + 600, 0).await, 0);
}

#[tokio::test]
async fn a_tick_asks_about_a_bounded_number_of_orders_of_a_connection_oldest_check_first() {
    let (origin, fake) = payroof().await;
    let app = fixture(&origin).await;
    fake.say(200, listing(&[]));
    for n in 0..80 {
        sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,address,items_json,delivery_ciphertext,created_at,expires_at,next_check) VALUES('a',?,?,'conn',?,'awaiting_payment','eip155:1',?,'10','0xabc','[]','unused',0,?,?)")
            .bind(format!("o{n}"))
            .bind(stortop::crypto::hash("customer"))
            .bind(format!("r{n}"))
            .bind(ETH)
            .bind(stortop::time::now() + 3600)
            .bind(n)
            .execute(&app.db)
            .await
            .unwrap();
    }
    // The busy connection (81 orders) is asked about 60 of them, the oldest first, and the
    // other store's single order is not held back by it.
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), 60 + 1);
    // The ones asked about were scheduled again, so the rest follow, and nothing is asked twice.
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), 60 + 1 + 21);
    stortop::payroof::reconcile::tick(&app).await.unwrap();
    assert_eq!(fake.calls(), 60 + 1 + 21);
}
