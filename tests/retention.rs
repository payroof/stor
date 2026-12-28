//! What a server that runs for years forgets, and what it never does.
use stortop::{App, State as StorState};
use zeroize::Zeroizing;

const DAY: i64 = 86_400;

async fn app() -> App {
    let config = toml::from_str(
        r#"bind="0.0.0.0:8081"
origin="http://stor:8081"
store_suffix="stor.localhost:8081"
database="sqlite::memory:"
payroof_origins=["http://api"]
development=true
"#,
    )
    .unwrap();
    let app = StorState::new(
        config,
        stortop::db::connect("sqlite::memory:").await.unwrap(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        None,
        Vec::new(),
    );
    sqlx::query("INSERT INTO stores(id,slug,source_kind,source_id,metadata_json,created_at) VALUES('a','alpha','google','sheet','{}',0)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO connections(store_id,id,origin,project_id,key_hash,access_ciphertext,webhook_id,webhook_ciphertext,hook_id,status,view_json,created_at) VALUES('a','conn','http://api','p',x'00','x','wh','x','hook','active','{}',0)")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO products(store_id,sku,kind,title,description,payments_json,capacity,delivery_ciphertext,source_revision) VALUES('a','sku','goods','T','','[]',100,'x',1)")
        .execute(&app.db)
        .await
        .unwrap();
    app
}
async fn customer(app: &App, id: &str, seen_days_ago: i64) {
    sqlx::query("INSERT INTO customers(store_id,id_hash,created_at,seen_at) VALUES('a',?,0,?)")
        .bind(stortop::crypto::hash(id))
        .bind(stortop::time::now() - seen_days_ago * DAY)
        .execute(&app.db)
        .await
        .unwrap();
}
async fn order(app: &App, id: &str, status: &str, expired_days_ago: i64) {
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at) VALUES('a',?,?,'conn',?,?,'eip155:1','eip155:1/slip44:60','10','[]','x',0,?)")
        .bind(id)
        .bind(stortop::crypto::hash("buyer"))
        .bind(id)
        .bind(status)
        .bind(stortop::time::now() - expired_days_ago * DAY)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO order_addresses(store_id,order_id,chain,address) VALUES('a',?,'eip155:1','0xabc')")
        .bind(id)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO allocations(store_id,order_id,sku,quantity,state) VALUES('a',?,'sku',1,'released')")
        .bind(id)
        .execute(&app.db)
        .await
        .unwrap();
}
async fn count(app: &App, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.db).await.unwrap()
}

#[tokio::test]
async fn unpaid_orders_are_forgotten_a_month_after_their_window() {
    let app = app().await;
    customer(&app, "buyer", 0).await;
    order(&app, "old", "expired", 31).await;
    order(&app, "old_failed", "failed", 40).await;
    order(&app, "recent", "expired", 29).await;
    order(&app, "paid", "delivered", 400).await;
    order(&app, "reviewed", "manual_review", 400).await;
    order(&app, "open", "awaiting_payment", 0).await;
    // Even an "expired" one with something paid into it is not forgotten.
    order(&app, "late", "expired", 400).await;
    sqlx::query("INSERT INTO payments(store_id,order_id,transfer,amount,confirmed,block_time) VALUES('a','late','t','1',0,0)")
        .execute(&app.db)
        .await
        .unwrap();
    // One whose Orders row is still to be written stays until it is.
    order(&app, "untold", "expired", 400).await;
    sqlx::query(
        "INSERT INTO sales_outbox(store_id,order_id,status) VALUES('a','untold','manual_review')",
    )
    .execute(&app.db)
    .await
    .unwrap();
    assert!(stortop::retention::tick(&app).await.unwrap() >= 2);
    let kept: Vec<String> = sqlx::query_scalar("SELECT id FROM orders ORDER BY id")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(
        kept,
        ["late", "open", "paid", "recent", "reviewed", "untold"]
    );
    // Their stock holds went with them, the others' stayed.
    assert_eq!(count(&app, "SELECT COUNT(*) FROM allocations").await, 6);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM order_addresses").await, 6);
    // Nothing more to do.
    assert_eq!(stortop::retention::tick(&app).await.unwrap(), 0);
}

#[tokio::test]
async fn customers_nobody_has_seen_for_a_month_are_forgotten_unless_they_ordered() {
    let app = app().await;
    customer(&app, "buyer", 90).await;
    customer(&app, "browser", 31).await;
    customer(&app, "recent", 29).await;
    // Nothing in their bag: gone after a day, while one who has just come is not.
    customer(&app, "idle", 2).await;
    customer(&app, "fresh", 0).await;
    for who in ["browser", "recent", "buyer"] {
        sqlx::query("INSERT INTO carts(store_id,customer_hash,sku,quantity) VALUES('a',?,'sku',1)")
            .bind(stortop::crypto::hash(who))
            .execute(&app.db)
            .await
            .unwrap();
    }
    order(&app, "paid", "delivered", 400).await;
    stortop::retention::tick(&app).await.unwrap();
    // The customer with an order stays, with their bag. The idle browser's bag goes.
    assert_eq!(count(&app, "SELECT COUNT(*) FROM customers").await, 3);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM carts").await, 2);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM customers WHERE seen_at>unixepoch()-30*86400"
        )
        .await,
        2
    );
}

#[tokio::test]
async fn proofs_counters_and_webhooks_are_forgotten_in_bounded_batches() {
    let app = app().await;
    let now = stortop::time::now();
    for n in 0..1200i64 {
        sqlx::query("INSERT INTO altcha_replay(fingerprint,purpose,expires_at) VALUES(?,'p',?)")
            .bind(n.to_be_bytes().to_vec())
            .bind(now - 3600)
            .execute(&app.db)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO altcha_replay(fingerprint,purpose,expires_at) VALUES(x'ff','p',?)")
        .bind(now + 60)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO rate_limits(identity,bucket,window,count,expires_at) VALUES(x'01','b',1,1,?),(x'02','b',1,1,?)")
        .bind(now - 3600)
        .bind(now + 60)
        .execute(&app.db)
        .await
        .unwrap();
    for (id, age) in [("old", 31), ("new", 1)] {
        sqlx::query("INSERT INTO received_events(store_id,connection_id,id,body_hash,received_at) VALUES('a','conn',?,x'00',?)")
            .bind(id)
            .bind(now - age * DAY)
            .execute(&app.db)
            .await
            .unwrap();
    }
    stortop::retention::tick(&app).await.unwrap();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM altcha_replay").await, 1);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM rate_limits").await, 1);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT id FROM received_events")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        "new"
    );
}

#[tokio::test]
async fn webhooks_are_remembered_as_long_as_configured() {
    let mut app = app().await;
    std::sync::Arc::get_mut(&mut app)
        .unwrap()
        .config
        .received_events_days = 60;
    for (id, age) in [("old", 61), ("kept", 59)] {
        sqlx::query("INSERT INTO received_events(store_id,connection_id,id,body_hash,received_at) VALUES('a','conn',?,x'00',?)")
            .bind(id)
            .bind(stortop::time::now() - age * DAY)
            .execute(&app.db)
            .await
            .unwrap();
    }
    stortop::retention::tick(&app).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT id FROM received_events")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        "kept"
    );
}
