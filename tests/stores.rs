//! Store creation and source sync, with an in-memory source and a mock payment server.
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use stortop::{
    App, State as StorState,
    source::{
        Change, Failure, Fut, Source,
        sheet::{Cell, Tab},
    },
    stores::StoreId,
};
use tower::ServiceExt;
use zeroize::Zeroizing;

/// Spreadsheets in memory, by ID. `mem:<id>` names one.
#[derive(Default)]
struct Memory {
    sheets: Mutex<std::collections::HashMap<String, Vec<Tab>>>,
    read_only: Mutex<Vec<String>>,
    marks: Mutex<Vec<String>>,
}
impl Memory {
    fn add(&self, id: &str, tabs: Vec<Tab>) {
        self.sheets.lock().unwrap().insert(id.into(), tabs);
    }
    fn tab(&self, id: &str, title: &str) -> Tab {
        self.sheets.lock().unwrap()[id]
            .iter()
            .find(|t| t.title == title)
            .cloned()
            .unwrap_or_else(|| panic!("no tab {title}"))
    }
    fn titles(&self, id: &str) -> Vec<String> {
        self.sheets.lock().unwrap()[id]
            .iter()
            .map(|t| t.title.clone())
            .collect()
    }
    fn set(&self, id: &str, title: &str, row: usize, column: usize, value: &str) {
        let mut sheets = self.sheets.lock().unwrap();
        let tab = sheets
            .get_mut(id)
            .unwrap()
            .iter_mut()
            .find(|t| t.title == title)
            .unwrap();
        write(&mut tab.rows, row, column, value.into());
    }
}
fn write(rows: &mut Vec<Vec<String>>, row: usize, column: usize, value: String) {
    while rows.len() <= row {
        rows.push(Vec::new());
    }
    while rows[row].len() <= column {
        rows[row].push(String::new());
    }
    rows[row][column] = value;
}
/// A cell as Google reads it back: a date as its serial day number, a checkbox as a
/// boolean.
fn render(cell: &Cell) -> String {
    match cell {
        Cell::Header(s) | Cell::Text(s) | Cell::Formula(s) => s.clone(),
        Cell::Number(n) => n.to_string(),
        Cell::Date(d) => (*d as f64 / 86400.0 + 25569.0).to_string(),
        Cell::Check(b) => b.to_string(),
    }
}
impl Source for Memory {
    fn kind(&self) -> &'static str {
        "google"
    }
    fn id(&self, input: &str) -> Option<String> {
        input.strip_prefix("mem:").map(str::to_string)
    }
    fn account(&self) -> &str {
        "stor@example.iam.gserviceaccount.com"
    }
    fn read<'a>(&'a self, id: &'a str) -> Fut<'a, Vec<Tab>> {
        Box::pin(async move {
            self.sheets
                .lock()
                .unwrap()
                .get(id)
                .cloned()
                .ok_or_else(|| Failure::Unreachable.into())
        })
    }
    fn rows<'a>(
        &'a self,
        id: &'a str,
        tab: i64,
        start: usize,
        count: usize,
    ) -> Fut<'a, Vec<Vec<String>>> {
        Box::pin(async move {
            let sheets = self.sheets.lock().unwrap();
            let tab = sheets
                .get(id)
                .and_then(|tabs| tabs.iter().find(|t| t.id == tab))
                .ok_or(Failure::Unreachable)?;
            Ok(tab.rows.iter().skip(start).take(count).cloned().collect())
        })
    }
    fn apply<'a>(&'a self, id: &'a str, changes: &'a [Change]) -> Fut<'a, ()> {
        Box::pin(async move {
            if self.read_only.lock().unwrap().iter().any(|r| r == id) {
                return Err(Failure::ReadOnly.into());
            }
            let mut sheets = self.sheets.lock().unwrap();
            let tabs = sheets.get_mut(id).ok_or(Failure::Unreachable)?;
            for change in changes {
                match change {
                    Change::Add { tab, title } => tabs.push(Tab {
                        id: *tab,
                        title: title.clone(),
                        rows: Vec::new(),
                    }),
                    Change::Rename { tab, title } => {
                        tabs.iter_mut().find(|t| t.id == *tab).unwrap().title = title.clone()
                    }
                    Change::Write {
                        tab,
                        row,
                        column,
                        rows,
                    } => {
                        let t = tabs.iter_mut().find(|t| t.id == *tab).unwrap();
                        for (r, cells) in rows.iter().enumerate() {
                            for (c, cell) in cells.iter().enumerate() {
                                write(&mut t.rows, row + r, column + c, render(cell));
                            }
                        }
                    }
                    Change::Append { tab, rows } => {
                        let t = tabs.iter_mut().find(|t| t.id == *tab).unwrap();
                        t.rows
                            .extend(rows.iter().map(|r| r.iter().map(render).collect()));
                    }
                    Change::Stats { tab, .. } => {
                        let t = tabs.iter_mut().find(|t| t.id == *tab).unwrap();
                        t.rows = vec![vec!["Sales per day".into()]];
                    }
                    Change::Mark { store } => self.marks.lock().unwrap().push(store.clone()),
                }
            }
            Ok(())
        })
    }
}

const USDC: &str = "eip155:1/erc20:0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const ACCESS_HEADER: [&str; 7] = ["Key", "SKU", "Product", "From", "Until", "Revoked", "Order"];

/// A payment server for project `shop` that accepts the key `prf_key`.
async fn payment_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (hooks, views) = (calls.clone(), calls.clone());
    // Each order gets its own payment address.
    let addresses = Arc::new(Mutex::new(0u32));
    let authorized = |h: &HeaderMap| h["authorization"] == "Bearer prf_key";
    let server = Router::new()
        .route(
            "/v1/projects/shop/references/{reference}",
            axum::routing::put(move |h: HeaderMap| {
                let addresses = addresses.clone();
                async move {
                    if !authorized(&h) {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    let n = {
                        let mut n = addresses.lock().unwrap();
                        *n += 1;
                        *n
                    };
                    Ok(Json(json!({"destinations":[
                        {"chain":"eip155:1","address":format!("0x{n:040x}")}
                    ]})))
                }
            }),
        )
        .route(
            "/v1/projects/shop",
            get(move |h: HeaderMap| {
                let calls = views.clone();
                async move {
                    if !authorized(&h) {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    calls.lock().unwrap().push("view".into());
                    Ok(Json(
                        json!({"project":"shop","chains":[{"id":"eip155:1","name":"Ethereum",
                        "assets":[{"id":USDC,"symbol":"USDC","decimals":6},
                                  {"id":"eip155:1/slip44:60","symbol":"ETH","decimals":18}]}]}),
                    ))
                }
            }),
        )
        .route(
            "/v1/projects/shop/webhooks",
            post(move |h: HeaderMap, Json(body): Json<Value>| {
                let calls = hooks.clone();
                async move {
                    if !authorized(&h) {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    assert!(
                        body["url"]
                            .as_str()
                            .unwrap()
                            .starts_with("http://stor:8081/v1/webhooks/hook_")
                    );
                    assert_eq!(body["events"], json!(["seen", "confirmed"]));
                    calls.lock().unwrap().push("webhook".into());
                    Ok(Json(json!({"id":"wh_1","secret":
                        stortop::payroof::signature::encode_webhook_secret(&[3; 32])})))
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
    (origin, calls)
}

async fn stor(api: &str) -> (App, Arc<Memory>) {
    let mut config: stortop::config::Config = toml::from_str(
        r#"bind="0.0.0.0:8081"
origin="http://stor:8081"
store_suffix="stor.localhost:8081"
database="sqlite::memory:"
payroof_origins=["http://placeholder"]
development=true
"#,
    )
    .unwrap();
    config.payroof_origins = vec![api.into()];
    config.limits.create_per_minute = 100;
    config.limits.stores_per_day = 100;
    let memory = Arc::new(Memory::default());
    let app = StorState::new(
        config,
        stortop::db::connect("sqlite::memory:").await.unwrap(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        vec![memory.clone()],
    );
    (app, memory)
}

/// A store-creation proof whose answer is counter zero, so solving it is instant.
fn proof() -> Value {
    let challenge = altcha::create_challenge(altcha::CreateChallengeOptions {
        algorithm: "PBKDF2/SHA-256".into(),
        cost: 5000,
        counter: Some(0),
        key_prefix_length: Some(4),
        hmac_signature_secret: Some("test".into()),
        expires_at: Some(stortop::time::now() + 120),
        data: Some([("purpose".to_string(), json!("store"))].into()),
        ..Default::default()
    })
    .unwrap();
    let solution = altcha::solve_challenge(altcha::SolveChallengeOptions::new(&challenge))
        .unwrap()
        .unwrap();
    json!({"challenge": challenge, "solution": solution})
}

async fn create(app: &App, body: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
    let mut request = axum::http::Request::builder()
        .method("POST")
        .uri("/v1/stores")
        .header("host", "stor:8081")
        .header("content-type", "application/json");
    for (k, v) in headers {
        request = request.header(*k, *v);
    }
    let mut body = body;
    body["altcha"] = proof();
    let response = stortop::http::router(app.clone())
        .oneshot(
            request
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    9,
                ))))
                .body(axum::body::Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn store(app: &App, slug: &str) -> StoreId {
    StoreId(
        sqlx::query_scalar("SELECT id FROM stores WHERE slug=?")
            .bind(slug)
            .fetch_one(&app.db)
            .await
            .unwrap(),
    )
}

#[tokio::test]
async fn one_request_maps_a_subdomain_to_a_prepared_sheet_for_good() {
    let (api, calls) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add(
        "fresh",
        vec![Tab {
            id: 0,
            title: "Sheet1".into(),
            rows: Vec::new(),
        }],
    );
    let payments = json!({"url": format!("{api}/v1/projects/shop"), "key": "prf_key"});
    let (status, body) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:fresh","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["url"], "http://shop.stor.localhost:8081");
    assert_eq!(body["aliases"], json!([]));
    // The empty tab became the Catalog. The others were added, History with its Stats.
    assert_eq!(
        memory.titles("fresh"),
        [
            "Catalog", "Tokens", "Branding", "Payments", "Access", "History", "Stats"
        ]
    );
    assert_eq!(*memory.marks.lock().unwrap(), ["shop"]);
    let catalog = memory.tab("fresh", "Catalog");
    assert_eq!(catalog.rows.len(), 34);
    assert_eq!(memory.tab("fresh", "Access").rows, [ACCESS_HEADER]);
    assert_eq!(catalog.rows[1][3], "12 USD");
    let tokens = memory.tab("fresh", "Tokens");
    assert_eq!(tokens.rows[1][..3], ["USDC", "Ethereum", USDC]);
    assert_eq!(tokens.rows[1][4], "1");
    let payments_tab = memory.tab("fresh", "Payments");
    assert_eq!(payments_tab.rows[1][1], format!("{api}/v1/projects/shop"));
    assert_eq!(payments_tab.rows[2][1], "prf_key");
    // Nothing about the key is kept until the source is read.
    assert_eq!(*calls.lock().unwrap(), ["view"]);
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM connections")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(kept, 0);

    memory.add("other", vec![]);
    memory.add("viewer", vec![]);
    memory.read_only.lock().unwrap().push("viewer".into());
    for (subdomain, source, status, code) in [
        ("shop", "mem:other", StatusCode::CONFLICT, "subdomain_taken"),
        ("shop-2", "mem:fresh", StatusCode::CONFLICT, "source_in_use"),
        (
            "Shop",
            "mem:other",
            StatusCode::BAD_REQUEST,
            "invalid_subdomain",
        ),
        (
            "admin",
            "mem:other",
            StatusCode::BAD_REQUEST,
            "subdomain_reserved",
        ),
        (
            "free-porn",
            "mem:other",
            StatusCode::BAD_REQUEST,
            "subdomain_reserved",
        ),
        (
            "pay-pal",
            "mem:other",
            StatusCode::BAD_REQUEST,
            "subdomain_reserved",
        ),
        (
            "viewer",
            "mem:viewer",
            StatusCode::UNPROCESSABLE_ENTITY,
            "source_read_only",
        ),
        (
            "missing",
            "mem:missing",
            StatusCode::UNPROCESSABLE_ENTITY,
            "source_unreachable",
        ),
        (
            "link",
            "https://example.com/x",
            StatusCode::BAD_REQUEST,
            "invalid_source",
        ),
    ] {
        let (got, body) = create(&app, json!({"subdomain":subdomain,"source":source}), &[]).await;
        assert_eq!(
            (got, body["error"].as_str()),
            (status, Some(code)),
            "{subdomain}"
        );
    }
    let (got, body) = create(
        &app,
        json!({"subdomain":"elsewhere","source":"mem:other",
               "payments":{"url":"https://evil.example/v1/projects/shop","key":"prf_key"}}),
        &[],
    )
    .await;
    assert_eq!(
        (got, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_payments"))
    );
    // A browser request rides no cookie without its Origin.
    let (got, _) = create(
        &app,
        json!({"subdomain":"cookie","source":"mem:other"}),
        &[("cookie", "a=b")],
    )
    .await;
    assert_eq!(got, StatusCode::FORBIDDEN);
    let (got, _) = create(
        &app,
        json!({"subdomain":"cross","source":"mem:other"}),
        &[("origin", "http://evil.example")],
    )
    .await;
    assert_eq!(got, StatusCode::FORBIDDEN);
    // Fair use: a client creates only so many stores a day.
    let mut strict = app.config.clone();
    strict.limits.stores_per_day = 1;
    let limited = StorState::new(
        strict,
        app.db.clone(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        vec![memory.clone()],
    );
    let (got, _) = create(
        &limited,
        json!({"subdomain":"quota","source":"mem:other"}),
        &[],
    )
    .await;
    assert_eq!(got, StatusCode::TOO_MANY_REQUESTS);
    // The mapping can't be changed afterwards.
    assert!(
        sqlx::query("UPDATE stores SET source_id='other' WHERE slug='shop'")
            .execute(&app.db)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_sync_publishes_the_sheet_and_reports_in_it() {
    let (api, calls) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("sheet", vec![]);
    let payments = json!({"url": format!("{api}/v1/projects/shop"), "key": "prf_key"});
    let (status, _) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let shop = store(&app, "shop").await;
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        memory.tab("sheet", "Payments").rows[3][1],
        "Live · 33 products · no USD rate for ETH: click Allow access on Google's external data warning"
    );
    assert_eq!(*calls.lock().unwrap(), ["view", "view", "webhook"]);
    let catalog = stortop::http::router(app.clone())
        .oneshot(
            axum::http::Request::builder()
                .uri("/v1/catalog")
                .header("host", "shop.stor.localhost:8081")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(catalog.status(), StatusCode::OK);
    let catalog: Value = serde_json::from_slice(
        &axum::body::to_bytes(catalog.into_body(), 1 << 20)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(catalog["status"]["status"], "active");
    assert_eq!(catalog["products"].as_array().unwrap().len(), 33);
    // `api-credits`, first by SKU: $30, in USDC only while ETH has no rate.
    assert_eq!(catalog["products"][0]["price"], "$30");
    assert_eq!(
        catalog["products"][0]["payment_options"],
        json!([{"asset": USDC, "amount": "30000000"}])
    );
    // Typed over, ETH's rate makes it a way to pay dollar prices.
    memory.set("sheet", "Tokens", 2, 4, "3000");
    stortop::source::sync(&app, &shop).await.unwrap();
    let options: String = sqlx::query_scalar(
        "SELECT payments_json FROM products WHERE store_id=? AND sku='api-credits'",
    )
    .bind(&shop.0)
    .fetch_one(&app.db)
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&options).unwrap(),
        json!([{"asset":USDC,"amount":"30"},{"asset":"eip155:1/slip44:60","amount":"0.01"}])
    );

    // A mistake is reported in the sheet. The last good catalog stays live.
    memory.set("sheet", "Catalog", 2, 3, "25 DAI");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        memory.tab("sheet", "Payments").rows[3][1],
        "Error: Catalog ui-kit: DAI is not in the Tokens tab"
    );
    let live: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE store_id=? AND active=1")
            .bind(&shop.0)
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(live, 33);
    // An unchanged key is not connected again.
    memory.set("sheet", "Catalog", 2, 3, "25 usdc\n0.01 ETH");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        memory.tab("sheet", "Payments").rows[3][1],
        "Live · 33 products"
    );
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| *c == "webhook")
            .count(),
        1
    );
    // A CoinGecko rate older than two hours isn't used. One over 45 minutes old makes
    // Stor write the fetching cell again, at most once per 45 minutes.
    let now = stortop::time::now();
    memory.set("sheet", "Tokens", 2, 5, &(now - 3 * 3600).to_string());
    memory.set("sheet", "Tokens", 0, 13, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        memory.tab("sheet", "Payments").rows[3][1],
        "Live · 33 products · USD rate out of date for ETH"
    );
    let tokens = memory.tab("sheet", "Tokens");
    assert!(tokens.rows[0][13].starts_with("=IMPORTDATA("));
    let options: String = sqlx::query_scalar(
        "SELECT payments_json FROM products WHERE store_id=? AND sku='api-credits'",
    )
    .bind(&shop.0)
    .fetch_one(&app.db)
    .await
    .unwrap();
    assert_eq!(options, format!(r#"[{{"asset":"{USDC}","amount":"30"}}]"#));
    memory.set("sheet", "Tokens", 0, 13, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(memory.tab("sheet", "Tokens").rows[0][13], "");
    memory.set("sheet", "Tokens", 2, 5, &(now - 60).to_string());
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        memory.tab("sheet", "Payments").rows[3][1],
        "Live · 33 products"
    );
    // A deleted History tab comes back.
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .retain(|t| t.title != "History");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(memory.titles("sheet").contains(&"History".to_string()));
}

#[tokio::test]
async fn an_unreachable_sheet_ends_its_store_after_the_grace_period() {
    let (api, _) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("gone", vec![]);
    let (status, _) = create(&app, json!({"subdomain":"gone","source":"mem:gone"}), &[]).await;
    assert_eq!(status, StatusCode::CREATED);
    let gone = store(&app, "gone").await;
    memory.sheets.lock().unwrap().remove("gone");
    assert!(stortop::source::sync(&app, &gone).await.is_err());
    let state: (String, Option<i64>) =
        sqlx::query_as("SELECT status,failing_since FROM stores WHERE id=?")
            .bind(&gone.0)
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(state.0, "active");
    assert!(state.1.is_some());
    sqlx::query("UPDATE stores SET failing_since=? WHERE id=?")
        .bind(stortop::time::now() - 7 * 86400)
        .bind(&gone.0)
        .execute(&app.db)
        .await
        .unwrap();
    assert!(stortop::source::sync(&app, &gone).await.is_err());
    let status: String = sqlx::query_scalar("SELECT status FROM stores WHERE id=?")
        .bind(&gone.0)
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(status, "inactive");
    let mut h = HeaderMap::new();
    h.insert("host", "gone.stor.localhost:8081".parse().unwrap());
    assert!(stortop::stores::from_host(&app, &h).await.is_err());
    // The address stays taken. The sheet may start a new store.
    memory.add("gone", vec![]);
    let (status, body) = create(&app, json!({"subdomain":"gone","source":"mem:gone"}), &[]).await;
    assert_eq!(body["error"], "subdomain_taken", "{status}");
    let (status, _) = create(&app, json!({"subdomain":"again","source":"mem:gone"}), &[]).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn paid_orders_are_appended_to_history_once() {
    let (api, _) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("sheet", vec![]);
    let payments = json!({"url": format!("{api}/v1/projects/shop"), "key": "prf_key"});
    create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    let shop = store(&app, "shop").await;
    stortop::source::sync(&app, &shop).await.unwrap();
    let connection: String = sqlx::query_scalar("SELECT id FROM connections WHERE store_id=?")
        .bind(&shop.0)
        .fetch_one(&app.db)
        .await
        .unwrap();
    let customer = stortop::crypto::hash("customer");
    sqlx::query("INSERT INTO customers(store_id,id_hash,created_at) VALUES(?,?,0)")
        .bind(&shop.0)
        .bind(&customer)
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,address,items_json,delivery_ciphertext,created_at,expires_at) VALUES(?,'ord_1',?,?,'ord_1','awaiting_payment','eip155:1',?,'50000000','0xabc',?,'unused',86400,?)")
        .bind(&shop.0)
        .bind(&customer)
        .bind(&connection)
        .bind(USDC)
        .bind(r#"[{"sku":"license","title":"Pro license","quantity":2,"unit_amount":"25000000"}]"#)
        .bind(stortop::time::now() + 600)
        .execute(&app.db)
        .await
        .unwrap();
    for status in ["delivered", "delivered"] {
        sqlx::query("UPDATE orders SET status=?,transaction_id='0xtx' WHERE id='ord_1'")
            .bind(status)
            .execute(&app.db)
            .await
            .unwrap();
    }
    stortop::source::history::tick(&app).await.unwrap();
    stortop::source::history::tick(&app).await.unwrap();
    let history = memory.tab("sheet", "History");
    assert_eq!(history.rows.len(), 2);
    assert_eq!(
        history.rows[1],
        [
            "25570",
            "ord_1",
            "license",
            "Pro license",
            "2",
            "50",
            "USDC",
            "Ethereum",
            "delivered",
            "0xtx"
        ]
    );
}

#[tokio::test]
async fn stor_answers_on_its_origin_and_aliases_only() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let mut config = app.config.clone();
    config.origin_aliases = vec!["http://127.0.0.1:8081".into()];
    config.store_suffix_aliases = vec!["stor.home:8081".into()];
    let app = StorState::new(
        config,
        app.db.clone(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        app.sources.clone(),
    );
    for (host, status) in [
        ("stor:8081", StatusCode::OK),
        ("127.0.0.1:8081", StatusCode::OK),
        ("elsewhere:8081", StatusCode::NOT_FOUND),
        ("shop.stor.localhost:8081", StatusCode::NOT_FOUND),
    ] {
        let response = stortop::http::router(app.clone())
            .oneshot(
                axum::http::Request::builder()
                    .uri("/v1/info")
                    .header("host", host)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{host}");
        if status == StatusCode::OK {
            let body: Value = serde_json::from_slice(
                &axum::body::to_bytes(response.into_body(), 4096)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                body,
                json!({"store_suffix":"stor.localhost:8081",
                       "share_with":"stor@example.iam.gserviceaccount.com"})
            );
        }
    }
    // A store answers under every suffix. Nothing else does.
    sqlx::query("INSERT INTO stores(id,slug,source_kind,source_id,metadata_json,created_at) VALUES('s','shop','google','x','{}',0)")
        .execute(&app.db)
        .await
        .unwrap();
    for (host, found) in [
        ("shop.stor.localhost:8081", true),
        ("shop.stor.home:8081", true),
        ("shop.elsewhere:8081", false),
        ("stor.home:8081", false),
    ] {
        let mut h = HeaderMap::new();
        h.insert("host", host.parse().unwrap());
        assert_eq!(
            stortop::stores::from_host(&app, &h).await.is_ok(),
            found,
            "{host}"
        );
    }
}

/// A request to Stor's router: status, JSON body and headers.
async fn call(
    app: &App,
    method: &str,
    host: &str,
    path: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value, HeaderMap) {
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    if body.is_some() {
        request = request
            .header("content-type", "application/json")
            .header("origin", format!("http://{host}"));
    }
    for (k, v) in headers {
        request = request.header(*k, *v);
    }
    let response = stortop::http::router(app.clone())
        .oneshot(
            request
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    9,
                ))))
                .body(body.map_or_else(axum::body::Body::empty, |b| {
                    axum::body::Body::from(b.to_string())
                }))
                .unwrap(),
        )
        .await
        .unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        headers,
    )
}

/// A buyer on a storefront: their customer cookie, from their first visit.
struct Buyer {
    host: String,
    cookie: String,
}
impl Buyer {
    async fn visit(app: &App, slug: &str) -> Self {
        let host = format!("{slug}.stor.localhost:8081");
        let (status, _, headers) = call(app, "GET", &host, "/v1/catalog", None, &[]).await;
        assert_eq!(status, StatusCode::OK);
        let cookie = headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        Self { host, cookie }
    }
    async fn send(
        &self,
        app: &App,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let (status, value, _) = call(
            app,
            method,
            &self.host,
            path,
            body,
            &[("cookie", &self.cookie)],
        )
        .await;
        (status, value)
    }
    async fn product(&self, app: &App, sku: &str) -> Value {
        let (_, catalog) = self.send(app, "GET", "/v1/catalog", None).await;
        catalog["products"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["sku"] == sku)
            .cloned()
            .unwrap()
    }
    /// Checks out the whole bag in USDC.
    async fn checkout(&self, app: &App, store: &StoreId) -> (StatusCode, Value) {
        let (_, cart) = self.send(app, "GET", "/v1/cart", None).await;
        let skus: Vec<Value> = cart["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["sku"].clone())
            .collect();
        let body = json!({"asset": USDC, "skus": skus, "altcha": proof_for(&format!("checkout:{}", store.0))});
        self.send(app, "POST", "/v1/checkout", Some(body)).await
    }
}

fn proof_for(purpose: &str) -> Value {
    let challenge = altcha::create_challenge(altcha::CreateChallengeOptions {
        algorithm: "PBKDF2/SHA-256".into(),
        cost: 5000,
        counter: Some(0),
        key_prefix_length: Some(4),
        hmac_signature_secret: Some("test".into()),
        expires_at: Some(stortop::time::now() + 120),
        data: Some([("purpose".to_string(), json!(purpose))].into()),
        ..Default::default()
    })
    .unwrap();
    let solution = altcha::solve_challenge(altcha::SolveChallengeOptions::new(&challenge))
        .unwrap()
        .unwrap();
    json!({"challenge": challenge, "solution": solution})
}

/// The payment server confirms that `order` (as checkout returned it) is paid in full.
async fn confirm(app: &App, store: &StoreId, order: &Value) {
    let hook: String =
        sqlx::query_scalar("SELECT hook_id FROM connections WHERE store_id=? AND status='active'")
            .bind(&store.0)
            .fetch_one(&app.db)
            .await
            .unwrap();
    let id = format!("evt_{}", order["id"].as_str().unwrap());
    let body = json!({"id": id, "event": "confirmed", "project": "shop",
        "reference": order["id"], "chain": "eip155:1", "asset": USDC,
        "address": order["address"], "transfer": format!("{id}:0"), "transaction": "0xtx",
        "amount": order["amount"], "block": {"height": "1", "hash": "0xblock"}})
    .to_string();
    let now = stortop::time::now();
    let signature = stortop::payroof::signature::sign_webhook(&[3; 32], now, body.as_bytes());
    let response = stortop::http::router(app.clone())
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri(format!("/v1/webhooks/{hook}"))
                .header("host", "stor:8081")
                .header("payroof-id", &id)
                .header("payroof-timestamp", now.to_string())
                .header("payroof-signature", signature)
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                    [127, 0, 0, 1],
                    9,
                ))))
                .body(axum::body::Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

/// What `key` holds of `sku`, from the access check an app makes.
async fn check(app: &App, key: &str, sku: &str) -> Value {
    let (status, value, headers) = call(
        app,
        "GET",
        "shop.stor.localhost:8081",
        &format!("/v1/access?sku={sku}"),
        None,
        &[("authorization", &format!("Bearer {key}"))],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert!(headers.get("set-cookie").is_none());
    value
}

/// Seconds since the Unix epoch of an RFC 3339 time.
fn unix(time: &Value) -> i64 {
    chrono::DateTime::parse_from_rfc3339(time.as_str().unwrap())
        .unwrap()
        .timestamp()
}

#[tokio::test]
async fn access_is_bought_checked_renewed_and_revoked_in_the_sheet() {
    let (api, _) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("sheet", vec![]);
    let payments = json!({"url": format!("{api}/v1/projects/shop"), "key": "prf_key"});
    create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    let shop = store(&app, "shop").await;
    // One sponsor slot sold by the month, and an app sold for good.
    {
        let mut sheets = memory.sheets.lock().unwrap();
        let catalog = sheets
            .get_mut("sheet")
            .unwrap()
            .iter_mut()
            .find(|t| t.title == "Catalog")
            .unwrap();
        let row = |cells: [&str; 8]| cells.map(str::to_string).to_vec();
        catalog.rows = vec![
            row([
                "SKU",
                "Title",
                "Description",
                "Price",
                "Stock",
                "Access",
                "Images",
                "Delivery",
            ]),
            row([
                "slot",
                "Top slot",
                "",
                "10 USDC",
                "1",
                "1 month",
                "",
                "Send your logo",
            ]),
            row([
                "app",
                "The app",
                "",
                "5 USDC",
                "100",
                "lifetime",
                "",
                "Download link",
            ]),
        ];
    }
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(memory.tab("sheet", "Payments").rows[3][1].starts_with("Live · 2 products"));

    // A seller's site sends its advertiser here with its own key for the slot.
    let key = "campaign-7d1f0c2e-5b8a-4e61";
    let advertiser = Buyer::visit(&app, "shop").await;
    let (status, bag) = advertiser
        .send(&app, "PATCH", "/v1/cart", Some(json!({"access": key})))
        .await;
    assert_eq!(
        (status, bag["access"].as_str()),
        (StatusCode::OK, Some(key))
    );
    let (status, _) = advertiser
        .send(&app, "PATCH", "/v1/cart", Some(json!({"access": "short"})))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(advertiser.product(&app, "slot").await["access"], "1 month");
    // Two months of the slot: the quantity counts periods and takes one unit of stock.
    let (status, bag) = advertiser
        .send(&app, "PUT", "/v1/cart/slot", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["renewal"], false);
    let (status, order) = advertiser.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(order["status"], "awaiting_payment");
    assert_eq!(check(&app, key, "slot").await["active"], false);
    confirm(&app, &shop, &order).await;
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let (_, paid) = advertiser.send(&app, "GET", &path, None).await;
    assert_eq!(paid["status"], "delivered");
    assert_eq!(paid["access"], key);
    // Two periods are one purchase, delivered once.
    assert_eq!(paid["delivery"], json!(["Send your logo"]));
    let answer = check(&app, key, "slot").await;
    assert_eq!(
        (answer["active"].as_bool(), answer["title"].as_str()),
        (Some(true), Some("Top slot"))
    );
    let until = unix(&answer["until"]);
    let since = unix(&answer["since"]);
    assert!(
        (59 * 86400..=62 * 86400).contains(&(until - since)),
        "{answer}"
    );
    // The slot is taken: nobody else can buy it.
    let other = Buyer::visit(&app, "shop").await;
    assert_eq!(other.product(&app, "slot").await["available"], 0);
    let (status, _) = other
        .send(&app, "PUT", "/v1/cart/slot", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The grant is appended to the Access tab, which decides from the next read on.
    stortop::source::access::tick(&app).await.unwrap();
    let tab = memory.tab("sheet", "Access");
    assert_eq!(tab.rows.len(), 2);
    assert_eq!(tab.rows[1][..3], [key, "slot", "Top slot"]);
    assert_eq!(
        (tab.rows[1][5].as_str(), tab.rows[1][6].as_str()),
        ("false", order["id"].as_str().unwrap())
    );
    // A read that began before the append doesn't take it away...
    sqlx::query("UPDATE stores SET access_read_at=0 WHERE id=?")
        .bind(&shop.0)
        .execute(&app.db)
        .await
        .unwrap();
    memory.set("sheet", "Access", 1, 5, "true");
    stortop::source::access::publish(&app, &shop, &[], 0)
        .await
        .unwrap();
    assert_eq!(check(&app, key, "slot").await["active"], true);
    // ...a later one does: the merchant ticked Revoked.
    sqlx::query("UPDATE access_outbox SET appended_at=appended_at-10")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(check(&app, key, "slot").await["active"], false);
    assert_eq!(other.product(&app, "slot").await["available"], 1);
    // Unticked, the key holds the slot again, and its bag renews it without stock.
    memory.set("sheet", "Access", 1, 5, "false");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(check(&app, key, "slot").await["until"], answer["until"]);
    let slot = advertiser.product(&app, "slot").await;
    assert_eq!(
        (slot["available"].as_i64(), slot["renewal"].as_bool()),
        (Some(0), Some(true))
    );
    let (status, bag) = advertiser
        .send(&app, "PUT", "/v1/cart/slot", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(
        (status, bag["items"][0]["renewal"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    let (status, renewal) = advertiser.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{renewal}");
    confirm(&app, &shop, &renewal).await;
    let renewed = check(&app, key, "slot").await;
    assert_eq!(renewed["since"], answer["since"]);
    assert!(
        (28 * 86400..=31 * 86400).contains(&(unix(&renewed["until"]) - until)),
        "{renewed}"
    );
    stortop::source::access::tick(&app).await.unwrap();
    assert_eq!(memory.tab("sheet", "Access").rows.len(), 3);

    // Without a key in the bag, Stor issues one, and lifetime access is bought once.
    let buyer = Buyer::visit(&app, "shop").await;
    buyer
        .send(&app, "PUT", "/v1/cart/app", Some(json!({"quantity": 1})))
        .await;
    let (_, order) = buyer.checkout(&app, &shop).await;
    confirm(&app, &shop, &order).await;
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let (_, paid) = buyer.send(&app, "GET", &path, None).await;
    let issued = paid["access"].as_str().unwrap().to_string();
    assert!(issued.starts_with("key_"));
    let answer = check(&app, &issued, "app").await;
    assert_eq!(
        (answer["active"].as_bool(), answer["until"].is_null()),
        (Some(true), true)
    );
    let (_, bag) = buyer
        .send(&app, "PUT", "/v1/cart/app", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(bag["access"], issued.as_str());
    let (status, refused) = buyer.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("access_held"))
    );

    // Every product a key holds, and what isn't access.
    let (status, all, _) = call(
        &app,
        "GET",
        "shop.stor.localhost:8081",
        "/v1/access",
        None,
        &[("authorization", &format!("bearer {key}"))],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all["access"].as_array().unwrap().len(), 1);
    assert_eq!(check(&app, key, "app").await["active"], false);
    assert_eq!(
        check(&app, "unknown-key-0000000000", "slot").await["active"],
        false
    );
    for (headers, expected) in [
        (vec![], StatusCode::UNAUTHORIZED),
        (
            vec![("authorization", "Bearer short")],
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, _, headers) = call(
            &app,
            "GET",
            "shop.stor.localhost:8081",
            "/v1/access",
            None,
            &headers,
        )
        .await;
        assert_eq!(status, expected);
        assert!(headers.get("set-cookie").is_none());
    }
    // A page on another site may ask too.
    let (status, _, headers) = call(
        &app,
        "OPTIONS",
        "shop.stor.localhost:8081",
        "/v1/access",
        None,
        &[
            ("origin", "https://example.com"),
            ("access-control-request-headers", "authorization"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(headers["access-control-allow-headers"], "authorization");

    // A deleted Access tab comes back with everything it held: deleting it revokes nothing.
    stortop::source::access::tick(&app).await.unwrap();
    stortop::source::sync(&app, &shop).await.unwrap();
    let rows = memory.tab("sheet", "Access").rows;
    assert_eq!(rows.len(), 4, "{rows:#?}");
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .retain(|t| t.title != "Access");
    stortop::source::sync(&app, &shop).await.unwrap();
    let restored = memory.tab("sheet", "Access").rows;
    assert_eq!(restored.len(), rows.len());
    assert_eq!(restored[0], ACCESS_HEADER);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(check(&app, key, "slot").await["until"], renewed["until"]);
    assert_eq!(check(&app, &issued, "app").await["active"], true);
}
