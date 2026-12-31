//! Store creation and source sync, with an in-memory source and a mock payment server.
use axum::{
    Json, Router,
    extract::Path,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use stortop::{
    App, State as StorState,
    source::{
        Change, Download, Failure, File, Fut, Source,
        sheet::{Cell, Tab},
    },
    stores::StoreId,
};
use tower::ServiceExt;
use zeroize::Zeroizing;

/// A Drive file shared with Stor: its type, its name and its bytes.
type Shared = (String, String, Vec<u8>);

/// Spreadsheets in memory, by ID. `mem:<id>` names one.
#[derive(Default)]
struct Memory {
    sheets: Mutex<std::collections::HashMap<String, Vec<Tab>>>,
    read_only: Mutex<Vec<String>>,
    marks: Mutex<Vec<String>>,
    /// Drive files the merchant shared with Stor, by ID: type, name and bytes.
    files: Mutex<std::collections::HashMap<String, Shared>>,
    /// Reverse the Products' rows once, after the next full read: the merchant sorts them
    /// while Stor is at work.
    shuffle: Mutex<bool>,
    /// The `Range` each download asked for.
    downloads: Mutex<Vec<Option<String>>>,
}
impl Memory {
    fn share(&self, id: &str, mime: &str, name: &str, bytes: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .insert(id.into(), (mime.into(), name.into(), bytes.to_vec()));
    }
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
        Cell::Empty => String::new(),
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
            let mut sheets = self.sheets.lock().unwrap();
            let read = sheets.get(id).cloned().ok_or(Failure::Unreachable)?;
            if std::mem::take(&mut *self.shuffle.lock().unwrap()) {
                let tabs = sheets.get_mut(id).unwrap();
                let products = tabs.iter_mut().find(|t| t.title == "Products").unwrap();
                products.rows[1..].reverse();
            }
            Ok(read)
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
                        title: title.clone(),
                        ..Tab::of(*tab, Vec::new())
                    }),
                    Change::Map { tab, merges, .. } => {
                        let t = tabs.iter_mut().find(|t| t.id == *tab).unwrap();
                        t.merges = merges.clone();
                    }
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
                                // `{}` clears a cell: a block written over others keeps none.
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
                    Change::Format { tab, .. } => {
                        assert!(tabs.iter().any(|t| t.id == *tab));
                    }
                    Change::Mark { store } => self.marks.lock().unwrap().push(store.clone()),
                }
            }
            Ok(())
        })
    }
    fn file<'a>(&'a self, id: &'a str) -> Fut<'a, File> {
        Box::pin(async move {
            let files = self.files.lock().unwrap();
            let (mime, name, _) = files.get(id).ok_or(Failure::Unreachable)?;
            Ok(File {
                mime: mime.clone(),
                name: name.clone(),
            })
        })
    }
    fn download<'a>(&'a self, id: &'a str, range: Option<&'a str>) -> Fut<'a, Download> {
        Box::pin(async move {
            self.downloads
                .lock()
                .unwrap()
                .push(range.map(str::to_string));
            let files = self.files.lock().unwrap();
            let (mime, _, bytes) = files.get(id).ok_or(Failure::Unreachable)?;
            let len = bytes.len();
            let wanted = range
                .and_then(|r| r.strip_prefix("bytes=")?.split_once('-'))
                .map(
                    |(from, to)| match (from.parse::<usize>(), to.parse::<usize>()) {
                        (Ok(from), Ok(to)) => (from, to.min(len - 1)),
                        (Ok(from), Err(_)) => (from, len - 1),
                        (Err(_), Ok(last)) => (len.saturating_sub(last), len - 1),
                        _ => (0, len - 1),
                    },
                );
            Ok(match wanted {
                Some((from, _)) if from >= len => Download {
                    status: 416,
                    content_type: mime.clone(),
                    length: Some(0),
                    range: Some(format!("bytes */{len}")),
                    body: axum::body::Body::empty(),
                },
                Some((from, to)) => Download {
                    status: 206,
                    content_type: mime.clone(),
                    length: Some((to - from + 1) as u64),
                    range: Some(format!("bytes {from}-{to}/{len}")),
                    body: axum::body::Body::from(bytes[from..=to].to_vec()),
                },
                None => Download {
                    status: 200,
                    content_type: mime.clone(),
                    length: Some(len as u64),
                    range: None,
                    body: axum::body::Body::from(bytes.clone()),
                },
            })
        })
    }
}

const USDC: &str = "eip155:1/erc20:0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
/// The merchant's tabs in these tests stand in an order of their own, with a column Stor
/// doesn't know: it finds its columns by name.
const PRODUCT_HEADER: [&str; 27] = [
    "SKU",
    "Title",
    "Description",
    "Price",
    "Stock",
    "Duration",
    "From",
    "Until",
    "Ask",
    "Images",
    "Delivery",
    "My notes",
    "Show",
    "Type",
    "Seats",
    "Map",
    "Date",
    "Details",
    "Address",
    "Section",
    "Hours",
    "Goal",
    "Tags",
    "Files",
    "Slug",
    "Left",
    "Status",
];
const POST_HEADER: [&str; 14] = [
    "Publish", "Access", "Title", "Body", "Media", "ID", "Price", "Teaser", "Layout", "Status",
    "Section", "Chapter", "Preview", "Slug",
];
const ACCESS_HEADER: [&str; 7] = ["Key", "SKU", "Product", "From", "Until", "Revoked", "Order"];

/// A payment server for project `shop` that accepts the key `prf_key`. Once `full` is
/// among its calls, it takes no new references.
async fn payment_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (hooks, views, references) = (calls.clone(), calls.clone(), calls.clone());
    let rated = calls.clone();
    // Each reference has an address of its own, the same however often it is asked for.
    let addresses = Arc::new(Mutex::new(Vec::<String>::new()));
    let authorized = |h: &HeaderMap| h["authorization"] == "Bearer prf_key";
    let server = Router::new()
        .route(
            "/v1/references/{reference}",
            axum::routing::put(move |Path(reference): Path<String>, h: HeaderMap| {
                let addresses = addresses.clone();
                let full = references.lock().unwrap().iter().any(|c| c == "full");
                async move {
                    if !authorized(&h) {
                        return Err((StatusCode::UNAUTHORIZED, Json(Value::Null)));
                    }
                    if full {
                        return Err((
                            StatusCode::INSUFFICIENT_STORAGE,
                            Json(json!({"error":"storage_low"})),
                        ));
                    }
                    let n = {
                        let mut known = addresses.lock().unwrap();
                        if !known.contains(&reference) {
                            known.push(reference.clone());
                        }
                        known.iter().position(|r| *r == reference).unwrap() + 1
                    };
                    Ok(Json(json!({"destinations":[
                        {"chain":"eip155:1","address":format!("0x{n:040x}")}
                    ]})))
                }
            }),
        )
        // CoinGecko, which answers while `no rates` is not among the calls.
        .route(
            "/rates",
            get(move || {
                let down = rated.lock().unwrap().iter().any(|c| c == "no rates");
                async move {
                    if down {
                        return Err(StatusCode::TOO_MANY_REQUESTS);
                    }
                    Ok(Json(json!({"ethereum": {
                        "usd": 3000, "last_updated_at": stortop::time::now() - 90
                    }})))
                }
            }),
        )
        .route(
            "/v1/project",
            get(move |h: HeaderMap| {
                let calls = views.clone();
                async move {
                    if !authorized(&h) {
                        return Err(StatusCode::UNAUTHORIZED);
                    }
                    calls.lock().unwrap().push("view".into());
                    Ok(Json(
                        json!({"id":"prj_shop","name":"shop","chains":[{"id":"eip155:1","name":"Ethereum",
                        "assets":[{"id":USDC,"symbol":"USDC","decimals":6},
                                  {"id":"eip155:1/slip44:60","symbol":"ETH","decimals":18}]}]}),
                    ))
                }
            }),
        )
        .route(
            "/v1/webhooks",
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
    stor_in(api, true).await
}
/// Stor in development mode (HTTP and private addresses allowed) or in production mode.
async fn stor_in(api: &str, development: bool) -> (App, Arc<Memory>) {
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
    config.rates_url = format!("{api}/rates");
    config.development = development;
    config.limits.create_per_minute = 100;
    config.limits.stores_per_day = 100;
    let memory = Arc::new(Memory::default());
    let app = StorState::new(
        config,
        stortop::db::connect("sqlite::memory:").await.unwrap(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        None,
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
            title: "Sheet1".into(),
            ..Tab::of(0, Vec::new())
        }],
    );
    let payments = json!({"url": api, "key": "prf_key"});
    let (status, body) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:fresh","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["url"], "http://shop.stor.localhost:8081");
    assert_eq!(body["aliases"], json!([]));
    // The empty tab became the Store page. The others were added, front to back.
    assert_eq!(
        memory.titles("fresh"),
        [
            "Store",
            "Sections",
            "Products",
            "Hall",
            "Stadium",
            "Arena",
            "Plane",
            "Train",
            "Bus",
            "Website",
            "Workspace",
            "Posts",
            "Orders",
            "Access",
            "Stats",
            "Payments",
            "Tokens"
        ]
    );
    assert_eq!(*memory.marks.lock().unwrap(), ["shop"]);
    let products = memory.tab("fresh", "Products");
    assert!(products.rows.len() > 30);
    assert_eq!(memory.tab("fresh", "Access").rows, [ACCESS_HEADER]);
    assert_eq!(memory.tab("fresh", "Store").rows[2][..2], ["Title", "shop"]);
    // A free post, a gallery, one for members and one sold by itself, and a draft.
    let posts = memory.tab("fresh", "Posts").rows;
    let access: Vec<(&str, &str)> = posts[1..]
        .iter()
        .filter(|r| matches!(r[2].as_str(), "blog" | ""))
        .map(|r| (r[6].as_str(), r[7].as_str()))
        .collect();
    assert_eq!(
        access,
        [
            ("free", ""),
            ("free", ""),
            ("members", ""),
            ("members", "3 USD"),
            ("", "")
        ]
    );
    let tokens = memory.tab("fresh", "Tokens");
    assert_eq!(tokens.rows[1][..3], ["USDC", "Ethereum", USDC]);
    assert_eq!(tokens.rows[1][4], "1");
    let payments_tab = memory.tab("fresh", "Payments");
    assert_eq!(payments_tab.rows[1][1], api);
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
               "payments":{"url":"https://evil.example","key":"prf_key"}}),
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
        None,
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
    let payments = json!({"url": api, "key": "prf_key"});
    let (status, _) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let shop = store(&app, "shop").await;
    calls.lock().unwrap().push("no rates".into());
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Live · 45 products · 18 posts · no USD rate for ETH at the moment: Stor keeps trying"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        ["view", "no rates", "view", "webhook"]
    );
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
    assert_eq!(catalog["products"].as_array().unwrap().len(), 45);
    // The samples fill a page of every view, the shop in front.
    let sections = catalog["store"]["sections"].as_array().unwrap();
    assert_eq!((sections.len(), &sections[0]["slug"]), (17, &json!("shop")));
    assert_eq!(catalog["store"]["home"], "shop");
    assert_eq!(catalog["products"][0]["sku"], "mug");
    let member = catalog["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["sku"] == "membership")
        .unwrap();
    // $10, in USDC only while ETH has no rate. It opens the posts for
    // members, and anyone may hold it.
    assert_eq!(member["kind"], "subscription");
    assert_eq!(member["opens"], 4);
    assert_eq!(member["available"], Value::Null);
    assert_eq!(member["price"], "$10");
    assert_eq!(
        member["payment_options"],
        json!([{"asset": USDC, "amount": "10000000"}])
    );
    // The lower of its two prices stands for it, and each is an option to buy.
    assert_eq!(member["price_from"], true);
    assert_eq!(member["options"][1]["sku"], "membership~Yearly");
    assert_eq!(member["options"][1]["access"], "1 year");
    // With no CoinGecko ID the rate is the merchant's, and makes ETH pay dollar prices.
    memory.set("sheet", "Tokens", 2, 3, "");
    memory.set("sheet", "Tokens", 2, 4, "3000");
    stortop::source::sync(&app, &shop).await.unwrap();
    let options: String = sqlx::query_scalar(
        "SELECT payments_json FROM prices WHERE store_id=? AND sku='notes-app' AND tier='Personal'",
    )
    .bind(&shop.0)
    .fetch_one(&app.db)
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&options).unwrap(),
        json!([{"asset":USDC,"amount":"45"},{"asset":"eip155:1/slip44:60","amount":"0.015"}])
    );

    // A mistake is reported in the sheet. The last good catalog stays live.
    memory.set("sheet", "Products", 1, 6, "25 DAI");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 2: DAI is not in the Tokens tab"
    );
    // On its row too, and the rows beside it say how they stand.
    let rows = memory.tab("sheet", "Products").rows;
    let written = |row: usize| rows[row][14..17].to_vec();
    assert_eq!(written(1), ["0", "40", "Fix: DAI is not in the Tokens tab"]);
    assert_eq!(written(4), ["0", "200", "On sale"]);
    // What is left of options and places is told together: 50 shirts, 84 seats.
    assert_eq!(written(2), ["0", "50", "On sale"]);
    let show = rows.iter().position(|r| r[0] == "evening-show").unwrap();
    assert_eq!(written(show), ["0", "84", "On sale"]);
    let live: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM products WHERE store_id=? AND active=1 AND kind<>'post' AND parent IS NULL",
    )
    .bind(&shop.0)
    .fetch_one(&app.db)
    .await
    .unwrap();
    assert_eq!(live, 45);
    // An unchanged key is not connected again.
    memory.set("sheet", "Products", 1, 6, "25 usdc\n0.01 ETH");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 45 products · 18 posts");
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| *c == "webhook")
            .count(),
        1
    );
    // While CoinGecko doesn't answer, the rate Stor wrote last is used for two hours.
    let day = |ago: i64| ((stortop::time::now() - ago) as f64 / 86400.0 + 25569.0).to_string();
    memory.set("sheet", "Tokens", 2, 3, "ethereum");
    memory.set("sheet", "Tokens", 2, 5, &day(3 * 3600));
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Live · 45 products · 18 posts · no USD rate for ETH at the moment: Stor keeps trying"
    );
    let options: String = sqlx::query_scalar(
        "SELECT payments_json FROM prices WHERE store_id=? AND sku='starter-guide' AND tier=''",
    )
    .bind(&shop.0)
    .fetch_one(&app.db)
    .await
    .unwrap();
    assert_eq!(options, format!(r#"[{{"asset":"{USDC}","amount":"12"}}]"#));
    memory.set("sheet", "Tokens", 2, 5, &day(3600));
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 45 products · 18 posts");
    // A deleted Orders tab comes back, and so does the Store page, as it was.
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .retain(|t| t.title != "Orders" && t.title != "Store");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(memory.titles("sheet").contains(&"Orders".to_string()));
    assert_eq!(status_line(&memory), "Live · 45 products · 18 posts");
    assert_eq!(memory.tab("sheet", "Store").rows[2][1], "shop");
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
    let payments = json!({"url": api, "key": "prf_key"});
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
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at) VALUES(?,'ord_1',?,?,'ord_1','awaiting_payment','eip155:1',?,'50000000',?,'unused',86400,?)")
        .bind(&shop.0)
        .bind(&customer)
        .bind(&connection)
        .bind(USDC)
        .bind(r#"[{"sku":"license","title":"Pro license","quantity":2,"amounts":{"eip155:1/erc20:0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48":"25000000"}}]"#)
        .bind(stortop::time::now() + 600)
        .execute(&app.db)
        .await
        .unwrap();
    // Left for review first, then paid: a row for each, once however often it is set.
    for status in ["manual_review", "delivered", "delivered"] {
        sqlx::query("UPDATE orders SET status=?,transaction_id='0xtx' WHERE id='ord_1'")
            .bind(status)
            .execute(&app.db)
            .await
            .unwrap();
    }
    stortop::source::orders::tick(&app).await.unwrap();
    stortop::source::orders::tick(&app).await.unwrap();
    let history = memory.tab("sheet", "Orders");
    assert_eq!(history.rows.len(), 3);
    for (row, status) in [(1, "manual review"), (2, "delivered")] {
        assert_eq!(
            history.rows[row],
            [
                "25570",
                "ord_1",
                "license",
                "Pro license",
                "2",
                "50",
                "USDC",
                "Ethereum",
                status,
                "0xtx",
                ""
            ]
        );
    }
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
        None,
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
    report(
        app,
        store,
        order,
        ("confirmed", USDC, &order["amount"]),
        "0",
    )
    .await;
}
/// The payment server reports a transfer of `order`'s address by webhook: the event
/// (`seen`, `confirmed`, `orphaned`), the asset and the amount. `name` tells it from others.
async fn report(
    app: &App,
    store: &StoreId,
    order: &Value,
    (event, asset, amount): (&str, &str, &Value),
    name: &str,
) {
    let hook: String =
        sqlx::query_scalar("SELECT hook_id FROM connections WHERE store_id=? AND status='active'")
            .bind(&store.0)
            .fetch_one(&app.db)
            .await
            .unwrap();
    let id = format!("evt_{}_{name}", order["id"].as_str().unwrap());
    // In a block of the second the order was made in, so an event sent again is the same.
    let mined = unix(&order["expires_at"]) - stortop::commerce::order::WINDOW_SECONDS;
    let reference: String = sqlx::query_scalar("SELECT reference FROM orders WHERE id=?")
        .bind(order["id"].as_str().unwrap())
        .fetch_one(&app.db)
        .await
        .unwrap();
    let body = json!({"id": id, "event": event, "project_id": "prj_shop",
        "reference": reference, "chain": asset.split('/').next().unwrap(), "asset": asset,
        "address": order["address"], "transfer": format!("{id}:0"), "transaction": "0xtx",
        "amount": amount, "index": 0, "block": {"height": 1, "hash": "0xblock",
            "time": stortop::time::rfc(mined)}})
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
    let payments = json!({"url": api, "key": "prf_key"});
    create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    let shop = store(&app, "shop").await;
    // One sponsor slot sold by the month, and an app sold for good.
    memory.products(&[
        &[
            "slot",
            "Top slot",
            "",
            "10 USDC",
            "1",
            "1 month",
            "",
            "",
            "",
            "",
            "Send your logo",
        ],
        &[
            "app",
            "The app",
            "",
            "5 USDC",
            "100",
            "lifetime",
            "",
            "",
            "",
            "",
            "Download link",
        ],
    ]);
    // The sample posts name sample products, which this store doesn't have.
    memory.posts(&[]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(status_line(&memory).starts_with("Live · 2 products"));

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

const CODES_HEADER: [&str; 3] = ["Code", "SKU", "Order"];
impl Memory {
    /// Everything below the header of a tab, replaced.
    fn fill(&self, id: &str, title: &str, header: &[&str], rows: &[&[&str]]) {
        let mut sheets = self.sheets.lock().unwrap();
        let tab = sheets
            .get_mut(id)
            .unwrap()
            .iter_mut()
            .find(|t| t.title == title)
            .unwrap();
        tab.rows = std::iter::once(header)
            .chain(rows.iter().copied())
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect();
    }
    /// Products, shown: SKU, title, description, price, stock, duration, from, until, ask,
    /// images, delivery. The stock of one with a Duration that ends is its Seats.
    fn products(&self, rows: &[&[&str]]) {
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| {
                let mut row = r.to_vec();
                row.extend(["mine", "true"]);
                row.resize(PRODUCT_HEADER.len(), "");
                if !matches!(r[5], "" | "lifetime") {
                    row.swap(4, 14);
                }
                row
            })
            .collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        self.fill("sheet", "Products", &PRODUCT_HEADER, &rows);
    }
    /// Posts: publish date, access, title, body and media, then what the header goes on with.
    fn posts(&self, rows: &[&[&str]]) {
        self.fill("sheet", "Posts", &POST_HEADER, rows);
    }
    fn delete(&self, title: &str) {
        self.sheets
            .lock()
            .unwrap()
            .get_mut("sheet")
            .unwrap()
            .retain(|t| t.title != title);
    }
}

/// A live store `shop` on `mem:sheet` with these products and posts, read once.
async fn live(products: &[&[&str]], posts: &[&[&str]]) -> (App, Arc<Memory>, StoreId) {
    let (api, _) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("sheet", vec![]);
    let payments = json!({"url": api, "key": "prf_key"});
    let (status, body) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let shop = store(&app, "shop").await;
    memory.products(products);
    memory.posts(posts);
    stortop::source::sync(&app, &shop).await.unwrap();
    (app, memory, shop)
}

const SHOP: &str = "shop.stor.localhost:8081";
fn status_line(memory: &Memory) -> String {
    memory.tab("sheet", "Store").rows[1][1].clone()
}

/// `GET /v1/posts` as the holder of `key` (a bearer, no cookie) or with `cookie`.
async fn feed(
    app: &App,
    who: (Option<&str>, Option<&str>),
    query: &str,
) -> (StatusCode, Value, HeaderMap) {
    let bearer = who.0.map(|k| format!("Bearer {k}"));
    let mut headers = Vec::new();
    if let Some(bearer) = &bearer {
        headers.push(("authorization", bearer.as_str()));
    }
    if let Some(cookie) = who.1 {
        headers.push(("cookie", cookie));
    }
    call(
        app,
        "GET",
        SHOP,
        &format!("/v1/posts{query}"),
        None,
        &headers,
    )
    .await
}
/// The titles of a feed's posts that are open (or locked), sorted.
fn titles_of(answer: &Value, locked: bool) -> Vec<String> {
    let mut titles: Vec<String> = answer["posts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["locked"] == locked)
        .map(|p| p["title"].as_str().unwrap().to_string())
        .collect();
    titles.sort();
    titles
}
fn titles(answer: &Value) -> Vec<String> {
    titles_of(answer, false)
}
async fn open_posts(app: &App, key: &str) -> Vec<String> {
    let (status, answer, _) = feed(app, (Some(key), None), "").await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    titles(&answer)
}
async fn buy(app: &App, shop: &StoreId, buyer: &Buyer, sku: &str) -> Value {
    let (status, _) = buyer
        .send(
            app,
            "PUT",
            &format!("/v1/cart/{sku}"),
            Some(json!({"quantity": 1})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, order) = buyer.checkout(app, shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    order
}

const ANYONE: &str = "anyone-0123456789abcdef";

#[tokio::test]
async fn a_wrong_post_names_its_row_and_the_last_good_reading_stays() {
    let products: &[&[&str]] = &[
        &[
            "slot", "Top slot", "", "10 USDC", "1", "1 month", "", "", "", "", "Send",
        ],
        &[
            "book", "Book", "", "3 USDC", "9", "", "", "", "", "", "Link",
        ],
    ];
    let welcome: &[&str] = &["2020-01-01", "free", "Welcome", "Hello", ""];
    let (app, memory, shop) = live(products, &[welcome]).await;
    assert_eq!(status_line(&memory), "Live · 2 products · 1 post");
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    let sections: Vec<(&str, i64)> = catalog["store"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["slug"].as_str().unwrap(), s["posts"].as_i64().unwrap()))
        .collect();
    assert_eq!(sections, [("shop", 0), ("blog", 1), ("membership", 0)]);
    assert_eq!(catalog["store"]["home"], "shop");
    assert_eq!(open_posts(&app, ANYONE).await, ["Welcome"]);
    // The post had no ID: Stor made one of its title and wrote it into the sheet.
    assert_eq!(memory.tab("sheet", "Posts").rows[1][5], "welcome");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(memory.tab("sheet", "Posts").rows[1][9], "Live");
    // The body is kept sealed, bound to its post: it can't be swapped between posts.
    sqlx::query("INSERT INTO posts(store_id,id,section,slug,position,published_at,updated_at,summary_json,sealed,digest) SELECT store_id,'copy',section,'copy',9,0,0,summary_json,sealed,digest FROM posts")
        .execute(&app.db)
        .await
        .unwrap();
    let kept: Vec<(String,)> = sqlx::query_as("SELECT sealed FROM posts WHERE store_id=?")
        .bind(&shop.0)
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert!(kept.iter().all(|(sealed,)| !sealed.contains("Hello")));
    let (status, _, _) = feed(&app, (Some(ANYONE), None), "").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    sqlx::query("DELETE FROM posts WHERE id='copy'")
        .execute(&app.db)
        .await
        .unwrap();
    let twenty_one = (1..=21)
        .map(|n| format!("s{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let long_body = "x".repeat(45_001);
    let long_title = "t".repeat(201);
    let media = (1..=31)
        .map(|n| format!("https://a.example/{n}.png"))
        .collect::<Vec<_>>()
        .join(" ");
    let day = "2020-01-02";
    // Told apart from a subscription, the slot makes nobody a member.
    memory.set("sheet", "Products", 1, 13, "slot");
    for (row, error) in [
        (
            vec!["soon", "", "T", "", ""],
            "Publish must be a date, like 2026-12-31",
        ),
        (
            vec![day, "nope", "T", "", ""],
            "Access: nope is not a SKU in Products",
        ),
        (
            vec![day, "members", "T", "", ""],
            "Access is members, but no product is a subscription",
        ),
        (
            vec![day, "bad sku!", "T", "", ""],
            "Access takes free, members, or SKUs",
        ),
        (
            vec![day, twenty_one.as_str(), "T", "", ""],
            "Access lists more than 20 SKUs and orders",
        ),
        (
            vec![day, "", "T", long_body.as_str(), ""],
            "Body is longer than 45000 characters",
        ),
        (
            vec![day, "", long_title.as_str(), "", ""],
            "Title is longer than 200 characters",
        ),
        (
            vec!["2030-01-01", "slot", "", "", ""],
            "add a Title, Body or Media",
        ),
        (vec![day, "", "T", "", media.as_str()], "Media: at most 30"),
        (
            vec![day, "", "T", "", "http://a.example/x.png"],
            "Media: http://a.example/x.png is not a Drive file or an HTTPS link",
        ),
        (
            vec![day, "", "T", "", "drive:1AbCdEfGhIjKlMnOpQrSt001"],
            "Drive file 1AbCdEfGhIjKlMnOpQrSt001 is not shared with Stor",
        ),
        (
            vec![day, "", "T", "", "", "book"],
            "ID book is the SKU of a product",
        ),
        (
            vec![day, "", "T", "", "", "t", "3 DAI"],
            "DAI is not in the Tokens tab",
        ),
    ] {
        memory.posts(&[welcome, &row]);
        stortop::source::sync(&app, &shop).await.unwrap();
        let line = status_line(&memory);
        // An ID that is a SKU is wrong on both sides, and the product's comes first.
        let named = if error.starts_with("ID book") {
            "Error: Products row 3: SKU book is the ID of a post".to_string()
        } else {
            format!("Error: Posts row 3: {error}")
        };
        assert!(line.starts_with(&named), "{line}");
        // The row says it too, and the others that they are live as they were.
        let mark = memory.tab("sheet", "Posts").rows[2][9].clone();
        assert!(mark.starts_with(&format!("Fix: {error}")), "{mark}");
        // The last good reading stays, and so do the live products.
        assert_eq!(open_posts(&app, ANYONE).await, ["Welcome"]);
        let live: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM products WHERE store_id=? AND active=1")
                .bind(&shop.0)
                .fetch_one(&app.db)
                .await
                .unwrap();
        assert_eq!(live, 2);
    }
    // Products that are wrong are reported first, and each tab goes live on its own.
    memory.set("sheet", "Products", 2, 3, "3 DAI");
    memory.posts(&[&[day, "", "News", "", ""]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 3: DAI is not in the Tokens tab"
    );
    assert_eq!(open_posts(&app, ANYONE).await, ["News"]);
    memory.posts(&[&["soon", "", "T", "", ""]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 3: DAI is not in the Tokens tab (and 1 more)"
    );
    // A Posts tab without its Access column stops being read: no locked post opens.
    memory.set("sheet", "Products", 2, 3, "3 USDC");
    memory.posts(&[&[day, "", "Fixed", "", ""]]);
    memory.set("sheet", "Posts", 0, 1, "Acess");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Posts: no Access column. Put its name back in row 1"
    );
    // Right again, and the tab can be deleted: no posts, and it isn't made again.
    memory.set("sheet", "Posts", 0, 1, "Access");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 2 products · 1 post");
    assert_eq!(open_posts(&app, ANYONE).await, ["Fixed"]);
    memory.delete("Posts");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(!memory.titles("sheet").contains(&"Posts".to_string()));
    assert_eq!(status_line(&memory), "Live · 2 products");
    assert!(open_posts(&app, ANYONE).await.is_empty());
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    let sections = catalog["store"]["sections"].as_array().unwrap();
    assert!(sections.iter().all(|s| s["posts"] == 0));
}

/// One feed: a locked post shows what it is and what opens it, never what is inside, and a
/// subscription or its own price opens it.
#[tokio::test]
async fn a_locked_post_says_what_opens_it_and_a_subscription_or_its_price_does() {
    let products: &[&[&str]] = &[
        &[
            "club", "The club", "", "10 USDC", "", "1 month", "", "", "", "", "Hi",
        ],
        &[
            "book", "Book", "", "3 USDC", "9", "", "", "", "", "", "Link",
        ],
    ];
    let media = "https://a.example/1.png https://a.example/2.png https://a.example/3.mp4";
    let posts: &[&[&str]] = &[
        &["2020-01-04", "free", "News", "For all", ""],
        &[
            "2020-01-03",
            "members",
            "Inside",
            "secret words here",
            media,
            "inside",
            "2 USDC",
            "What it is about",
            "slider",
        ],
        &["2020-01-02", "members", "Club only", "club words", ""],
        &[
            "2020-01-01",
            "",
            "Single",
            "single words",
            "",
            "single",
            "1 USDC",
        ],
        &["", "", "Draft", "not yet", ""],
    ];
    let (app, memory, shop) = live(products, posts).await;
    assert_eq!(status_line(&memory), "Live · 2 products · 4 posts");
    let visitor = Buyer::visit(&app, "shop").await;
    let (_, answer) = visitor.send(&app, "GET", "/v1/posts", None).await;
    assert_eq!(titles(&answer), ["News"]);
    assert_eq!(titles_of(&answer, true), ["Club only", "Inside", "Single"]);
    let inside = &answer["posts"][1];
    assert_eq!(
        (&inside["id"], &inside["teaser"], &inside["layout"]),
        (
            &json!("inside"),
            &json!("What it is about"),
            &json!("slider")
        )
    );
    assert_eq!(inside["contains"], json!({"image": 2, "video": 1}));
    assert_eq!(inside["words"], 3);
    assert_eq!(
        inside["unlock"],
        json!([
            {"sku": "inside", "kind": "post", "title": "Inside", "price": "2 USDC", "access": "lifetime", "path": "/blog/inside"},
            {"sku": "club", "kind": "subscription", "title": "The club", "price": "10 USDC", "access": "1 month", "path": "/membership/club"}
        ])
    );
    // Nothing of what is inside, in the feed or on the post's own page.
    let (status, alone) = visitor.send(&app, "GET", "/v1/posts/inside", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(alone, *inside);
    for text in [answer.to_string(), alone.to_string()] {
        assert!(!text.contains("words here") && !text.contains("a.example"));
    }
    let (status, _) = visitor.send(&app, "GET", "/v1/posts/draft", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A post isn't listed as a product. What a product opens is.
    let (_, catalog) = visitor.send(&app, "GET", "/v1/catalog", None).await;
    let listed: Vec<(&str, i64)> = catalog["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["sku"].as_str().unwrap(), p["opens"].as_i64().unwrap()))
        .collect();
    assert_eq!(listed, [("club", 2), ("book", 0)]);

    // Bought by itself, once: it opens that post for good, and nothing else.
    let (status, refused) = visitor
        .send(&app, "PUT", "/v1/cart/inside", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_quantity"))
    );
    let order = buy(&app, &shop, &visitor, "inside").await;
    assert_eq!(order["items"][0]["kind"], "post");
    confirm(&app, &shop, &order).await;
    let (_, answer) = visitor
        .send(&app, "GET", "/v1/posts?unlocked=true", None)
        .await;
    assert_eq!(titles(&answer), ["Inside", "News"]);
    assert_eq!(answer["posts"].as_array().unwrap().len(), 2);
    let inside = &answer["posts"][1];
    assert_eq!(inside["body"], "secret words here");
    assert_eq!(inside["media"].as_array().unwrap().len(), 3);
    assert_eq!(inside["unlock"], Value::Null);

    // A subscriber opens every post for members, for as long as it lasts, and carries it to
    // another device with the key.
    let member = Buyer::visit(&app, "shop").await;
    let order = buy(&app, &shop, &member, "club").await;
    confirm(&app, &shop, &order).await;
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let (_, paid) = member.send(&app, "GET", &path, None).await;
    let key = paid["access"].as_str().unwrap();
    let all = ["Club only", "Inside", "News"];
    assert_eq!(open_posts(&app, key).await, all);
    let phone = Buyer::visit(&app, "shop").await;
    phone
        .send(&app, "PATCH", "/v1/cart", Some(json!({"access": key})))
        .await;
    let (_, answer) = phone.send(&app, "GET", "/v1/posts", None).await;
    assert_eq!(titles(&answer), all);

    // With the price and the subscription off sale, a locked post has nothing to offer and
    // is shown to nobody who can't open it.
    memory.posts(&[
        posts[0],
        &["2020-01-02", "members", "Club only", "club words", ""],
    ]);
    memory.set("sheet", "Products", 1, 12, "false");
    stortop::source::sync(&app, &shop).await.unwrap();
    let stranger = Buyer::visit(&app, "shop").await;
    let (_, answer) = stranger.send(&app, "GET", "/v1/posts", None).await;
    assert_eq!(answer["posts"].as_array().unwrap().len(), 1);
    assert_eq!(open_posts(&app, key).await, ["Club only", "News"]);
}

/// A key opens a store in a few browsers at a time: the newest ones.
#[tokio::test]
async fn a_key_passed_around_opens_in_the_last_browsers_only_and_its_buyer_keeps_it() {
    let products: &[&[&str]] = &[&[
        "club", "The club", "", "10 USDC", "", "1 month", "", "", "", "", "Hi",
    ]];
    let posts: &[&[&str]] = &[&["2020-01-02", "members", "Club only", "words", ""]];
    let (app, _, shop) = live(products, posts).await;
    let owner = Buyer::visit(&app, "shop").await;
    let order = buy(&app, &shop, &owner, "club").await;
    confirm(&app, &shop, &order).await;
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let (_, paid) = owner.send(&app, "GET", &path, None).await;
    let key = json!({"access": paid["access"]});
    let mut browsers = Vec::new();
    for _ in 0..app.config.devices_per_key + 1 {
        let browser = Buyer::visit(&app, "shop").await;
        let (status, _) = browser
            .send(&app, "PATCH", "/v1/cart", Some(key.clone()))
            .await;
        assert_eq!(status, StatusCode::OK);
        browsers.push(browser);
    }
    let mut open = Vec::new();
    for browser in &browsers {
        let (_, answer) = browser.send(&app, "GET", "/v1/posts", None).await;
        open.push(titles(&answer).len());
    }
    assert_eq!(open, [0, 1, 1, 1, 1, 1]);
    // Entered again, it is in again, and the oldest of the others is out.
    browsers[0].send(&app, "PATCH", "/v1/cart", Some(key)).await;
    let (_, answer) = browsers[0].send(&app, "GET", "/v1/posts", None).await;
    assert_eq!(titles(&answer), ["Club only"]);
    // Who paid reads on: their own order is what opens it, not the key they typed.
    let (_, answer) = owner.send(&app, "GET", "/v1/posts", None).await;
    assert_eq!(titles(&answer), ["Club only"]);
}

/// On a new device the key brings back what was bought with it: not the bag, not the
/// buyer's answers, and not what they bought without the key.
#[tokio::test]
async fn a_key_brings_its_delivered_orders_to_another_browser() {
    let products: &[&[&str]] = &[
        &[
            "app",
            "The app",
            "",
            "10 USDC",
            "",
            "lifetime",
            "",
            "",
            "Your name",
            "",
            "Link",
        ],
        &["mug", "A mug", "", "5 USDC", "3", "", "", "", "", "", "Hi"],
    ];
    let (app, _, shop) = live(products, &[]).await;
    let owner = Buyer::visit(&app, "shop").await;
    let line = json!({"quantity": 1, "answers": ["Ann"]});
    owner.send(&app, "PUT", "/v1/cart/app", Some(line)).await;
    let (status, order) = owner.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let ids = |list: Value| -> Vec<Value> {
        let orders = list["orders"].as_array().unwrap().iter();
        orders.map(|o| o["id"].clone()).collect()
    };
    // The key is the owner's as soon as it is issued, but nothing is delivered yet.
    let (_, bag) = owner.send(&app, "GET", "/v1/cart", None).await;
    let other = Buyer::visit(&app, "shop").await;
    let (_, empty) = other.send(&app, "GET", "/v1/orders", None).await;
    assert!(ids(empty).is_empty());
    let key = json!({"access": bag["access"]});
    other.send(&app, "PATCH", "/v1/cart", Some(key)).await;
    let (status, _) = other.send(&app, "GET", &path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    confirm(&app, &shop, &order).await;
    let mug = buy(&app, &shop, &owner, "mug").await;
    confirm(&app, &shop, &mug).await;
    let (_, own) = owner.send(&app, "GET", "/v1/orders", None).await;
    assert_eq!(own["orders"][0]["asset_display"]["symbol"], "USDC");
    assert_eq!(ids(own).len(), 2);
    let (_, shared) = other.send(&app, "GET", "/v1/orders", None).await;
    assert_eq!(ids(shared), [order["id"].clone()]);
    let seen = order_view(&app, &other, &order).await;
    assert_eq!(seen["delivery"], json!(["Link"]));
    assert_eq!(seen["access"], bag["access"]);
    assert!(seen["items"][0]["answers"].is_null());
    let own = order_view(&app, &owner, &order).await;
    assert_eq!(own["items"][0]["answers"][0]["answer"], "Ann");
    // The key forgotten, the order is gone from there.
    let forget = json!({"access": null});
    other.send(&app, "PATCH", "/v1/cart", Some(forget)).await;
    let (_, none) = other.send(&app, "GET", "/v1/orders", None).await;
    assert!(ids(none).is_empty());
}

/// Nothing Stor writes lands in a row the merchant has moved or changed since it was read.
#[tokio::test]
async fn marks_follow_the_row_they_were_made_for() {
    let products: &[&[&str]] = &[
        &["a", "A", "", "1 USDC", "5", "", "", "", "", "", "x"],
        &["b", "B", "", "1 USDC", "", "", "", "", "", "", "x"],
        &["c", "C", "", "1 USDC", "2", "1 month", "", "", "", "", "x"],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    let marks = || -> Vec<(String, String)> {
        memory.tab("sheet", "Products").rows[1..]
            .iter()
            .map(|r| (r[25].clone(), r[26].clone()))
            .collect()
    };
    let on = |left: &str| (left.to_string(), "On sale".to_string());
    assert_eq!(marks(), [on("5"), on(""), on("2")]);
    // Bought: what is left is counted beside the row at the next sync, and Stock stays the
    // merchant's.
    let buyer = Buyer::visit(&app, "shop").await;
    let order = buy(&app, &shop, &buyer, "a").await;
    confirm(&app, &shop, &order).await;
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(marks()[0], on("4"));
    assert_eq!(memory.tab("sheet", "Products").rows[1][4], "5");
    // Sold more than a new Stock: refused, on the row.
    memory.set("sheet", "Products", 1, 4, "0");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        marks()[0].1,
        "Fix: Stock is below the 1 already sold or in checkout"
    );
    // Rows sorted while Stor was reading: the marks wait for the next read.
    memory.set("sheet", "Products", 1, 4, "5");
    *memory.shuffle.lock().unwrap() = true;
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(!*memory.shuffle.lock().unwrap());
    let rows = memory.tab("sheet", "Products").rows;
    assert_eq!(
        (rows[1][0].as_str(), rows[1][26].as_str()),
        ("c", "On sale")
    );
    assert!(rows[3][26].starts_with("Fix: Stock"), "{:?}", rows[3]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(marks(), [on("2"), on(""), on("4")]);
}

#[tokio::test]
async fn a_viewer_opens_what_they_hold_and_what_they_paid_for_and_nothing_else() {
    let products: &[&[&str]] = &[
        &[
            "slot", "Top slot", "", "10 USDC", "1", "1 month", "", "", "", "", "Send",
        ],
        &[
            "app", "The app", "", "5 USDC", "100", "lifetime", "", "", "", "", "Download",
        ],
        &[
            "book", "Book", "", "3 USDC", "100", "", "", "", "", "", "Link",
        ],
    ];
    let posts: &[&[&str]] = &[
        &["2020-01-01", "", "Welcome", "for everyone", ""],
        &["2099-01-01", "", "Later", "not yet", ""],
        &["2020-01-01", "slot", "Slot holders", "slot only", ""],
        &["2020-01-01", "app", "App owners", "app only", ""],
        &["2020-01-01", "slot, app", "Either", "slot or app", ""],
    ];
    let (app, memory, shop) = live(products, posts).await;
    assert_eq!(status_line(&memory), "Live · 3 products · 5 posts");
    let key = "campaign-7d1f0c2e-5b8a-4e61";
    assert_eq!(open_posts(&app, key).await, ["Welcome"]);
    // Without a key or a cookie: the storefront's customer, new on this visit.
    let (status, answer, headers) = feed(&app, (None, None), "").await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(headers.get("set-cookie").is_some());
    assert!(headers.get("access-control-allow-origin").is_none());
    assert_eq!(titles(&answer), ["Welcome"]);
    // A key in the header: open CORS, no cookie.
    let (_, _, headers) = feed(&app, (Some(key), None), "").await;
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert!(headers.get("set-cookie").is_none());
    for (who, expected) in [
        ((None, Some("")), StatusCode::OK),
        ((Some("short"), None), StatusCode::BAD_REQUEST),
    ] {
        let (status, _, _) = feed(&app, who, "").await;
        assert_eq!(status, expected);
    }
    let (status, _, headers) = call(
        &app,
        "GET",
        SHOP,
        "/v1/posts",
        None,
        &[("authorization", "Basic abc")],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(headers.get("set-cookie").is_none());
    let (status, _, headers) = call(
        &app,
        "OPTIONS",
        SHOP,
        "/v1/posts",
        None,
        &[("origin", "https://example.com")],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(headers["access-control-allow-headers"], "authorization");

    // A seller's site names the key for the slot. Unpaid, it opens nothing more.
    let advertiser = Buyer::visit(&app, "shop").await;
    advertiser
        .send(&app, "PATCH", "/v1/cart", Some(json!({"access": key})))
        .await;
    let order = buy(&app, &shop, &advertiser, "slot").await;
    assert_eq!(open_posts(&app, key).await, ["Welcome"]);
    confirm(&app, &shop, &order).await;
    // Paid: the grant counts at once, before Stor has written it to the sheet or read it.
    let both = ["Either", "Slot holders", "Welcome"];
    assert_eq!(open_posts(&app, key).await, both);
    let (_, mine, _) = feed(&app, (None, Some(&advertiser.cookie)), "").await;
    assert_eq!(titles(&mine), both);
    // Nobody else's cookie or key opens it.
    let stranger = Buyer::visit(&app, "shop").await;
    let (_, theirs, _) = feed(&app, (None, Some(&stranger.cookie)), "").await;
    assert_eq!(titles(&theirs), ["Welcome"]);
    // An open post says nothing about who else may see it.
    assert!(!mine["posts"][1].to_string().contains("unlock"));
    let dated = mine["posts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["title"] == "Slot holders")
        .unwrap();
    assert_eq!(dated["published_at"], "2020-01-01T00:00:00Z");
    assert_eq!(
        (&dated["free"], &dated["locked"]),
        (&json!(false), &json!(false))
    );
    // The same after the sheet has taken the grant in.
    stortop::source::access::tick(&app).await.unwrap();
    sqlx::query("UPDATE access_outbox SET appended_at=appended_at-10")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(open_posts(&app, key).await, both);
    // Revoked in the sheet: gone at the next read. Unticked: back.
    memory.set("sheet", "Access", 1, 5, "true");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(open_posts(&app, key).await, ["Welcome"]);
    let (_, mine, _) = feed(&app, (None, Some(&advertiser.cookie)), "").await;
    assert_eq!(titles(&mine), ["Welcome"]);
    memory.set("sheet", "Access", 1, 5, "false");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(open_posts(&app, key).await, both);
    // Ended: the dates of the grant are in the past.
    memory.set("sheet", "Access", 1, 3, "2019-01-01");
    memory.set("sheet", "Access", 1, 4, "2020-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(open_posts(&app, key).await, ["Welcome"]);
    memory.set("sheet", "Access", 1, 3, "2019-01-01");
    memory.set("sheet", "Access", 1, 4, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(open_posts(&app, key).await, both);

    // A buyer without a key of their own gets one from Stor, with their order: the
    // customer's feed has it, though no one gave it in a header.
    let owner = Buyer::visit(&app, "shop").await;
    let app_order = buy(&app, &shop, &owner, "app").await;
    let (_, before, _) = feed(&app, (None, Some(&owner.cookie)), "").await;
    assert_eq!(titles(&before), ["Welcome"]);
    confirm(&app, &shop, &app_order).await;
    let (_, after, _) = feed(&app, (None, Some(&owner.cookie)), "").await;
    assert_eq!(titles(&after), ["App owners", "Either", "Welcome"]);

    // An order itself unlocks: its owner sees the row once it is paid, no one else.
    let reader = Buyer::visit(&app, "shop").await;
    let book = buy(&app, &shop, &reader, "book").await;
    let (slot_order, book_order) = (order["id"].as_str().unwrap(), book["id"].as_str().unwrap());
    let receipt = format!("{slot_order} {book_order}");
    memory.posts(&[
        &["2020-01-01", "", "Welcome", "for everyone", ""],
        &["2020-01-01", book_order, "Book readers", "the book", ""],
        &["2020-01-01", slot_order, "Slot receipt", "the slot", ""],
        &["2020-01-01", &receipt, "Receipts", "either order", ""],
    ]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products · 4 posts");
    let (_, unpaid, _) = feed(&app, (None, Some(&reader.cookie)), "").await;
    assert_eq!(titles(&unpaid), ["Welcome"]);
    confirm(&app, &shop, &book).await;
    let (_, paid, _) = feed(&app, (None, Some(&reader.cookie)), "").await;
    assert_eq!(titles(&paid), ["Book readers", "Receipts", "Welcome"]);
    // Another customer, or a key that isn't the order's, doesn't have it, and the
    // other orders' IDs in the rows are never shown.
    let (_, other, _) = feed(&app, (None, Some(&stranger.cookie)), "").await;
    assert_eq!(titles(&other), ["Welcome"]);
    assert!(!paid.to_string().contains(slot_order) && !paid.to_string().contains(book_order));
    // The order whose key is the viewer's: the bearer opens what that order unlocks.
    assert_eq!(
        open_posts(&app, key).await,
        ["Receipts", "Slot receipt", "Welcome"]
    );
    assert_eq!(
        open_posts(&app, "someone-else-0123456789").await,
        ["Welcome"]
    );
}

#[tokio::test]
async fn a_posts_id_stays_with_its_row_and_pages_follow_a_signed_cursor() {
    let posts: &[&[&str]] = &[
        &["2020-01-01", "", "One", "1", ""],
        &["2020-01-02", "", "Two", "2", ""],
        &["2020-01-03", "", "Three", "3", ""],
        &["2020-01-04", "", "Four", "4", ""],
        &["2020-01-05", "", "Five", "5", ""],
        &["2020-01-05", "", "Five", "5", ""],
    ];
    let (app, memory, shop) = live(&[], posts).await;
    let ids = |answer: &Value| -> Vec<(String, String)> {
        answer["posts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["title"].as_str().unwrap().to_string(),
                    i["id"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    let (status, all, _) = feed(&app, (Some(ANYONE), None), "").await;
    assert_eq!(status, StatusCode::OK);
    let first = ids(&all);
    // Newest first, and two posts of one title are told apart.
    assert_eq!(
        first.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>(),
        ["five-2", "five", "four", "three", "two", "one"]
    );
    let unique: std::collections::BTreeSet<_> = first.iter().map(|(_, id)| id).collect();
    assert_eq!(unique.len(), 6);
    assert_eq!(all["next"], Value::Null);
    // The IDs are in the sheet: rows move and change, and a post keeps its address.
    let mut rows = memory.tab("sheet", "Posts").rows;
    rows[1..].reverse();
    rows[4][3] = "3 (edited)".into();
    let rows: Vec<Vec<&str>> = rows[1..]
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    memory.posts(&rows.iter().map(Vec::as_slice).collect::<Vec<_>>());
    stortop::source::sync(&app, &shop).await.unwrap();
    let (_, moved, _) = feed(&app, (Some(ANYONE), None), "").await;
    let now = ids(&moved);
    assert_eq!(first, now);
    assert_eq!(moved["posts"][3]["body"], "3 (edited)");

    // Pages of two follow `next`, each item once.
    let mut seen = Vec::new();
    let mut query = "?limit=2".to_string();
    for page in 0..3 {
        let (status, answer, _) = feed(&app, (Some(ANYONE), None), &query).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["posts"].as_array().unwrap().len(), 2, "page {page}");
        seen.extend(ids(&answer));
        match answer["next"].as_str() {
            Some(next) => query = format!("?limit=2&cursor={next}"),
            None => assert_eq!(page, 2),
        }
    }
    assert_eq!(seen, now);
    // The cursor can't be edited, made up, or used with other options than it came with.
    let (_, page, _) = feed(&app, (Some(ANYONE), None), "?limit=2").await;
    let cursor = page["next"].as_str().unwrap();
    let (data, tag) = cursor.split_once('.').unwrap();
    let mut forged = tag.to_string();
    forged.replace_range(..1, if tag.starts_with('A') { "B" } else { "A" });
    for bad in [
        format!("{data}.{forged}"),
        format!("{tag}.{data}"),
        data.to_string(),
        "x".to_string(),
        String::new(),
    ] {
        let (status, body, _) = feed(
            &app,
            (Some(ANYONE), None),
            &format!("?limit=2&cursor={bad}"),
        )
        .await;
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_cursor")),
            "{bad}"
        );
    }
    for query in ["?limit=0", "?limit=101", "?limit=x", "?page=2"] {
        let (status, _, _) = feed(&app, (Some(ANYONE), None), query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    let (status, _, _) = feed(&app, (Some(ANYONE), None), "?limit=100").await;
    assert_eq!(status, StatusCode::OK);
}

const PNG: &str = "1AbCdEfGhIjKlMnOpQrSt001";
const CLIP: &str = "1AbCdEfGhIjKlMnOpQrSt002";
const PDF: &str = "1AbCdEfGhIjKlMnOpQrSt003";

/// A GET to a store's host with raw bytes back: status, headers and body.
async fn fetch(
    app: &App,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = axum::http::Request::builder()
        .uri(path)
        .header("host", host);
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
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, headers, body.to_vec())
}
/// The path of a media link an API gave.
fn media_path(media: &Value) -> String {
    media["url"]
        .as_str()
        .unwrap()
        .strip_prefix("http://shop.stor.localhost:8081")
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn drive_files_are_streamed_through_capability_links_and_nothing_else_is() {
    let (api, _) = payment_server().await;
    let (app, memory) = stor(&api).await;
    let pixels: Vec<u8> = (0..=255).collect();
    memory.share(PNG, "image/png", "photo.png", &pixels);
    memory.share(CLIP, "video/mp4", "clip.mp4", &[7; 1000]);
    memory.share(PDF, "application/pdf", "guide.pdf", b"%PDF-1.7");
    memory.add("sheet", vec![]);
    let payments = json!({"url": api, "key": "prf_key"});
    create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    let shop = store(&app, "shop").await;
    memory.set("sheet", "Tokens", 2, 4, "3000");
    let images = format!("https://drive.google.com/file/d/{PNG}/view https://a.example/clip.WEBM");
    memory.products(&[&[
        "pic",
        "Picture",
        "",
        "1 USDC",
        "10",
        "",
        "",
        "",
        "",
        images.as_str(),
        "Thanks",
    ]]);
    let media = format!("drive:{CLIP} drive:{PDF}\nhttps://a.example/page");
    memory.posts(&[&["2020-01-01", "", "Clip", "watch it", media.as_str()]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 1 product · 1 post");

    // Catalog images: each as url and type, a Drive file by its type and name.
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    let pictures = catalog["products"][0]["images"].as_array().unwrap().clone();
    assert_eq!(pictures.len(), 2);
    assert_eq!(
        (pictures[0]["type"].as_str(), pictures[0]["name"].as_str()),
        (Some("image"), Some("photo.png"))
    );
    assert_eq!(
        pictures[1],
        json!({"type": "video", "url": "https://a.example/clip.WEBM"})
    );
    let path = media_path(&pictures[0]);
    assert!(path.starts_with("/media/"));
    // The same link all day, so a browser keeps the file.
    let (_, again, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    assert_eq!(again["products"][0]["images"][0], pictures[0]);
    let token = path.strip_prefix("/media/").unwrap();
    let (store_id, file, expires) =
        stortop::media::open_link(&app, token, stortop::time::now()).unwrap();
    assert_eq!((store_id.as_str(), file.as_str()), (shop.0.as_str(), PNG));
    assert_eq!(expires % 86400, 0);
    assert!((86400..=2 * 86400).contains(&(expires - stortop::time::now())));

    // Media has a bucket of its own: running out of it leaves the rest of the store alone.
    // (First, while the client has asked for nothing: every request counts.)
    let mut strict = app.config.clone();
    strict.limits.media_per_minute = 2;
    let limited = StorState::new(
        strict,
        app.db.clone(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        None,
        app.sources.clone(),
    );
    let statuses = [
        fetch(&limited, SHOP, &path, &[]).await.0,
        fetch(&limited, SHOP, &path, &[]).await.0,
        fetch(&limited, SHOP, &path, &[]).await.0,
        call(&limited, "GET", SHOP, "/v1/catalog", None, &[])
            .await
            .0,
    ];
    assert_eq!(
        statuses,
        [
            StatusCode::OK,
            StatusCode::OK,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::OK
        ]
    );

    // The file, whole, under the headers that keep it harmless wherever it is embedded.
    let (status, headers, body) = fetch(&app, SHOP, &path, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, pixels);
    for (name, value) in [
        ("content-type", "image/png"),
        ("content-length", "256"),
        ("accept-ranges", "bytes"),
        ("x-content-type-options", "nosniff"),
        ("content-security-policy", "default-src 'none'; sandbox"),
        ("content-disposition", "inline"),
        ("cross-origin-resource-policy", "cross-origin"),
    ] {
        assert_eq!(headers[name], value, "{name}");
    }
    let cache = headers["cache-control"].to_str().unwrap();
    let seconds: i64 = cache
        .strip_prefix("private, max-age=")
        .unwrap()
        .parse()
        .unwrap();
    assert!((86390..=2 * 86400).contains(&seconds), "{cache}");
    assert!(headers.get("set-cookie").is_none());
    // A range: the part asked for, as Drive gives it.
    let (status, headers, body) = fetch(&app, SHOP, &path, &[("range", "bytes=2-5")]).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, [2, 3, 4, 5]);
    assert_eq!(headers["content-range"], "bytes 2-5/256");
    assert_eq!(headers["content-length"], "4");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    let (status, _, body) = fetch(&app, SHOP, &path, &[("range", "bytes=250-")]).await;
    assert_eq!((status, body.len()), (StatusCode::PARTIAL_CONTENT, 6));
    // Only one stretch of bytes is passed on: anything else is the whole file.
    let (status, _, body) = fetch(&app, SHOP, &path, &[("range", "bytes=1-2,4-5")]).await;
    assert_eq!((status, body.len()), (StatusCode::OK, 256));
    let (status, _, body) = fetch(&app, SHOP, &path, &[("range", "items=1-2")]).await;
    assert_eq!((status, body.len()), (StatusCode::OK, 256));
    let (status, _, _) = fetch(&app, SHOP, &path, &[("range", "bytes=900-")]).await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        *memory.downloads.lock().unwrap(),
        [
            // The two the rate limit let through, then the whole file.
            None,
            None,
            None,
            Some("bytes=2-5".into()),
            Some("bytes=250-".into()),
            None,
            None,
            Some("bytes=900-".into())
        ]
    );

    // Gated media: links as long as the config says, only in the feed.
    let (_, answer, _) = feed(&app, (Some(ANYONE), None), "").await;
    let shown = answer["posts"][0]["media"].as_array().unwrap().clone();
    assert_eq!(
        shown
            .iter()
            .map(|m| m["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["video", "file", "link"]
    );
    assert_eq!(shown[0]["name"], "clip.mp4");
    assert_eq!(
        shown[2],
        json!({"type": "link", "url": "https://a.example/page"})
    );
    let clip = media_path(&shown[0]);
    let (_, file, expires) = stortop::media::open_link(
        &app,
        clip.strip_prefix("/media/").unwrap(),
        stortop::time::now(),
    )
    .unwrap();
    assert_eq!(file, CLIP);
    assert!((3590..=3600).contains(&(expires - stortop::time::now())));
    let (status, headers, body) = fetch(&app, SHOP, &clip, &[]).await;
    assert_eq!((status, body.len()), (StatusCode::OK, 1000));
    assert_eq!(headers["content-type"], "video/mp4");
    // Opened by its link, a video is a page with a player that loads the same address.
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'"
    );
    let seconds: i64 = headers["cache-control"]
        .to_str()
        .unwrap()
        .rsplit('=')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((3590..=3600).contains(&seconds));
    let (status, headers, body) = fetch(&app, SHOP, &media_path(&shown[1]), &[]).await;
    assert_eq!(
        (status, body.as_slice()),
        (StatusCode::OK, b"%PDF-1.7".as_slice())
    );
    assert_eq!(headers["content-type"], "application/pdf");

    // Every other link is a plain 404: tampered, expired, for another store, for a file no
    // tab names, for a Google Doc (it has no file), or on a host that isn't a store's.
    let now = stortop::time::now();
    let (head, tag) = token.split_once('.').unwrap();
    let mut flipped = tag.to_string();
    flipped.replace_range(..1, if tag.starts_with('A') { "B" } else { "A" });
    let elsewhere = StoreId("sto_other".into());
    let unnamed = "1AbCdEfGhIjKlMnOpQrSt999";
    memory.share(unnamed, "image/png", "stray.png", b"x");
    sqlx::query("INSERT INTO media(store_id,file_id,tab,mime_type,name) VALUES(?,?,'products','text/html','Стр 1.html')")
        .bind(&shop.0)
        .bind(unnamed.replace("999", "888"))
        .execute(&app.db)
        .await
        .unwrap();
    memory.share(
        &unnamed.replace("999", "888"),
        "text/html",
        "page.html",
        b"<script>alert(1)</script>",
    );
    let bad_links = [
        format!("{head}.{flipped}"),
        format!("{tag}.{head}"),
        head.to_string(),
        "garbage".to_string(),
        stortop::media::link_token(&app, &shop, PNG, now - 1),
        stortop::media::link_token(&app, &shop, PNG, now),
        stortop::media::link_token(&app, &elsewhere, PNG, now + 600),
        stortop::media::link_token(&app, &shop, unnamed, now + 600),
        stortop::media::link_token(&app, &shop, "1AbCdEfGhIjKlMnOpQrSt777", now + 600),
    ];
    for bad in &bad_links {
        let (status, headers, body) = fetch(&app, SHOP, &format!("/media/{bad}"), &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"], "not_found");
        assert_eq!(headers["cache-control"], "no-store");
    }
    let valid = stortop::media::link_token(&app, &shop, PNG, now + 600);
    for host in ["stor:8081", "other.stor.localhost:8081"] {
        let (status, _, _) = fetch(&app, host, &format!("/media/{valid}"), &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{host}");
    }
    assert_eq!(
        fetch(&app, SHOP, &format!("/media/{valid}"), &[]).await.0,
        StatusCode::OK
    );
    // What a browser could run is only ever saved, as bytes: a page, and a picture Drive now
    // says is one.
    memory.share(PNG, "text/html", "photo.png", b"<script>alert(1)</script>");
    let page = stortop::media::link_token(&app, &shop, &unnamed.replace("999", "888"), now + 600);
    for (path, name) in [
        (path.clone(), "photo.png"),
        (format!("/media/{page}"), "%D0%A1%D1%82%D1%80%201.html"),
    ] {
        let (status, headers, _) = fetch(&app, SHOP, &path, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "application/octet-stream");
        assert_eq!(
            headers["content-disposition"],
            format!("attachment; filename*=UTF-8''{name}")
        );
        assert_eq!(
            headers["content-security-policy"],
            "default-src 'none'; sandbox"
        );
    }
    memory.share(PNG, "image/png", "photo.png", &pixels);
    // Not shared with Stor (any more): the same answer.
    memory.files.lock().unwrap().remove(PNG);
    assert_eq!(fetch(&app, SHOP, &path, &[]).await.0, StatusCode::NOT_FOUND);
    memory.share(PNG, "image/png", "photo.png", &pixels);
    assert_eq!(fetch(&app, SHOP, &path, &[]).await.0, StatusCode::OK);

    // A tab that stops naming the file stops it: the link, though it hasn't ended, is dead.
    memory.set("sheet", "Products", 1, 9, "https://a.example/clip.WEBM");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 1 product · 1 post");
    assert_eq!(fetch(&app, SHOP, &path, &[]).await.0, StatusCode::NOT_FOUND);
    assert_eq!(fetch(&app, SHOP, &clip, &[]).await.0, StatusCode::OK);
    // A file the merchant didn't share, or one that isn't media: the row is named, and the
    // last good reading stays.
    for (cell, error) in [
        (
            "drive:1AbCdEfGhIjKlMnOpQrSt555",
            "Error: Posts row 2: Drive file 1AbCdEfGhIjKlMnOpQrSt555 is not shared with Stor",
        ),
        (
            "drive:1AbCdEfGhIjKlMnOpQrSt444",
            "Error: Posts row 2: Drive file 1AbCdEfGhIjKlMnOpQrSt444 is application/vnd.google-apps.document. It has no file to download: save it as one first (File → Download)",
        ),
    ] {
        memory.share(
            "1AbCdEfGhIjKlMnOpQrSt444",
            "application/vnd.google-apps.document",
            "Doc",
            b"",
        );
        memory.set("sheet", "Posts", 1, 4, cell);
        stortop::source::sync(&app, &shop).await.unwrap();
        assert_eq!(status_line(&memory), error);
        assert_eq!(fetch(&app, SHOP, &clip, &[]).await.0, StatusCode::OK);
    }
    let (_, answer, _) = feed(&app, (Some(ANYONE), None), "").await;
    assert_eq!(answer["posts"][0]["title"], "Clip");
    assert_eq!(answer["posts"][0]["media"].as_array().unwrap().len(), 3);
}

/// Puts a Codes tab with `rows` under its header in the sheet, or replaces its rows. Stor
/// never makes this tab: it is the merchant's.
fn set_codes(memory: &Memory, rows: &[&[&str]]) {
    let all: Vec<Vec<String>> = std::iter::once(CODES_HEADER.as_slice())
        .chain(rows.iter().copied())
        .map(|r| r.iter().map(|c| c.to_string()).collect())
        .collect();
    let mut sheets = memory.sheets.lock().unwrap();
    let tabs = sheets.get_mut("sheet").unwrap();
    match tabs.iter_mut().find(|t| t.title == "Codes") {
        Some(tab) => tab.rows = all,
        None => tabs.push(Tab {
            id: 900,
            title: "Codes".into(),
            rows: all,
            merges: Vec::new(),
        }),
    }
}
/// The row of the Codes tab that holds `code`, as the sheet has it.
fn code_row(memory: &Memory, code: &str) -> Vec<String> {
    memory
        .tab("sheet", "Codes")
        .rows
        .into_iter()
        .find(|r| r.first().is_some_and(|c| c == code))
        .unwrap_or_else(|| panic!("no code {code}"))
}
/// What the catalog says can be bought of a product now.
async fn available(app: &App, sku: &str) -> i64 {
    let (_, catalog, _) = call(app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    catalog["products"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["sku"] == sku)
        .unwrap_or_else(|| panic!("{sku} is not listed"))["available"]
        .as_i64()
        .unwrap()
}
/// An order as its buyer sees it.
async fn order_view(app: &App, buyer: &Buyer, order: &Value) -> Value {
    let path = format!("/v1/orders/{}", order["id"].as_str().unwrap());
    let (status, view) = buyer.send(app, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view
}
async fn count(app: &App, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&app.db).await.unwrap()
}

#[tokio::test]
async fn a_pool_of_codes_limits_what_is_sold_and_one_goes_to_each_unit_when_it_is_paid() {
    let products: &[&[&str]] = &[
        &[
            "key",
            "License key",
            "",
            "5 USDC",
            "10",
            "",
            "",
            "",
            "",
            "",
            "Your key:",
        ],
        &["few", "Few", "", "5 USDC", "1", "", "", "", "", "", ""],
        &[
            "plan",
            "Plan",
            "",
            "5 USDC",
            "5",
            "1 month",
            "",
            "",
            "",
            "",
            "Welcome aboard",
        ],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    set_codes(
        &memory,
        &[
            &["K-1", "key", ""],
            &["K-2", "key", ""],
            &["K-3", "key", ""],
            &["F-1", "few", ""],
            &["F-2", "few", ""],
            &["P-1", "plan", ""],
            &["P-2", "plan", ""],
        ],
    );
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products");
    // The smaller of what Stock allows and the free codes.
    assert_eq!(available(&app, "key").await, 3);
    assert_eq!(available(&app, "few").await, 1);
    assert_eq!(available(&app, "plan").await, 2);
    // Codes are sealed and found by a keyed hash, never kept as they were written.
    let kept: Vec<(Vec<u8>, String)> = sqlx::query_as("SELECT hash,ciphertext FROM codes")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(kept.len(), 7);
    assert!(kept.iter().all(|(hash, sealed)| {
        *hash != stortop::crypto::hash("K-1") && !sealed.contains("K-1") && hash.len() == 32
    }));

    // Two units are held at checkout, as stock is: nobody else can have them.
    let a = Buyer::visit(&app, "shop").await;
    let (status, _) = a
        .send(&app, "PUT", "/v1/cart/key", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, order) = a.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(available(&app, "key").await, 1);
    assert_eq!(
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT p.codes_reserved,a.codes FROM products p JOIN allocations a
             ON a.store_id=p.store_id AND a.sku=p.sku WHERE p.sku='key'"
        )
        .fetch_one(&app.db)
        .await
        .unwrap(),
        (2, 2)
    );
    let b = Buyer::visit(&app, "shop").await;
    let (status, refused) = b
        .send(&app, "PUT", "/v1/cart/key", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("inventory_unavailable"))
    );
    let (status, _) = b
        .send(&app, "PUT", "/v1/cart/key", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(status, StatusCode::OK);
    // Nothing is delivered before the payment confirms.
    let unpaid = order_view(&app, &a, &order).await;
    assert_eq!(unpaid["status"], "awaiting_payment");
    assert!(unpaid["delivery"].is_null());

    // Paid: each unit gets its own code, the first free ones in the tab's order, and the
    // product's text is shown beside them. The order keeps them sealed.
    confirm(&app, &shop, &order).await;
    let paid = order_view(&app, &a, &order).await;
    assert_eq!(paid["status"], "delivered");
    assert_eq!(paid["delivery"], json!(["K-1", "K-2"]));
    assert_eq!(paid["items"][0]["instructions"], "Your key:");
    let sealed: String = sqlx::query_scalar("SELECT codes_ciphertext FROM orders WHERE id=?")
        .bind(order["id"].as_str().unwrap())
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert!(!sealed.contains("K-1"));
    assert_eq!(
        count(&app, "SELECT codes_reserved FROM products WHERE sku='key'").await,
        0
    );
    assert_eq!(available(&app, "key").await, 1);

    // The order goes into each code's row, found by the code when written: rows moved.
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .iter_mut()
        .find(|t| t.title == "Codes")
        .unwrap()
        .rows
        .insert(1, vec!["K-0".into(), "key".into(), "".into()]);
    stortop::source::codes::tick(&app).await.unwrap();
    let id = order["id"].as_str().unwrap();
    assert_eq!(code_row(&memory, "K-1")[2], id);
    assert_eq!(code_row(&memory, "K-2")[2], id);
    assert_eq!(code_row(&memory, "K-3")[2], "");
    assert_eq!(code_row(&memory, "K-0")[2], "");
    assert_eq!(memory.tab("sheet", "Codes").rows[1][0], "K-0");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM code_outbox WHERE written_at IS NOT NULL"
        )
        .await,
        2
    );

    // A read that began before the write hasn't seen it: the codes stay taken. One that
    // began after has, and from then on the tab decides.
    let before: Vec<stortop::source::sheet::CodeRow> = [
        ("K-1", "key"),
        ("K-2", "key"),
        ("K-3", "key"),
        ("F-1", "few"),
        ("F-2", "few"),
        ("P-1", "plan"),
        ("P-2", "plan"),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (code, sku))| stortop::source::sheet::CodeRow {
        code: code.into(),
        sku: sku.into(),
        order: String::new(),
        at: n + 1,
    })
    .collect();
    stortop::source::codes::publish(&app, &shop, 900, &before, 0)
        .await
        .unwrap();
    assert_eq!(available(&app, "key").await, 1);
    sqlx::query("UPDATE code_outbox SET written_at=written_at-10")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM code_outbox").await, 0);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM codes WHERE sku='key' AND order_id<>''"
        )
        .await,
        2
    );
    // K-0 is free, and so is K-3.
    assert_eq!(available(&app, "key").await, 2);
    // The merchant clears an Order cell: the code is free again.
    let at = memory
        .tab("sheet", "Codes")
        .rows
        .iter()
        .position(|r| r[0] == "K-1")
        .unwrap();
    memory.set("sheet", "Codes", at, 2, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(available(&app, "key").await, 3);

    // The merchant deletes rows after an order was taken: it is paid, and no code is left
    // to give. It is left to the merchant, with its units released.
    let c = Buyer::visit(&app, "shop").await;
    c.send(&app, "PUT", "/v1/cart/key", Some(json!({"quantity": 3})))
        .await;
    let (status, late) = c.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{late}");
    set_codes(
        &memory,
        &[
            &["K-2", "key", id],
            &["K-3", "key", ""],
            &["F-1", "few", ""],
            &["F-2", "few", ""],
            &["P-1", "plan", ""],
            &["P-2", "plan", ""],
        ],
    );
    stortop::source::sync(&app, &shop).await.unwrap();
    confirm(&app, &shop, &late).await;
    let view = order_view(&app, &c, &late).await;
    assert_eq!(view["status"], "late_payment");
    assert!(view["delivery"].is_null());
    assert_eq!(
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT reserved,sold,codes_reserved FROM products WHERE sku='key'"
        )
        .fetch_one(&app.db)
        .await
        .unwrap(),
        (0, 2, 0)
    );
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM orders WHERE status='late_payment' AND codes_ciphertext IS NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM code_outbox WHERE sku='key' AND written_at IS NULL"
        )
        .await,
        0
    );

    // A product with a period is one delivery for the whole purchase, however many
    // periods, and a renewal is one more: it takes a code, though no unit of stock.
    let key = "member-7d1f0c2e-5b8a-4e61";
    let d = Buyer::visit(&app, "shop").await;
    d.send(&app, "PATCH", "/v1/cart", Some(json!({"access": key})))
        .await;
    d.send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 3})))
        .await;
    let (status, first) = d.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    confirm(&app, &shop, &first).await;
    let paid = order_view(&app, &d, &first).await;
    assert_eq!(paid["delivery"], json!(["P-1"]));
    assert_eq!(paid["items"][0]["instructions"], "Welcome aboard");
    assert_eq!(paid["access"], key);
    let (status, bag) = d
        .send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(
        (status, bag["items"][0]["renewal"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    let (status, renewal) = d.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{renewal}");
    assert_eq!(
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT quantity,codes FROM allocations WHERE order_id=? AND sku='plan'"
        )
        .bind(renewal["id"].as_str().unwrap())
        .fetch_one(&app.db)
        .await
        .unwrap(),
        (0, 1)
    );
    confirm(&app, &shop, &renewal).await;
    let paid = order_view(&app, &d, &renewal).await;
    assert_eq!(paid["delivery"], json!(["P-2"]));
    // The pool is empty now: even the key that holds the product can't renew it.
    assert_eq!(available(&app, "plan").await, 0);
    let (status, refused) = d
        .send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("inventory_unavailable"))
    );

    // Without its tab, a product that had codes is not sold without one, and the status
    // says so. Stor does not make the tab again.
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .retain(|t| t.title != "Codes");
    stortop::source::sync(&app, &shop).await.unwrap();
    let line = status_line(&memory);
    assert!(
        line.starts_with("Error: no Codes tab, so the 3 products with codes can't be sold"),
        "{line}"
    );
    assert!(!memory.titles("sheet").contains(&"Codes".to_string()));
    for sku in ["key", "few", "plan"] {
        assert_eq!(available(&app, sku).await, 0, "{sku}");
    }
    let e = Buyer::visit(&app, "shop").await;
    let (status, refused) = e
        .send(&app, "PUT", "/v1/cart/key", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("inventory_unavailable"))
    );
    // Restored, it sells again.
    set_codes(&memory, &[&["K-3", "key", ""], &["F-1", "few", ""]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products");
    assert_eq!(
        (available(&app, "key").await, available(&app, "few").await),
        (1, 1)
    );
    stortop::source::codes::tick(&app).await.unwrap();
}

#[tokio::test]
async fn a_mistake_in_the_codes_tab_names_its_row_and_the_last_good_pool_stays() {
    let products: &[&[&str]] = &[
        &["key", "Key", "", "5 USDC", "10", "", "", "", "", "", ""],
        &["book", "Book", "", "3 USDC", "9", "", "", "", "", "", ""],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    set_codes(&memory, &[&["K-1", "key", ""], &["K-2", "key", ""]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 2 products");
    assert_eq!(
        (available(&app, "key").await, available(&app, "book").await),
        (2, 9)
    );
    let long = "x".repeat(501);
    let cases: Vec<(Vec<[&str; 3]>, &str)> = vec![
        (
            vec![["K-1", "key", ""], ["K-9", "nope", ""]],
            "Error: Codes row 3: nope is not a SKU in Products",
        ),
        (
            vec![["K-1", "key", ""], ["K-1", "key", ""]],
            "Error: Codes row 3: this code is already in row 2",
        ),
        (
            vec![["K-1", "key", ""], ["K-1", "book", ""]],
            "Error: Codes row 3: this code is already in row 2",
        ),
        (
            vec![[long.as_str(), "key", ""]],
            "Error: Codes row 2: Code is longer than 500 characters",
        ),
        (
            vec![["", "key", "ord_x"]],
            "Error: Codes row 2: add the Code",
        ),
    ];
    for (rows, error) in cases {
        let rows: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
        set_codes(&memory, &rows);
        stortop::source::sync(&app, &shop).await.unwrap();
        assert_eq!(status_line(&memory), error);
        // The last good reading stays.
        assert_eq!(available(&app, "key").await, 2, "{error}");
    }
    // Too many rows: a header and 50,000 codes are the most.
    {
        let mut sheets = memory.sheets.lock().unwrap();
        let tab = sheets
            .get_mut("sheet")
            .unwrap()
            .iter_mut()
            .find(|t| t.title == "Codes")
            .unwrap();
        tab.rows = std::iter::once(CODES_HEADER.map(String::from).to_vec())
            .chain((0..50_001).map(|n| vec![format!("c{n}"), "key".into(), String::new()]))
            .collect();
    }
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Codes: more than 50000 rows. Delete the rows of codes already delivered"
    );
    assert_eq!(available(&app, "key").await, 2);
    // Mended, and a catalog without codes was never affected.
    set_codes(&memory, &[&["K-1", "key", ""]]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 2 products");
    assert_eq!(
        (available(&app, "key").await, available(&app, "book").await),
        (1, 9)
    );
}

#[tokio::test]
async fn a_product_asks_its_buyer_and_the_answers_follow_the_line_into_the_order_and_history() {
    let products: &[&[&str]] = &[
        &[
            "ticket",
            "Ticket",
            "",
            "2 USDC",
            "10",
            "",
            "",
            "",
            "Name on the ticket\nAnything else? (optional)",
            "",
            "Door code",
        ],
        &[
            "extra",
            "Extra",
            "",
            "1 USDC",
            "10",
            "",
            "",
            "",
            "Note (optional)",
            "",
            "",
        ],
        &["plain", "Plain", "", "1 USDC", "10", "", "", "", "", "", ""],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    assert_eq!(status_line(&memory), "Live · 3 products");
    let buyer = Buyer::visit(&app, "shop").await;
    assert_eq!(
        buyer.product(&app, "ticket").await["questions"],
        json!([
            {"text": "Name on the ticket", "required": true},
            {"text": "Anything else?", "required": false}
        ])
    );
    assert_eq!(buyer.product(&app, "plain").await["questions"], json!([]));

    // A required answer is needed to put the product in the bag, and what is wrong with
    // the others is told apart.
    let long = "x".repeat(1001);
    for (answers, status, error) in [
        (None, StatusCode::CONFLICT, "answers_required"),
        (
            Some(json!(["", "a note"])),
            StatusCode::CONFLICT,
            "answers_required",
        ),
        (
            Some(json!(["  ", ""])),
            StatusCode::CONFLICT,
            "answers_required",
        ),
        (
            Some(json!(["Ada"])),
            StatusCode::BAD_REQUEST,
            "invalid_answers",
        ),
        (
            Some(json!(["Ada", "", ""])),
            StatusCode::BAD_REQUEST,
            "invalid_answers",
        ),
        (
            Some(json!([long, ""])),
            StatusCode::BAD_REQUEST,
            "invalid_answers",
        ),
        (
            Some(json!(["Ada", "\u{7}"])),
            StatusCode::BAD_REQUEST,
            "invalid_answers",
        ),
    ] {
        let mut body = json!({"quantity": 1});
        if let Some(answers) = answers {
            body["answers"] = answers;
        }
        let (got, value) = buyer
            .send(&app, "PUT", "/v1/cart/ticket", Some(body.clone()))
            .await;
        assert_eq!(
            (got, value["error"].as_str()),
            (status, Some(error)),
            "{body}"
        );
    }
    let (_, bag) = buyer.send(&app, "GET", "/v1/cart", None).await;
    assert_eq!(bag["items"], json!([]));
    // Answers are plain text, trimmed, and kept on the line; changing the quantity keeps them.
    let (status, bag) = buyer
        .send(
            &app,
            "PUT",
            "/v1/cart/ticket",
            Some(json!({"quantity": 1, "answers": ["  Ada ", ""]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["answers"], json!(["Ada", ""]));
    assert_eq!(bag["items"][0]["answered"], true);
    let (status, bag) = buyer
        .send(&app, "PUT", "/v1/cart/ticket", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["answers"], json!(["Ada", ""]));
    // They are sealed in the bag too.
    let sealed: Vec<String> = sqlx::query_scalar(
        "SELECT answers_ciphertext FROM carts WHERE answers_ciphertext IS NOT NULL",
    )
    .fetch_all(&app.db)
    .await
    .unwrap();
    assert_eq!(sealed.len(), 1);
    assert!(!sealed[0].contains("Ada"));
    // Only optional questions: nothing to answer. None at all: nothing to give.
    let (status, bag) = buyer
        .send(&app, "PUT", "/v1/cart/extra", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["answered"], true);
    let (status, refused) = buyer
        .send(
            &app,
            "PUT",
            "/v1/cart/plain",
            Some(json!({"quantity": 1, "answers": ["x"]})),
        )
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_answers"))
    );
    let (status, _) = buyer
        .send(
            &app,
            "PUT",
            "/v1/cart/plain",
            Some(json!({"quantity": 1, "answers": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // The same questions keep the answers. A changed set voids them, at the bag and at
    // checkout, until the buyer answers the new ones.
    stortop::source::sync(&app, &shop).await.unwrap();
    let (_, bag) = buyer.send(&app, "GET", "/v1/cart", None).await;
    let ticket = bag["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["sku"] == "ticket")
        .unwrap();
    assert_eq!(ticket["answers"], json!(["Ada", ""]));
    memory.set(
        "sheet",
        "Products",
        1,
        8,
        "Name on the ticket\nPhone (optional)",
    );
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products");
    let (_, bag) = buyer.send(&app, "GET", "/v1/cart", None).await;
    let ticket = bag["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["sku"] == "ticket")
        .unwrap();
    assert_eq!(
        (&ticket["answers"], &ticket["answered"]),
        (&json!(["", ""]), &json!(false))
    );
    let (status, refused) = buyer
        .send(&app, "PUT", "/v1/cart/ticket", Some(json!({"quantity": 3})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("answers_required"))
    );
    let (status, refused) = buyer.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("answers_required"))
    );
    assert_eq!(count(&app, "SELECT COUNT(*) FROM orders").await, 0);
    let (status, bag) = buyer
        .send(
            &app,
            "PUT",
            "/v1/cart/ticket",
            Some(json!({"quantity": 2, "answers": ["Ada", "555"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");

    // The order keeps them sealed and shows them to its buyer, line by line.
    let (status, order) = buyer.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    let item = |order: &Value, sku: &str| {
        order["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["sku"] == sku)
            .unwrap()
            .clone()
    };
    assert_eq!(
        item(&order, "ticket")["answers"],
        json!([
            {"question": "Name on the ticket", "answer": "Ada"},
            {"question": "Phone", "answer": "555"}
        ])
    );
    assert_eq!(
        item(&order, "extra")["answers"],
        json!([{"question": "Note", "answer": ""}])
    );
    assert!(item(&order, "plain")["answers"].is_null());
    let sealed: String = sqlx::query_scalar("SELECT answers_ciphertext FROM orders WHERE id=?")
        .bind(order["id"].as_str().unwrap())
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert!(!sealed.contains("Ada") && !sealed.contains("555"));
    // An order's answers can't be changed after.
    assert!(
        sqlx::query("UPDATE orders SET answers_ciphertext=NULL")
            .execute(&app.db)
            .await
            .is_err()
    );
    // Stage 3 reads them back by SKU.
    let answers = stortop::commerce::ask::of_order(&app, &shop, order["id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(answers["ticket"][1].answer, "555");
    assert!(!answers.contains_key("plain"));

    // Paid: the same in the order view, and in Orders as `Question: answer` lines in its
    // new last column.
    confirm(&app, &shop, &order).await;
    let paid = order_view(&app, &buyer, &order).await;
    assert_eq!(paid["status"], "delivered");
    assert_eq!(item(&paid, "ticket")["answers"][0]["answer"], "Ada");
    stortop::source::orders::tick(&app).await.unwrap();
    let history = memory.tab("sheet", "Orders").rows;
    assert_eq!(history[0].len(), 11);
    assert_eq!(history[0][10], "Answers");
    let answered: Vec<(&str, &str)> = history[1..]
        .iter()
        .map(|r| (r[2].as_str(), r[10].as_str()))
        .collect();
    assert_eq!(
        answered,
        [
            ("extra", ""),
            ("plain", ""),
            ("ticket", "Name on the ticket: Ada\nPhone: 555")
        ]
    );
}

#[tokio::test]
async fn a_sale_window_lists_a_product_before_it_opens_and_stops_selling_it_after_it_closes() {
    let products: &[&[&str]] = &[
        &[
            "early",
            "Early",
            "",
            "2 USDC",
            "10",
            "",
            "2999-01-01",
            "",
            "",
            "",
            "",
        ],
        &[
            "open",
            "Open",
            "",
            "2 USDC",
            "10",
            "",
            "2001-01-01",
            "2999-01-01",
            "",
            "",
            "",
        ],
        &[
            "late",
            "Late",
            "",
            "2 USDC",
            "10",
            "",
            "",
            "2001-01-01",
            "",
            "",
            "",
        ],
        &[
            "plan",
            "Plan",
            "",
            "2 USDC",
            "5",
            "1 month",
            "2001-01-01",
            "2999-01-01",
            "",
            "",
            "",
        ],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    assert_eq!(status_line(&memory), "Live · 4 products");
    // Listed with its window until it closes: then not listed. Before it opens, it says
    // when it goes on sale.
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    let listed: Vec<&str> = catalog["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["sku"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["early", "open", "plan"]);
    let by = |sku: &str| {
        catalog["products"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["sku"] == sku)
            .unwrap()
            .clone()
    };
    let (early, open) = (by("early"), by("open"));
    assert_eq!(
        (
            &early["on_sale"],
            &early["on_sale_from"],
            &early["on_sale_until"]
        ),
        (&json!(false), &json!("2999-01-01T00:00:00Z"), &Value::Null)
    );
    assert_eq!(
        (&open["on_sale"], &open["on_sale_until"]),
        (&json!(true), &json!("2999-01-01T00:00:00Z"))
    );

    // Neither can be put in the bag.
    let buyer = Buyer::visit(&app, "shop").await;
    for sku in ["early", "late"] {
        let (status, refused) = buyer
            .send(
                &app,
                "PUT",
                &format!("/v1/cart/{sku}"),
                Some(json!({"quantity": 1})),
            )
            .await;
        assert_eq!(
            (status, refused["error"].as_str()),
            (StatusCode::CONFLICT, Some("not_on_sale")),
            "{sku}"
        );
    }
    // Two buyers fill their bags inside the window, and one pays.
    let (paying, waiting) = (
        Buyer::visit(&app, "shop").await,
        Buyer::visit(&app, "shop").await,
    );
    for who in [&paying, &waiting] {
        let (status, _) = who
            .send(&app, "PUT", "/v1/cart/open", Some(json!({"quantity": 1})))
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, order) = paying.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    // The window closes (and `early` opens).
    memory.set("sheet", "Products", 2, 6, "2000-01-01");
    memory.set("sheet", "Products", 2, 7, "2001-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 4 products");
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    assert!(
        !catalog["products"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["sku"] == "open")
    );
    // An order made inside the window and paid after it completes.
    confirm(&app, &shop, &order).await;
    assert_eq!(
        order_view(&app, &paying, &order).await["status"],
        "delivered"
    );
    // A bag that held it can't buy it any more, and doesn't count it in a payment.
    let (_, bag) = waiting.send(&app, "GET", "/v1/cart", None).await;
    assert_eq!(bag["items"][0]["on_sale"], false);
    assert_eq!(bag["groups"], json!([]));
    let (status, refused) = waiting.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_on_sale"))
    );
    let (status, refused) = waiting
        .send(&app, "PUT", "/v1/cart/open", Some(json!({"quantity": 2})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_on_sale"))
    );

    // Opened in the sheet, a product is bought. Moved to the future again, a bag that
    // holds it can't check out until it opens.
    memory.set("sheet", "Products", 1, 6, "2001-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    let early = Buyer::visit(&app, "shop").await;
    let (status, _) = early
        .send(&app, "PUT", "/v1/cart/early", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(status, StatusCode::OK);
    memory.set("sheet", "Products", 1, 6, "2999-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    let (status, refused) = early.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_on_sale"))
    );
    let (_, bag) = early.send(&app, "GET", "/v1/cart", None).await;
    assert_eq!(bag["items"][0]["on_sale_from"], "2999-01-01T00:00:00Z");

    // A renewal obeys the window too: bought inside it, refused once it has closed, while
    // the access that was bought stays.
    let key = "renewer-7d1f0c2e-5b8a-4e61";
    let renewer = Buyer::visit(&app, "shop").await;
    renewer
        .send(&app, "PATCH", "/v1/cart", Some(json!({"access": key})))
        .await;
    renewer
        .send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 1})))
        .await;
    let (status, plan) = renewer.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    confirm(&app, &shop, &plan).await;
    assert_eq!(check(&app, key, "plan").await["active"], true);
    let (status, _) = renewer
        .send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(status, StatusCode::OK);
    memory.set("sheet", "Products", 4, 6, "2000-01-01");
    memory.set("sheet", "Products", 4, 7, "2001-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    let (status, refused) = renewer
        .send(&app, "PUT", "/v1/cart/plan", Some(json!({"quantity": 1})))
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_on_sale"))
    );
    let (status, refused) = renewer.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::CONFLICT, Some("not_on_sale"))
    );
    assert_eq!(check(&app, key, "plan").await["active"], true);

    // A window that ends before it starts is a mistake in its row. The last good catalog
    // stays.
    memory.set("sheet", "Products", 1, 6, "2999-01-01");
    memory.set("sheet", "Products", 1, 7, "2998-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 2: Until must be after From"
    );
    memory.set("sheet", "Products", 1, 7, "soon");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 2: Until must be a date, like 2026-12-31"
    );
}

/// What an events endpoint was sent.
struct Hit {
    headers: HeaderMap,
    body: String,
}
/// A seller's endpoint at `url`: it answers with `status` (changeable) and keeps what it got.
struct Receiver {
    url: String,
    status: Arc<std::sync::atomic::AtomicU16>,
    hits: Arc<Mutex<Vec<Hit>>>,
}
impl Receiver {
    async fn new(status: u16) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/stor", listener.local_addr().unwrap());
        let (code, hits) = (
            Arc::new(std::sync::atomic::AtomicU16::new(status)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let (answer, kept) = (code.clone(), hits.clone());
        let server = Router::new().route(
            "/stor",
            post(move |headers: HeaderMap, body: String| {
                let (answer, kept) = (answer.clone(), kept.clone());
                async move {
                    kept.lock().unwrap().push(Hit { headers, body });
                    StatusCode::from_u16(answer.load(std::sync::atomic::Ordering::Relaxed)).unwrap()
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        Self {
            url,
            status: code,
            hits,
        }
    }
    fn answer(&self, status: u16) {
        self.status
            .store(status, std::sync::atomic::Ordering::Relaxed);
    }
    fn hits(&self) -> usize {
        self.hits.lock().unwrap().len()
    }
    /// The body of the `n`th request, as JSON.
    fn body(&self, n: usize) -> Value {
        serde_json::from_str(&self.hits.lock().unwrap()[n].body).unwrap()
    }
}

/// An order of `store` (made directly, awaiting payment) of 2 Guides at 1.25 USDC.
async fn direct_order(app: &App, store: &StoreId, id: &str, items: &str) {
    let connection: String =
        sqlx::query_scalar("SELECT id FROM connections WHERE store_id=? LIMIT 1")
            .bind(&store.0)
            .fetch_one(&app.db)
            .await
            .unwrap();
    sqlx::query("INSERT OR IGNORE INTO customers(store_id,id_hash,created_at) VALUES(?,?,0)")
        .bind(&store.0)
        .bind(stortop::crypto::hash("customer"))
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at) VALUES(?,?,?,?,?,'awaiting_payment','eip155:1',?,'2500000',?,'unused',86400,?)")
        .bind(&store.0)
        .bind(id)
        .bind(stortop::crypto::hash("customer"))
        .bind(connection)
        .bind(id)
        .bind(USDC)
        .bind(items)
        .bind(stortop::time::now() + 600)
        .execute(&app.db)
        .await
        .unwrap();
}
const GUIDES: &str =
    r#"[{"sku":"guide","title":"Guide","quantity":2,"access":null,"unit_amount":"1250000"}]"#;
async fn set_status(app: &App, store: &StoreId, order: &str, status: &str) {
    sqlx::query("UPDATE orders SET status=? WHERE store_id=? AND id=?")
        .bind(status)
        .bind(&store.0)
        .bind(order)
        .execute(&app.db)
        .await
        .unwrap();
}
/// A store made directly, with a payment connection (USDC) and, when `events` is a URL,
/// events signed with the secret `[5; 32]`.
async fn direct_store(app: &App, id: &str, events: Option<&str>) -> StoreId {
    let store = StoreId(id.into());
    sqlx::query("INSERT INTO stores(id,slug,source_kind,source_id,metadata_json,created_at) VALUES(?,?,'google',?,?,0)")
        .bind(id)
        .bind(id)
        .bind(format!("sheet-{id}"))
        .bind(serde_json::to_string(&stortop::commerce::catalog::Metadata::new(id)).unwrap())
        .execute(&app.db)
        .await
        .unwrap();
    let view = json!({"chains":[{"id":"eip155:1","name":"Ethereum","assets":[
        {"id":USDC,"symbol":"USDC","decimals":6}]}]});
    sqlx::query("INSERT INTO connections(store_id,id,origin,project_id,key_hash,access_ciphertext,webhook_id,webhook_ciphertext,hook_id,status,view_json,created_at) VALUES(?,'conn','http://api','shop',x'00','unused','wh','unused',?,'active',?,0)")
        .bind(id)
        .bind(format!("hook-{id}"))
        .bind(view.to_string())
        .execute(&app.db)
        .await
        .unwrap();
    if let Some(url) = events {
        let secret = stortop::payroof::signature::encode_webhook_secret(&[5; 32]);
        stortop::events::publish(app, &store, url, &secret)
            .await
            .unwrap();
    }
    store
}

#[tokio::test]
async fn a_paid_order_is_sent_to_the_sellers_endpoint_signed_and_as_bought() {
    let products: &[&[&str]] = &[
        &[
            "ticket",
            "Ticket",
            "",
            "2 USDC",
            "10",
            "",
            "",
            "",
            "Name on the ticket",
            "",
            "Door code",
        ],
        &[
            "pass", "Pass", "", "3 USDC", "10", "lifetime", "", "", "", "", "Welcome",
        ],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    let endpoint = Receiver::new(200).await;
    let buyer = Buyer::visit(&app, "shop").await;
    let put = |sku: &'static str, body: Value| {
        let (app, buyer) = (&app, &buyer);
        async move {
            let (status, bag) = buyer
                .send(app, "PUT", &format!("/v1/cart/{sku}"), Some(body))
                .await;
            assert_eq!(status, StatusCode::OK, "{bag}");
        }
    };
    // Each order has an address of its own here, so another token there is its stray payment.
    memory.set("sheet", "Payments", 3, 1, "order");
    stortop::source::sync(&app, &shop).await.unwrap();
    // Without EVENTS, a paid order tells no one.
    put("ticket", json!({"quantity": 1, "answers": ["Grace"]})).await;
    let (_, first) = buyer.checkout(&app, &shop).await;
    confirm(&app, &shop, &first).await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);

    // With it, Stor makes the secret and writes it into the sheet.
    memory.set("sheet", "Payments", 4, 1, &endpoint.url);
    stortop::source::sync(&app, &shop).await.unwrap();
    let secret = memory.tab("sheet", "Payments").rows[5][1].clone();
    let key = stortop::payroof::signature::decode_webhook_secret(&secret).unwrap();
    put("ticket", json!({"quantity": 2, "answers": ["Ada"]})).await;
    put("pass", json!({"quantity": 1})).await;
    let (_, second) = buyer.checkout(&app, &shop).await;
    // Not paid yet: nothing to tell.
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);
    confirm(&app, &shop, &second).await;
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT type FROM event_outbox")
            .fetch_all(&app.db)
            .await
            .unwrap(),
        ["order.paid"]
    );
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), 1);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);

    // The signature is Payroof's scheme: HMAC-SHA256 of `timestamp.body`, under the secret.
    let (headers, raw) = {
        let hits = endpoint.hits.lock().unwrap();
        (hits[0].headers.clone(), hits[0].body.clone())
    };
    assert_eq!(headers["content-type"], "application/json");
    let timestamp: i64 = headers["stor-timestamp"].to_str().unwrap().parse().unwrap();
    assert!(
        stortop::payroof::signature::verify_webhook(
            &key,
            timestamp,
            raw.as_bytes(),
            headers["stor-signature"].to_str().unwrap(),
            stortop::time::now()
        )
        .is_ok()
    );
    let edited = raw.replace("Ada", "Eve");
    assert!(
        stortop::payroof::signature::verify_webhook(
            &key,
            timestamp,
            edited.as_bytes(),
            headers["stor-signature"].to_str().unwrap(),
            stortop::time::now()
        )
        .is_err()
    );

    // The order as it was bought, and none of what is the buyer's.
    let event = endpoint.body(0);
    assert_eq!(headers["stor-event-id"], event["id"].as_str().unwrap());
    assert!(event["id"].as_str().unwrap().starts_with("evt_"));
    let paid = order_view(&app, &buyer, &second).await;
    let key_issued = paid["access"].as_str().unwrap();
    assert_eq!(event["type"], "order.paid");
    assert_eq!(event["store"], "shop");
    assert!(chrono::DateTime::parse_from_rfc3339(event["created_at"].as_str().unwrap()).is_ok());
    let order = &event["order"];
    assert_eq!(
        (&order["id"], &order["status"]),
        (&second["id"], &json!("delivered"))
    );
    assert!(chrono::DateTime::parse_from_rfc3339(order["created_at"].as_str().unwrap()).is_ok());
    let mut lines = order["items"].as_array().unwrap().clone();
    lines.sort_by_key(|l| l["sku"].as_str().unwrap().to_string());
    assert_eq!(
        lines,
        [
            json!({"sku":"pass","title":"Pass","quantity":1,"access":"lifetime","answers":[]}),
            json!({"sku":"ticket","title":"Ticket","quantity":2,"access":null,
                   "answers":[{"question":"Name on the ticket","answer":"Ada"}]}),
        ]
    );
    assert_eq!(
        order["payment"],
        json!({"chain":"eip155:1","asset":USDC,"token":"USDC","amount":"7",
               "amount_atomic":"7000000","transaction":"0xtx","payers":[]})
    );
    assert_eq!(order["access_key"], key_issued);
    assert!(!raw.contains("Door code") && !raw.contains("Welcome") && !raw.contains("delivery"));

    // A payment of another token is told too, as a stray payment to refund: with no key,
    // the order as it is (still waiting for its own payment) and what arrived in its own
    // token. It has its Orders row.
    put("ticket", json!({"quantity": 1, "answers": ["Hopper"]})).await;
    let (_, third) = buyer.checkout(&app, &shop).await;
    report(
        &app,
        &shop,
        &third,
        ("confirmed", "eip155:1/slip44:60", &json!("5")),
        "w",
    )
    .await;
    let view = order_view(&app, &buyer, &third).await;
    assert_eq!(view["status"], "awaiting_payment");
    assert_eq!(view["stray"][0]["amount"], "5");
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), 2);
    let stray = endpoint.body(1);
    assert_eq!(stray["type"], "order.stray_payment");
    assert_eq!(stray["order"]["status"], "awaiting_payment");
    assert_eq!(stray["order"]["id"], third["id"]);
    assert_eq!(stray["order"]["access_key"], Value::Null);
    assert_eq!(stray["order"]["payment"]["transaction"], Value::Null);
    assert_eq!(
        stray["order"]["stray_payment"],
        json!({"chain":"eip155:1","asset":"eip155:1/slip44:60","token":"ETH",
               "amount":"0.000000000000000005","amount_atomic":"5","transaction":"0xtx","payer":null})
    );
    stortop::source::orders::tick(&app).await.unwrap();
    let history = memory.tab("sheet", "Orders").rows;
    let row = history
        .iter()
        .find(|r| r[1] == third["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        (row[8].as_str(), row[9].as_str(), row[10].as_str()),
        ("stray payment", "0xtx", "")
    );
    // The buyer then pays correctly: delivered, and told as any paid order.
    confirm(&app, &shop, &third).await;
    let delivered = order_view(&app, &buyer, &third).await;
    assert_eq!(delivered["status"], "delivered");
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), 3);
    assert_eq!(endpoint.body(2)["type"], "order.paid");
    stortop::source::orders::tick(&app).await.unwrap();
    let statuses: Vec<String> = memory
        .tab("sheet", "Orders")
        .rows
        .iter()
        .filter(|r| r[1] == third["id"].as_str().unwrap())
        .map(|r| r[8].to_string())
        .collect();
    assert_eq!(statuses.len(), 2, "{statuses:?}");
    assert!(
        statuses.contains(&"delivered".to_string())
            && statuses.contains(&"stray payment".to_string())
    );
}

#[tokio::test]
async fn the_payments_tab_makes_keeps_and_checks_the_events_secret() {
    let (app, memory, shop) = live(&[], &[]).await;
    let payments = || memory.tab("sheet", "Payments").rows;
    assert_eq!(
        (payments()[4][0].as_str(), payments()[5][0].as_str()),
        ("EVENTS", "EVENTS SECRET")
    );
    let kept = || {
        let app = app.clone();
        let shop = shop.clone();
        async move {
            let row =
                sqlx::query("SELECT events_url,events_secret_ciphertext FROM stores WHERE id=?")
                    .bind(&shop.0)
                    .fetch_one(&app.db)
                    .await
                    .unwrap();
            use sqlx::Row;
            let (url, sealed): (Option<String>, Option<String>) =
                (row.get("events_url"), row.get("events_secret_ciphertext"));
            (url, sealed)
        }
    };
    // Nothing asked: no events, and no secret made.
    assert_eq!(kept().await, (None, None));
    assert_eq!(payments()[5][1], "");

    // A URL gets a secret, in the sheet, and sealed in the database.
    memory.set("sheet", "Payments", 4, 1, "https://hooks.example/stor");
    stortop::source::sync(&app, &shop).await.unwrap();
    let secret = payments()[5][1].clone();
    assert!(secret.starts_with("whsec_"));
    assert!(stortop::payroof::signature::decode_webhook_secret(&secret).is_ok());
    let (url, sealed) = kept().await;
    assert_eq!(url.as_deref(), Some("https://hooks.example/stor"));
    let sealed = sealed.unwrap();
    assert!(!sealed.contains(&secret));
    let opened =
        stortop::crypto::open(&app.master, stortop::events::aad(&shop).as_bytes(), &sealed)
            .unwrap();
    assert_eq!(&*opened, secret.as_bytes());
    // Unchanged, it is not written again.
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(payments()[5][1], secret);
    assert_eq!(kept().await.1.unwrap(), sealed);
    assert!(
        !status_line(&memory).starts_with("Error"),
        "{}",
        status_line(&memory)
    );

    // A secret the seller wrote is used.
    let own = stortop::payroof::signature::encode_webhook_secret(&[8; 32]);
    memory.set("sheet", "Payments", 5, 1, &own);
    stortop::source::sync(&app, &shop).await.unwrap();
    let opened = stortop::crypto::open(
        &app.master,
        stortop::events::aad(&shop).as_bytes(),
        &kept().await.1.unwrap(),
    )
    .unwrap();
    assert_eq!(&*opened, own.as_bytes());

    // A mistake names its row, and the last good events stay.
    for (row, value, error) in [
        (
            4,
            "ftp://hooks.example/stor",
            "Error: Payments row 5: EVENTS must be an HTTPS URL",
        ),
        (4, "not a url", "Error: Payments row 5: EVENTS is not a URL"),
        (
            4,
            "https://user:pw@hooks.example/",
            "Error: Payments row 5: EVENTS must not hold a login or a #fragment",
        ),
        (
            5,
            "whsec_short",
            "Error: Payments row 6: EVENTS SECRET must be whsec_ and 32 bytes in base64url. Clear it and Stor makes one",
        ),
    ] {
        memory.set("sheet", "Payments", row, 1, value);
        stortop::source::sync(&app, &shop).await.unwrap();
        assert_eq!(status_line(&memory), error, "{value}");
        let (url, sealed) = kept().await;
        assert_eq!(url.as_deref(), Some("https://hooks.example/stor"));
        let opened = stortop::crypto::open(
            &app.master,
            stortop::events::aad(&shop).as_bytes(),
            &sealed.unwrap(),
        )
        .unwrap();
        assert_eq!(&*opened, own.as_bytes());
        memory.set("sheet", "Payments", 4, 1, "https://hooks.example/stor");
        memory.set("sheet", "Payments", 5, 1, &own);
    }
    // The catalog and the rest keep being read while Events are wrong.
    memory.set("sheet", "Payments", 4, 1, "ftp://x");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(status_line(&memory).starts_with("Error: Payments row 5"));

    // Clearing the secret makes another.
    memory.set("sheet", "Payments", 4, 1, "https://hooks.example/stor");
    memory.set("sheet", "Payments", 5, 1, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    let renewed = payments()[5][1].clone();
    assert!(renewed.starts_with("whsec_") && renewed != own && renewed != secret);

    // A tab without the row gets it added.
    memory
        .sheets
        .lock()
        .unwrap()
        .get_mut("sheet")
        .unwrap()
        .iter_mut()
        .find(|t| t.title == "Payments")
        .unwrap()
        .rows
        .truncate(5);
    stortop::source::sync(&app, &shop).await.unwrap();
    let rows = payments();
    assert_eq!((rows.len(), rows[5][0].as_str()), (6, "EVENTS SECRET"));
    assert!(stortop::payroof::signature::decode_webhook_secret(&rows[5][1]).is_ok());
    assert!(!status_line(&memory).starts_with("Error"));

    // A secret that can't be written to the sheet signs nothing the seller can check: no
    // events begin.
    stortop::events::disable(&app, &shop).await.unwrap();
    memory.set("sheet", "Payments", 5, 1, "");
    memory.read_only.lock().unwrap().push("sheet".into());
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(kept().await, (None, None));
    memory.read_only.lock().unwrap().clear();
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(kept().await.0.is_some());

    // Clearing EVENTS ends them, and what waited is given up on.
    direct_order(&app, &shop, "ord_1", GUIDES).await;
    set_status(&app, &shop, "ord_1", "delivered").await;
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM event_outbox WHERE failed_at IS NULL"
        )
        .await,
        1
    );
    memory.set("sheet", "Payments", 4, 1, "");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(kept().await, (None, None));
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM event_outbox WHERE failed_at IS NULL"
        )
        .await,
        0
    );
    direct_order(&app, &shop, "ord_2", GUIDES).await;
    set_status(&app, &shop, "ord_2", "delivered").await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 1);
}

#[tokio::test]
async fn an_event_is_retried_with_growing_delays_and_given_up_on_after_a_day() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let endpoint = Receiver::new(500).await;
    let shop = direct_store(&app, "shop", Some(&endpoint.url)).await;
    direct_order(&app, &shop, "ord_1", GUIDES).await;
    set_status(&app, &shop, "ord_1", "delivered").await;
    let state = || async {
        sqlx::query_as::<_, (i64, Option<i64>, i64, Option<i64>)>(
            "SELECT attempts,last_status,(SELECT events_after FROM stores WHERE id='shop'),failed_at
             FROM event_outbox",
        )
        .fetch_one(&app.db)
        .await
        .unwrap()
    };
    let now = stortop::time::now();
    // Each failure waits longer: 20 s, 40 s, 80 s ... each with up to a quarter more.
    for (n, base) in [(1, 20), (2, 40), (3, 80), (4, 160)] {
        stortop::events::tick(&app).await.unwrap();
        let (attempts, status, next, failed) = state().await;
        assert_eq!((attempts, status, failed), (n, Some(500), None));
        let wait = next - stortop::time::now();
        assert!(
            (base - 1..=base + base / 4 + 1).contains(&wait),
            "{wait} after {n}"
        );
        assert_eq!(endpoint.hits(), n as usize);
        // Not again before its time.
        stortop::events::tick(&app).await.unwrap();
        assert_eq!(endpoint.hits(), n as usize);
        sqlx::query("UPDATE stores SET events_after=0")
            .execute(&app.db)
            .await
            .unwrap();
    }
    // Every attempt carried the same event, the same body and a fresh signature.
    let ids: std::collections::HashSet<String> = endpoint
        .hits
        .lock()
        .unwrap()
        .iter()
        .map(|h| h.headers["stor-event-id"].to_str().unwrap().to_string())
        .collect();
    let bodies: std::collections::HashSet<String> = endpoint
        .hits
        .lock()
        .unwrap()
        .iter()
        .map(|h| h.body.clone())
        .collect();
    assert_eq!((ids.len(), bodies.len()), (1, 1));
    // Redirects are not followed and a 3xx is not an acceptance.
    endpoint.answer(302);
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(state().await.1, Some(302));
    // The endpoint recovers: delivered, and gone from the queue.
    endpoint.answer(204);
    sqlx::query("UPDATE stores SET events_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);
    let hits = endpoint.hits();

    // One that is still failing a day on is marked failed and not tried again.
    direct_order(&app, &shop, "ord_2", GUIDES).await;
    set_status(&app, &shop, "ord_2", "late_payment").await;
    endpoint.answer(503);
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), hits + 1);
    sqlx::query("UPDATE stores SET events_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE event_outbox SET created_at=?")
        .bind(now - 86_400)
        .execute(&app.db)
        .await
        .unwrap();
    stortop::events::tick(&app).await.unwrap();
    let (_, status, _, failed) = state().await;
    assert!(failed.is_some());
    assert_eq!(status, Some(503));
    assert_eq!(endpoint.hits(), hits + 1, "given up on without another try");
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), hits + 1);
    assert_eq!(endpoint.body(hits)["type"], "order.late_payment");
    // Failed events are kept to look at, for a while.
    sqlx::query("UPDATE event_outbox SET failed_at=?")
        .bind(now - 31 * 86_400)
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(stortop::events::prune(&app).await.unwrap(), 1);
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);
}

#[tokio::test]
async fn one_stores_endpoint_failing_stops_only_its_own_events() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let (down, up) = (Receiver::new(500).await, Receiver::new(200).await);
    let first = direct_store(&app, "first", Some(&down.url)).await;
    let second = direct_store(&app, "second", Some(&up.url)).await;
    let unset = direct_store(&app, "unset", None).await;
    for store in [&first, &second, &unset] {
        for order in ["ord_1", "ord_2"] {
            direct_order(&app, store, order, GUIDES).await;
            set_status(&app, store, order, "delivered").await;
        }
    }
    // A store without a URL queued nothing.
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 4);
    stortop::events::tick(&app).await.unwrap();
    // The failing endpoint is tried once and its turn ends. The other store gets both.
    assert_eq!((down.hits(), up.hits()), (1, 2));
    assert_eq!(down.body(0)["store"], "first");
    assert_eq!(up.body(0)["store"], "second");
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT store_id FROM event_outbox")
            .fetch_all(&app.db)
            .await
            .unwrap(),
        ["first", "first"]
    );
    // Each store is signed with its own secret, and the payload is its own.
    assert_eq!(up.body(1)["order"]["id"], "ord_2");
    assert_eq!(up.body(0)["order"]["payment"]["amount"], "2.5");

    // An event that can't be read is marked failed and blocks no one behind it.
    down.answer(200);
    sqlx::query("UPDATE stores SET events_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO orders(store_id,id,customer_hash,connection_id,reference,status,chain,asset,expected_amount,items_json,delivery_ciphertext,created_at,expires_at) VALUES('first','ord_bad',?,'conn','ord_bad','awaiting_payment','eip155:1',?,'1','not json','unused',0,?)")
        .bind(stortop::crypto::hash("customer"))
        .bind(USDC)
        .bind(stortop::time::now() + 600)
        .execute(&app.db)
        .await
        .unwrap();
    set_status(&app, &first, "ord_bad", "delivered").await;
    sqlx::query("UPDATE event_outbox SET created_at=created_at-1 WHERE order_id!='ord_bad'")
        .execute(&app.db)
        .await
        .unwrap();
    let before = down.hits();
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(down.hits(), before + 2, "the two readable events went out");
    let rows: Vec<(String, Option<i64>)> =
        sqlx::query_as("SELECT order_id,failed_at FROM event_outbox")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "ord_bad");
    assert!(rows[0].1.is_some());
    // So is one whose store's secret can't be opened.
    direct_order(&app, &first, "ord_3", GUIDES).await;
    sqlx::query("UPDATE stores SET events_secret_ciphertext='corrupt' WHERE id='first'")
        .execute(&app.db)
        .await
        .unwrap();
    set_status(&app, &first, "ord_3", "delivered").await;
    let before = down.hits();
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(down.hits(), before);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM event_outbox WHERE failed_at IS NOT NULL"
        )
        .await,
        2
    );
}

#[tokio::test]
async fn events_never_reach_a_private_address_outside_development() {
    let (api, _) = payment_server().await;
    let (app, _) = stor_in(&api, false).await;
    let endpoint = Receiver::new(200).await;
    let port = endpoint
        .url
        .rsplit(':')
        .next()
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let urls = [
        // The machine itself, by address and by name that resolves to it.
        endpoint.url.clone(),
        format!("https://127.0.0.1:{port}/stor"),
        "https://127.0.0.1/stor".to_string(),
        "https://localhost/stor".to_string(),
        "https://10.1.2.3/stor".to_string(),
        "https://169.254.169.254/latest".to_string(),
        "https://[::1]/stor".to_string(),
    ];
    for (n, url) in urls.iter().enumerate() {
        let shop = direct_store(&app, &format!("shop{n}"), Some(url)).await;
        direct_order(&app, &shop, "ord_1", GUIDES).await;
        set_status(&app, &shop, "ord_1", "delivered").await;
    }
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(endpoint.hits(), 0, "nothing was sent");
    // Each was tried, refused, and will be tried again (a name can start to resolve elsewhere).
    let tries: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT attempts,last_status FROM event_outbox ORDER BY seq")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(tries, vec![(1, None); urls.len()]);
    // The same address is reachable in development, on any port, over HTTP.
    let (dev, _) = stor(&api).await;
    let shop = direct_store(&dev, "shop", Some(&endpoint.url)).await;
    direct_order(&dev, &shop, "ord_1", GUIDES).await;
    set_status(&dev, &shop, "ord_1", "delivered").await;
    stortop::events::tick(&dev).await.unwrap();
    assert_eq!(endpoint.hits(), 1);
}

#[tokio::test]
async fn with_a_relay_events_go_only_through_it() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let (endpoint, relay) = (Receiver::new(200).await, Receiver::new(500).await);
    let shop = direct_store(&app, "shop", Some(&endpoint.url)).await;
    direct_order(&app, &shop, "ord_1", GUIDES).await;
    let app = StorState::new(
        app.config.clone(),
        app.db.clone(),
        Zeroizing::new([7; 32]),
        Zeroizing::new("test".into()),
        reqwest::Client::new(),
        Some(stortop::events::relay::Relay::new(&relay.url, &[9; 32]).unwrap()),
        app.sources.clone(),
    );
    set_status(&app, &shop, "ord_1", "delivered").await;
    let waiting = async || -> Option<(i64, Option<i64>)> {
        sqlx::query_as("SELECT attempts,last_status FROM event_outbox")
            .fetch_optional(&app.db)
            .await
            .unwrap()
    };

    // The relay itself fails: its status is not the endpoint's, and the event waits.
    stortop::events::tick(&app).await.unwrap();
    assert_eq!((relay.hits(), endpoint.hits()), (1, 0));
    assert_eq!(waiting().await, Some((1, None)));
    {
        let hits = relay.hits.lock().unwrap();
        let token = format!("Bearer {}", "09".repeat(32));
        assert_eq!(hits[0].headers["authorization"], token.as_str());
    }
    // What it is asked to send is the signed event, to the endpoint.
    let envelope = relay.body(0);
    assert_eq!(envelope["url"], endpoint.url.as_str());
    let headers = &envelope["headers"];
    let body = envelope["body"].as_str().unwrap();
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(
        headers["stor-signature"],
        stortop::payroof::signature::sign_webhook(
            &[5; 32],
            headers["stor-timestamp"].as_str().unwrap().parse().unwrap(),
            body.as_bytes(),
        )
    );
    let event: Value = serde_json::from_str(body).unwrap();
    assert_eq!(event["type"], "order.paid");
    assert_eq!(headers["stor-event-id"], event["id"]);

    // The relay answers with what the endpoint said: a refusal is kept, a 2xx is final.
    for (answer, left) in [
        (json!({"status":404}), Some((2, Some(404)))),
        (json!({"status":null}), Some((3, None))),
        (json!({"status":204}), None),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Router::new().fallback(move || async move { Json(answer) });
        tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let app = StorState::new(
            app.config.clone(),
            app.db.clone(),
            Zeroizing::new([7; 32]),
            Zeroizing::new("test".into()),
            reqwest::Client::new(),
            Some(stortop::events::relay::Relay::new(&url, &[9; 32]).unwrap()),
            app.sources.clone(),
        );
        sqlx::query("UPDATE stores SET events_after=0")
            .execute(&app.db)
            .await
            .unwrap();
        stortop::events::tick(&app).await.unwrap();
        assert_eq!(waiting().await, left);
    }
    assert_eq!(endpoint.hits(), 0, "never directly");
}

#[tokio::test]
async fn a_failing_endpoint_with_a_long_queue_costs_one_attempt_a_backoff_and_starves_no_one() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let (down, up) = (Receiver::new(500).await, Receiver::new(200).await);
    let big = direct_store(&app, "big", Some(&down.url)).await;
    let small = direct_store(&app, "small", Some(&up.url)).await;
    for n in 0..40 {
        let order = format!("ord_{n}");
        direct_order(&app, &big, &order, GUIDES).await;
        set_status(&app, &big, &order, "delivered").await;
    }
    direct_order(&app, &small, "ord_1", GUIDES).await;
    set_status(&app, &small, "ord_1", "delivered").await;
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 41);
    // Many ticks: the other store is served at once, the failing one is tried once and
    // then left alone, whatever it has waiting.
    for _ in 0..5 {
        stortop::events::tick(&app).await.unwrap();
    }
    assert_eq!((down.hits(), up.hits()), (1, 1));
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM event_outbox WHERE store_id='big'"
        )
        .await,
        40
    );
    // Once it recovers, its queue drains in order, a few a tick.
    down.answer(200);
    sqlx::query("UPDATE stores SET events_after=0")
        .execute(&app.db)
        .await
        .unwrap();
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(down.hits(), 1 + 10);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM event_outbox WHERE store_id='big'"
        )
        .await,
        30
    );
    for _ in 0..3 {
        stortop::events::tick(&app).await.unwrap();
    }
    assert_eq!(count(&app, "SELECT COUNT(*) FROM event_outbox").await, 0);
    assert_eq!(down.body(1)["order"]["id"], "ord_0", "oldest first");
}

#[tokio::test]
async fn an_event_names_who_paid_when_the_payment_server_said() {
    let (api, _) = payment_server().await;
    let (app, _) = stor(&api).await;
    let endpoint = Receiver::new(200).await;
    let shop = direct_store(&app, "shop", Some(&endpoint.url)).await;
    direct_order(&app, &shop, "ord_1", GUIDES).await;
    for (transfer, payer, confirmed) in [
        ("t1", Some("0xfeed"), 1),
        ("t2", Some("0xfeed"), 1),
        ("t3", Some("0xbeef"), 1),
        ("t4", Some("0xseen"), 0),
        ("t5", None, 1),
    ] {
        sqlx::query("INSERT INTO payments(store_id,order_id,transfer,amount,payer,confirmed,block_time) VALUES('shop','ord_1',?,'1',?,?,0)")
            .bind(transfer)
            .bind(payer)
            .bind(confirmed)
            .execute(&app.db)
            .await
            .unwrap();
    }
    set_status(&app, &shop, "ord_1", "delivered").await;
    stortop::events::tick(&app).await.unwrap();
    assert_eq!(
        endpoint.body(0)["order"]["payment"]["payers"],
        json!(["0xfeed", "0xbeef"])
    );
}

#[tokio::test]
async fn a_full_payment_server_tells_the_buyer_and_the_seller_and_keeps_the_bag_and_stock() {
    let (api, calls) = payment_server().await;
    let (app, memory) = stor(&api).await;
    memory.add("sheet", vec![]);
    let payments = json!({"url": api, "key": "prf_key"});
    let (status, body) = create(
        &app,
        json!({"subdomain":"shop","source":"mem:sheet","payments":payments}),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let shop = store(&app, "shop").await;
    memory.set("sheet", "Tokens", 2, 4, "3000");
    let products: &[&[&str]] = &[&[
        "one", "One", "", "5 USDC", "1", "", "", "", "", "", "Secret",
    ]];
    memory.products(products);
    memory.posts(&[]);
    stortop::source::sync(&app, &shop).await.unwrap();
    let buyer = Buyer::visit(&app, "shop").await;
    buyer
        .send(&app, "PUT", "/v1/cart/one", Some(json!({"quantity": 1})))
        .await;
    calls.lock().unwrap().push("full".into());
    let (status, refused) = buyer.checkout(&app, &shop).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("orders_unavailable"))
    );
    assert_eq!(available(&app, "one").await, 1);
    let (_, bag) = buyer.send(&app, "GET", "/v1/cart", None).await;
    assert_eq!(bag["items"].as_array().unwrap().len(), 1);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Live · 1 product · not taking new orders: the payment server is low on disk space"
    );
    // Once it takes orders again, the next one clears the line.
    calls.lock().unwrap().retain(|c| c != "full");
    let (status, order) = buyer.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 1 product");
}

/// Sets one cell of the products' tab by its column, as the merchant would.
fn cell(memory: &Memory, row: usize, column: &str, value: &str) {
    let at = PRODUCT_HEADER.iter().position(|c| *c == column).unwrap();
    memory.set("sheet", "Products", row, at, value);
}
/// The Orders rows whose Status is `status`: SKU, amount and transaction.
fn orders_as(memory: &Memory, status: &str) -> Vec<[String; 3]> {
    memory.tab("sheet", "Orders").rows[1..]
        .iter()
        .filter(|r| r[8] == status)
        .map(|r| [r[2].clone(), r[5].clone(), r[9].clone()])
        .collect()
}

/// Many small payments to one address: each order is found by its exact amount, and what
/// fits none credits nobody.
#[tokio::test]
async fn a_products_orders_share_its_address_and_are_told_apart_by_their_amount() {
    let products: &[&[&str]] = &[
        &[
            "tip", "Tip", "", "0.1 USDC", "", "", "", "", "", "", "Thanks",
        ],
        &["pin", "Pin", "", "0.1 USDC", "", "", "", "", "", "", "Pin"],
        &["cup", "Cup", "", "0.1 USDC", "", "", "", "", "", "", "Cup"],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    cell(&memory, 3, "Address", "order");
    stortop::source::sync(&app, &shop).await.unwrap();
    let (ann, bob) = (
        Buyer::visit(&app, "shop").await,
        Buyer::visit(&app, "shop").await,
    );
    let first = buy(&app, &shop, &ann, "tip").await;
    let second = buy(&app, &shop, &bob, "tip").await;
    assert_eq!(first["address"], second["address"]);
    assert_eq!(
        (&first["amount"], &second["amount"], &first["exact"]),
        (&json!("100000"), &json!("100001"), &json!(true))
    );
    // The second pays first, and only the second is delivered.
    confirm(&app, &shop, &second).await;
    assert_eq!(order_view(&app, &bob, &second).await["status"], "delivered");
    let waiting = order_view(&app, &ann, &first).await;
    assert_eq!(
        (&waiting["status"], &waiting["paid"]),
        (&json!("awaiting_payment"), &json!("0"))
    );
    // An amount nobody asked for, and the paid one again, are nobody's: the seller is told
    // of each once it confirms, and not twice.
    sqlx::query("UPDATE stores SET events_url='https://x.example',events_secret_ciphertext='x'")
        .execute(&app.db)
        .await
        .unwrap();
    let odd = json!("99999");
    for (event, name) in [("seen", "x"), ("confirmed", "y"), ("confirmed", "y")] {
        report(&app, &shop, &first, (event, USDC, &odd), name).await;
    }
    let again = ("confirmed", USDC, &second["amount"]);
    report(&app, &shop, &second, again, "z").await;
    assert_eq!(
        order_view(&app, &ann, &first).await["status"],
        "awaiting_payment"
    );
    for _ in 0..2 {
        stortop::source::orders::tick(&app).await.unwrap();
    }
    let unclaimed = orders_as(&memory, "unclaimed payment");
    assert_eq!(
        unclaimed
            .iter()
            .map(|r| (r[0].as_str(), r[1].as_str()))
            .collect::<Vec<_>>(),
        [("tip", "0.099999"), ("tip", "0.100001")]
    );
    let told: Vec<(String, String)> = sqlx::query_as(
        "SELECT id,transfer FROM event_outbox WHERE type='payment.unclaimed' ORDER BY seq",
    )
    .fetch_all(&app.db)
    .await
    .unwrap();
    assert_eq!(told.len(), 2);
    let (id, transfer) = &told[0];
    let body = stortop::events::payload(
        &app,
        &shop,
        "shop",
        (id, "payment.unclaimed", 0),
        "",
        transfer,
    )
    .await
    .unwrap();
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (&body["payment"]["sku"], &body["payment"]["amount"]),
        (&json!("tip"), &json!("0.099999"))
    );
    confirm(&app, &shop, &first).await;
    assert_eq!(order_view(&app, &ann, &first).await["status"], "delivered");

    // Another product has another address, and one that asks for it an address an order.
    let pin = buy(&app, &shop, &ann, "pin").await;
    assert_ne!(pin["address"], first["address"]);
    let (cup, other) = (
        buy(&app, &shop, &ann, "cup").await,
        buy(&app, &shop, &bob, "cup").await,
    );
    assert_ne!(cup["address"], other["address"]);
    assert_eq!(
        (&cup["amount"], &other["amount"], &cup["exact"]),
        (&json!("100000"), &json!("100000"), &json!(false))
    );
    // Several products paid together go to the store's own address.
    for sku in ["tip", "pin"] {
        let path = format!("/v1/cart/{sku}");
        ann.send(&app, "PUT", &path, Some(json!({"quantity": 1})))
            .await;
    }
    let (status, both) = ann.checkout(&app, &shop).await;
    assert_eq!(
        (status, &both["amount"]),
        (StatusCode::OK, &json!("200000"))
    );
    let references: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT reference FROM orders WHERE shared=1 ORDER BY 1")
            .fetch_all(&app.db)
            .await
            .unwrap();
    assert_eq!(references, ["shop", "shop.pin", "shop.tip"]);
    // The whole store may ask for an address an order.
    memory.set("sheet", "Payments", 3, 1, "order");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(buy(&app, &shop, &bob, "tip").await["exact"], false);
}

/// The seats of a hall: one map for two evenings, each with its own prices and sales.
#[tokio::test]
async fn places_are_chosen_on_a_map_that_products_share() {
    let products: &[&[&str]] = &[
        &[
            "mon",
            "Monday",
            "",
            "VIP: 50 USDC\nSeat: 20 USDC",
            "",
            "",
            "",
            "",
            "Name",
            "",
            "See you",
        ],
        &[
            "tue",
            "Tuesday",
            "",
            "Seat: 10 USDC\nVIP: 10 USDC",
            "",
            "",
            "",
            "",
            "",
            "",
            "See you",
        ],
        &[
            "ad", "Ads", "", "", "", "1 month", "", "", "", "", "Send it",
        ],
        &[
            "app",
            "App",
            "",
            "One: 5 USDC\nTeam: 9 USDC",
            "",
            "lifetime",
            "",
            "",
            "",
            "",
            "Link",
        ],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    {
        let mut sheets = memory.sheets.lock().unwrap();
        for (id, title, rows) in [
            (
                70,
                "Room",
                vec![
                    vec!["", "STAGE"],
                    vec!["A", "VIP", "VIP"],
                    vec!["B", "Seat", "Seat", "Seat"],
                ],
            ),
            (
                71,
                "Page",
                vec![
                    vec!["Menu"],
                    vec!["Hero | 90 USDC | Top"],
                    vec!["Side | 30 USDC"],
                ],
            ),
        ] {
            let rows = rows
                .into_iter()
                .map(|r| r.into_iter().map(String::from).collect())
                .collect();
            sheets.get_mut("sheet").unwrap().push(Tab {
                title: title.into(),
                ..Tab::of(id, rows)
            });
        }
    }
    for (row, map) in [(1, "room"), (2, "Room"), (3, "Page")] {
        cell(&memory, row, "Map", map);
    }
    cell(&memory, 1, "Date", "2027-01-04 19:30");
    cell(&memory, 1, "Details", "Where: Main hall\nDoors: 18:00");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 4 products");

    let ann = Buyer::visit(&app, "shop").await;
    let catalog = async || ann.send(&app, "GET", "/v1/catalog", None).await.1;
    let seen = catalog().await;
    let monday = &seen["products"][0];
    assert_eq!(
        (&monday["choice"], &monday["price"], &monday["price_from"]),
        (&json!("map"), &json!("20 USDC"), &json!(true))
    );
    assert_eq!(
        (&monday["available"], &monday["choices"], &monday["date"]),
        (&json!(5), &json!(5), &json!("2027-01-04T19:30"))
    );
    assert_eq!(
        monday["details"][1],
        json!({"name": "Doors", "value": "18:00"})
    );
    // Places that cost the same have no lowest price.
    assert_eq!(seen["products"][1]["price_from"], false);
    let (status, map) = ann.send(&app, "GET", "/v1/products/mon/map", None).await;
    assert_eq!(status, StatusCode::OK, "{map}");
    assert_eq!((&map["rows"], &map["columns"]), (&json!(3), &json!(4)));
    assert_eq!(map["tiers"][0]["name"], "VIP");
    assert_eq!(map["places"][0]["sku"], "mon~A1");
    assert_eq!(map["places"][0]["tier"], "VIP");
    let (status, _) = ann.send(&app, "GET", "/v1/products/app/map", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The product itself is not for sale, two seats go in the bag at once, or neither.
    let put = json!({"quantity": 1});
    let (status, refused) = ann.send(&app, "PUT", "/v1/cart/mon", Some(put)).await;
    assert_eq!(
        (status, &refused["error"]),
        (StatusCode::BAD_REQUEST, &json!("choice_required"))
    );
    let seats = |skus: &[&str]| json!({"skus": skus, "answers": ["Ann"]});
    let (status, _) = ann
        .send(&app, "POST", "/v1/cart", Some(seats(&["mon~A1", "mon~Z9"])))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, bag) = ann
        .send(&app, "POST", "/v1/cart", Some(seats(&["mon~A1", "mon~B2"])))
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["title"], "Monday · A1");
    assert_eq!(bag["items"][1]["answers"], json!(["Ann"]));
    let (status, order) = ann.checkout(&app, &shop).await;
    assert_eq!(
        (status, &order["amount"]),
        (StatusCode::OK, &json!("70000000"))
    );
    // Held from checkout on, for Monday only.
    let bob = Buyer::visit(&app, "shop").await;
    let one = json!({"skus": ["mon~A1"], "answers": ["Bob"]});
    let (status, taken) = bob.send(&app, "POST", "/v1/cart", Some(one)).await;
    assert_eq!(
        (status, &taken["error"]),
        (StatusCode::CONFLICT, &json!("inventory_unavailable"))
    );
    let one = json!({"skus": ["tue~A1"]});
    let (status, _) = bob.send(&app, "POST", "/v1/cart", Some(one)).await;
    assert_eq!(status, StatusCode::OK);
    confirm(&app, &shop, &order).await;
    let paid = order_view(&app, &ann, &order).await;
    assert_eq!(paid["delivery"], json!(["See you", "See you"]));
    // Moved in the sheet, a seat is still the one that was sold.
    memory.set("sheet", "Room", 1, 5, "VIP");
    stortop::source::sync(&app, &shop).await.unwrap();
    let (_, map) = ann.send(&app, "GET", "/v1/products/mon/map", None).await;
    let left: Vec<(&str, i64)> = map["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].as_str().unwrap(),
                p["available"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        left,
        [
            ("A1", 0),
            ("A2", 1),
            ("A3", 1),
            ("B1", 1),
            ("B2", 0),
            ("B3", 1)
        ]
    );
    let rows = memory.tab("sheet", "Products").rows;
    let at = |name: &str| PRODUCT_HEADER.iter().position(|c| *c == name).unwrap();
    assert_eq!(rows[1][at("Left")], "4");

    // An ad is held for its month, and the map says when it is free again.
    let ad = json!({"skus": ["ad~Hero"]});
    ann.send(&app, "POST", "/v1/cart", Some(ad)).await;
    let (_, order) = ann.checkout(&app, &shop).await;
    confirm(&app, &shop, &order).await;
    let (_, page) = bob.send(&app, "GET", "/v1/products/ad/map", None).await;
    assert_eq!(page["places"][0]["note"], "Top");
    assert_eq!(
        (
            &page["places"][0]["available"],
            &page["places"][1]["available"]
        ),
        (&json!(0), &json!(1))
    );
    assert!(unix(&page["places"][0]["free_at"]) > stortop::time::now() + 27 * 86400);
    // Whoever holds an option holds the product, for the app that asks.
    let team = json!({"skus": ["app~Team"]});
    ann.send(&app, "POST", "/v1/cart", Some(team)).await;
    let (_, order) = ann.checkout(&app, &shop).await;
    confirm(&app, &shop, &order).await;
    let key = order_view(&app, &ann, &order).await["access"]
        .as_str()
        .unwrap()
        .to_string();
    let held = check(&app, &key, "app").await;
    assert_eq!(
        (&held["active"], &held["options"]),
        (&json!(true), &json!(["app~Team"]))
    );
    assert_eq!(check(&app, &key, "app~One").await["active"], false);
    assert_eq!(catalog().await["products"][3]["options"][1]["name"], "Team");

    // A map that is gone or says nothing is the row's mistake, and what was live stays.
    memory.delete("Page");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Products row 4: Map: there is no tab called Page"
    );
    let (status, _) = bob.send(&app, "GET", "/v1/products/ad/map", None).await;
    assert_eq!(status, StatusCode::OK);
}

/// The options of a product give out the codes of its one pool.
#[tokio::test]
async fn options_draw_from_their_products_codes() {
    let products: &[&[&str]] = &[&[
        "key",
        "Key",
        "",
        "Basic: 5 USDC\nPro: 9 USDC",
        "",
        "",
        "",
        "",
        "",
        "",
        "How to use it",
    ]];
    let (app, memory, shop) = live(products, &[]).await;
    set_codes(
        &memory,
        &[
            &["K-1", "key", ""],
            &["K-2", "key", ""],
            &["K-3", "key", ""],
        ],
    );
    stortop::source::sync(&app, &shop).await.unwrap();
    let ann = Buyer::visit(&app, "shop").await;
    let left = async || {
        ann.send(&app, "GET", "/v1/catalog", None).await.1["products"][0]["available"].clone()
    };
    assert_eq!(left().await, 3);
    let both = json!({"skus": ["key~Basic", "key~Pro"]});
    ann.send(&app, "POST", "/v1/cart", Some(both)).await;
    let (status, order) = ann.checkout(&app, &shop).await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(left().await, 1);
    confirm(&app, &shop, &order).await;
    let paid = order_view(&app, &ann, &order).await;
    assert_eq!(paid["delivery"], json!(["K-1", "K-2"]));
    assert_eq!(left().await, 1);
    let more = json!({"quantity": 2});
    let (status, _) = ann.send(&app, "PUT", "/v1/cart/key~Pro", Some(more)).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// A row of a tab by the names of its columns.
fn named<'a>(header: &[&str], cells: &[(&str, &'a str)]) -> Vec<&'a str> {
    for (name, _) in cells {
        assert!(header.contains(name), "{name}");
    }
    header
        .iter()
        .map(|column| {
            cells
                .iter()
                .find(|(name, _)| name == column)
                .map_or("", |(_, cell)| cell)
        })
        .collect()
}
/// A store whose products and posts are given by column.
async fn live_named(
    products: &[&[(&str, &str)]],
    posts: &[&[(&str, &str)]],
) -> (App, Arc<Memory>, StoreId) {
    let (app, memory, shop) = live(&[], &[]).await;
    let rows = |header: &[&str], rows: &[&[(&str, &str)]]| {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|cells| named(header, cells).iter().map(|c| c.to_string()).collect())
            .collect();
        rows
    };
    for (title, header, filled) in [
        (
            "Products",
            PRODUCT_HEADER.as_slice(),
            rows(&PRODUCT_HEADER, products),
        ),
        ("Posts", POST_HEADER.as_slice(), rows(&POST_HEADER, posts)),
    ] {
        let filled: Vec<Vec<&str>> = filled
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        let filled: Vec<&[&str]> = filled.iter().map(Vec::as_slice).collect();
        memory.fill("sheet", title, header, &filled);
    }
    stortop::source::sync(&app, &shop).await.unwrap();
    (app, memory, shop)
}
const SECTION_HEADER: [&str; 7] = [
    "Section",
    "Show",
    "Title",
    "View",
    "Icon",
    "Description",
    "Status",
];
/// The sections the storefront lists: slug, view, products and number of posts.
async fn pages(app: &App) -> Vec<(String, String, Vec<String>, i64)> {
    let (_, catalog, _) = call(app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    let sections = catalog["store"]["sections"].as_array().unwrap();
    sections
        .iter()
        .map(|s| {
            let products = s["products"].as_array().unwrap();
            (
                s["slug"].as_str().unwrap().to_string(),
                s["view"].as_str().unwrap().to_string(),
                products
                    .iter()
                    .map(|p| p.as_str().unwrap().to_string())
                    .collect(),
                s["posts"].as_i64().unwrap(),
            )
        })
        .collect()
}
fn page(
    slug: &str,
    view: &str,
    products: &[&str],
    posts: i64,
) -> (String, String, Vec<String>, i64) {
    let products = products.iter().map(|p| p.to_string()).collect();
    (slug.into(), view.into(), products, posts)
}

#[tokio::test]
async fn sections_are_the_merchants_or_made_of_what_is_sold() {
    let (app, memory, shop) = live_named(
        &[
            &[
                ("SKU", "mug"),
                ("Show", "true"),
                ("Title", "Mug"),
                ("Price", "5 USDC"),
                ("Section", "store"),
            ],
            &[
                ("SKU", "pro"),
                ("Show", "true"),
                ("Title", "Pro"),
                ("Price", "5 USDC"),
                ("Duration", "1 month"),
                ("Section", "store, news"),
            ],
            &[
                ("SKU", "show"),
                ("Show", "true"),
                ("Title", "Show"),
                ("Price", "5 USDC"),
                ("Type", "ticket"),
            ],
        ],
        &[
            &[
                ("ID", "b"),
                ("Publish", "2020-01-02"),
                ("Title", "Second"),
                ("Access", "pro"),
                ("Section", "learn"),
                ("Chapter", "One"),
                ("Teaser", "About it"),
                ("Preview", "https://a.example/cover.png"),
            ],
            &[
                ("ID", "a"),
                ("Publish", "2020-01-03"),
                ("Title", "First"),
                ("Body", "Secret words"),
                ("Section", "learn"),
                ("Chapter", "Two"),
            ],
            &[
                ("ID", "n"),
                ("Publish", "2020-01-01"),
                ("Title", "News"),
                ("Body", "Hello"),
            ],
        ],
    )
    .await;
    // The products name sections that aren't there yet: each says so, and nothing goes live.
    assert!(
        status_line(&memory).contains("store is not in the Sections tab"),
        "{}",
        status_line(&memory)
    );
    let sections = |rows: &[&[&str]]| memory.fill("sheet", "Sections", &SECTION_HEADER, rows);
    sections(&[
        &["store", "true", "Our store", "grid", "", "All of it"],
        &["news", "true", "News", "feed", "sun", ""],
        &["learn", "true", "Learn", "course", "", ""],
        &["empty", "true", "Empty", "list", "", ""],
        &["hidden", "false", "Hidden", "agenda", "", ""],
    ]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products · 3 posts");
    // What names no section is where its type is shown, else in the first that takes it. An
    // empty one isn't listed, and its row says why.
    assert_eq!(
        pages(&app).await,
        [
            page("store", "grid", &["mug", "pro", "show"], 0),
            page("news", "feed", &["pro"], 1),
            page("learn", "course", &[], 2),
        ]
    );
    let marks: Vec<String> = memory.tab("sheet", "Sections").rows[1..]
        .iter()
        .map(|r| r[6].clone())
        .collect();
    assert_eq!(marks[0], "Live · 3 products");
    assert_eq!(marks[1], "Live · 1 product · 1 post");
    assert!(marks[3].starts_with("Empty"), "{marks:?}");
    assert_eq!(marks[4], "Hidden");
    // The front page is the first, or the one Home names.
    let home = async || {
        let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
        catalog["store"]["home"].clone()
    };
    assert_eq!(home().await, "store");
    let at = memory
        .tab("sheet", "Store")
        .rows
        .iter()
        .position(|r| r[0] == "Home")
        .unwrap();
    memory.set("sheet", "Store", at, 1, "news");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(home().await, "news");
    memory.set("sheet", "Store", at, 1, "hidden");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(
        status_line(&memory).contains("Home is hidden"),
        "{}",
        status_line(&memory)
    );
    memory.set("sheet", "Store", at, 1, "");

    // A course is read in the order of the sheet; its outline says what is in each lesson
    // and nothing of what it says. The preview is for everyone.
    let (status, outline, _) =
        feed(&app, (Some(ANYONE), None), "?section=learn&outline=true").await;
    assert_eq!(status, StatusCode::OK, "{outline}");
    let posts = outline["posts"].as_array().unwrap();
    assert_eq!(
        (posts[0]["id"].as_str(), posts[1]["id"].as_str()),
        (Some("b"), Some("a"))
    );
    assert_eq!(
        (&posts[0]["locked"], &posts[0]["chapter"]),
        (&json!(true), &json!("One"))
    );
    assert_eq!(posts[0]["preview"][0]["url"], "https://a.example/cover.png");
    assert_eq!(posts[1]["words"], 2);
    assert!(!outline.to_string().contains("Secret"));
    let (_, newest, _) = feed(&app, (Some(ANYONE), None), "?section=learn").await;
    assert_eq!(newest["posts"][0]["id"], "a");
    assert_eq!(newest["posts"][0]["body"], "Secret words");
    let (_, other, _) = feed(&app, (Some(ANYONE), None), "?section=news").await;
    assert_eq!(titles(&other), ["News"]);
    let (status, _, _) = feed(&app, (Some(ANYONE), None), "?outline=true&limit=5").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A post goes nowhere in a section of products.
    memory.set("sheet", "Posts", 3, 10, "store");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(status_line(&memory).contains("Posts row 4: Section: store shows products"));
    memory.set("sheet", "Posts", 3, 10, "");
    // A mistake in the tab is said once, on its row, and the last good sections stay.
    memory.set("sheet", "Sections", 1, 3, "carousel");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(status_line(&memory).starts_with("Error: Sections row 2: View must be one of"));
    assert!(
        !status_line(&memory).contains("more)"),
        "{}",
        status_line(&memory)
    );
    assert_eq!(pages(&app).await.len(), 3);
    // Without the tab, each type of product has a page, and so do the posts.
    memory.delete("Sections");
    let section = PRODUCT_HEADER.iter().position(|c| *c == "Section").unwrap();
    for row in 1..=2 {
        memory.set("sheet", "Products", row, section, "");
    }
    for row in 1..=3 {
        memory.set("sheet", "Posts", row, 10, "");
    }
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products · 3 posts");
    assert_eq!(
        pages(&app).await,
        [
            page("goods", "grid", &["mug"], 0),
            page("membership", "plans", &["pro"], 0),
            page("events", "agenda", &["show"], 0),
            page("posts", "feed", &["pro"], 3),
        ]
    );
}

#[tokio::test]
async fn a_time_is_booked_once_and_not_after_it_has_come() {
    let (app, memory, shop) = live_named(
        &[&[
            ("SKU", "room"),
            ("Show", "true"),
            ("Title", "Room"),
            ("Type", "booking"),
            ("Price", "2.5 USDC"),
            ("Hours", "Daily: 00:00-24:00\nLength: 1 hour\nAhead: 3 days"),
            ("Delivery", "The key is under the mat"),
        ]],
        &[],
    )
    .await;
    assert_eq!(status_line(&memory), "Live · 1 product");
    let buyer = Buyer::visit(&app, "shop").await;
    assert_eq!(buyer.product(&app, "room").await["choice"], "hours");
    let (_, map) = buyer.send(&app, "GET", "/v1/products/room/map", None).await;
    assert_eq!((&map["minutes"], &map["zone"]), (&json!(60), &json!("UTC")));
    let places = map["places"].as_array().unwrap();
    assert!((47..=72).contains(&places.len()), "{}", places.len());
    let (first, second) = (
        places[5]["sku"].as_str().unwrap(),
        places[6]["sku"].as_str().unwrap(),
    );
    let (status, bag) = buyer
        .send(
            &app,
            "POST",
            "/v1/cart",
            Some(json!({"skus": [first, second]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    let (status, order) = buyer.checkout(&app, &shop).await;
    assert_eq!(
        (status, &order["amount"]),
        (StatusCode::OK, &json!("5000000")),
        "{order}"
    );
    confirm(&app, &shop, &order).await;
    // Sold, it stays sold whatever the sheet says, for everyone else.
    stortop::source::sync(&app, &shop).await.unwrap();
    let other = Buyer::visit(&app, "shop").await;
    let put = |sku: String| {
        let (app, other) = (&app, &other);
        async move {
            other
                .send(app, "POST", "/v1/cart", Some(json!({"skus": [sku]})))
                .await
        }
    };
    let (status, error) = put(first.to_string()).await;
    assert_eq!(
        (status, &error["error"]),
        (StatusCode::CONFLICT, &json!("inventory_unavailable"))
    );
    // One that has come is neither shown nor sold, even before the sheet is read again.
    let third = places[7]["sku"].as_str().unwrap().to_string();
    sqlx::query("UPDATE products SET sale_until=? WHERE sku=?")
        .bind(stortop::time::now() - 1)
        .bind(&third)
        .execute(&app.db)
        .await
        .unwrap();
    let (_, map) = other.send(&app, "GET", "/v1/products/room/map", None).await;
    assert!(
        map["places"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["sku"] != third.as_str())
    );
    let (status, error) = put(third.clone()).await;
    assert_eq!(
        (status, &error["error"]),
        (StatusCode::CONFLICT, &json!("not_on_sale"))
    );
    // Long past and never bought, it is forgotten. One that was bought is a record.
    sqlx::query("UPDATE products SET active=0,sale_until=1 WHERE sku IN (?,?)")
        .bind(&third)
        .bind(first)
        .execute(&app.db)
        .await
        .unwrap();
    stortop::retention::tick(&app).await.unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT sku FROM products WHERE sale_until=1")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(left, [first]);
}

#[tokio::test]
async fn a_campaign_counts_what_is_paid_and_ends_in_view() {
    let (app, memory, shop) = live_named(
        &[&[
            ("SKU", "film"),
            ("Show", "true"),
            ("Title", "Film"),
            ("Type", "campaign"),
            ("Price", "Credit: 10 USDC\nAny amount: 0.5 USDC"),
            ("Goal", "2000 USDC"),
            ("Delivery", "Thank you"),
        ]],
        &[],
    )
    .await;
    assert_eq!(status_line(&memory), "Live · 1 product");
    let buyer = Buyer::visit(&app, "shop").await;
    let campaign = async || buyer.product(&app, "film").await["campaign"].clone();
    assert_eq!(
        campaign().await,
        json!({"goal": "2000", "unit": "USDC", "raised": 0.0, "backers": 0})
    );
    // A gift is as large as one likes, and thanked for once.
    let give = async |sku: &str, quantity: u32| {
        buyer
            .send(
                &app,
                "PUT",
                &format!("/v1/cart/{sku}"),
                Some(json!({"quantity": quantity})),
            )
            .await
            .0
    };
    assert_eq!(
        give("film~Any-amount", 10_001).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(give("film~Any-amount", 301).await, StatusCode::OK);
    assert_eq!(give("film~Credit", 2).await, StatusCode::OK);
    let (status, order) = buyer.checkout(&app, &shop).await;
    assert_eq!(
        (status, &order["amount"]),
        (StatusCode::OK, &json!("170500000")),
        "{order}"
    );
    assert_eq!(campaign().await["raised"], 0.0);
    confirm(&app, &shop, &order).await;
    let order = order_view(&app, &buyer, &order).await;
    assert_eq!(order["delivery"], json!(["Thank you", "Thank you"]));
    assert_eq!(
        campaign().await,
        json!({"goal": "2000", "unit": "USDC", "raised": 170.5, "backers": 1})
    );
    // Over, it is still there to be seen, and takes nothing more.
    let until = PRODUCT_HEADER.iter().position(|c| *c == "Until").unwrap();
    memory.set("sheet", "Products", 1, until, "2020-01-01");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(buyer.product(&app, "film").await["on_sale"], false);
    assert_eq!(give("film~Credit", 1).await, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_files_of_a_product_open_for_its_buyers_while_they_hold_it() {
    const ZIP: &str = "1AbCdEfGhIjKlMnOpQrSt004";
    const DOC: &str = "1AbCdEfGhIjKlMnOpQrSt005";
    let files = format!("drive:{ZIP}\nhttps://a.example/app.dmg");
    let app_row =
        |sku: &'static str, duration: &'static str, files: &str| -> Vec<(&'static str, String)> {
            [
                ("SKU", sku),
                ("Show", "true"),
                ("Title", sku),
                ("Price", "1 USDC"),
                ("Duration", duration),
                ("Files", files),
                ("Section", "apps"),
            ]
            .map(|(name, cell)| (name, cell.to_string()))
            .to_vec()
        };
    let rows = [
        app_row("tool", "", &files),
        app_row("pro", "1 month", &files),
        app_row("doc", "", &format!("drive:{DOC}")),
    ];
    let rows: Vec<Vec<(&str, &str)>> = rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|(name, cell)| (*name, cell.as_str()))
                .collect()
        })
        .collect();
    let rows: Vec<&[(&str, &str)]> = rows.iter().map(Vec::as_slice).collect();
    let (app, memory, shop) = live_named(&rows, &[]).await;
    // Neither is shared yet, and a Google Doc has no file to give.
    assert!(
        status_line(&memory).contains("is not shared with Stor"),
        "{}",
        status_line(&memory)
    );
    memory.share(ZIP, "application/zip", "tool 1.0.zip", b"PK");
    memory.share(DOC, "application/vnd.google-apps.document", "Doc", b"");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert!(
        status_line(&memory).contains("It has no file to download"),
        "{}",
        status_line(&memory)
    );
    memory.set(
        "sheet",
        "Products",
        3,
        PRODUCT_HEADER.iter().position(|c| *c == "Files").unwrap(),
        "",
    );
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 3 products");
    // The catalog says nothing of them.
    let (_, catalog, _) = call(&app, "GET", SHOP, "/v1/catalog", None, &[]).await;
    assert!(!catalog.to_string().contains("app.dmg") && !catalog.to_string().contains("1.0.zip"));

    let buyer = Buyer::visit(&app, "shop").await;
    for sku in ["tool", "pro"] {
        let order = buy(&app, &shop, &buyer, sku).await;
        assert!(order["items"][0]["files"].is_null());
        confirm(&app, &shop, &order).await;
        let order = order_view(&app, &buyer, &order).await;
        let files = order["items"][0]["files"].as_array().unwrap().clone();
        assert_eq!(
            (&files[0]["type"], &files[0]["name"]),
            (&json!("file"), &json!("tool 1.0.zip"))
        );
        assert_eq!(
            files[1],
            json!({"type": "file", "url": "https://a.example/app.dmg"})
        );
        let (status, headers, body) = fetch(&app, SHOP, &media_path(&files[0]), &[]).await;
        assert_eq!(
            (status, body.as_slice()),
            (StatusCode::OK, b"PK".as_slice())
        );
        assert_eq!(
            headers["content-disposition"],
            "attachment; filename*=UTF-8''tool%201.0.zip"
        );
        if sku == "pro" {
            // Revoked in the sheet: the order is still theirs to see, its files are not.
            stortop::source::access::tick(&app).await.unwrap();
            let row = memory.tab("sheet", "Access").rows.len() - 1;
            memory.set("sheet", "Access", row, 5, "true");
            sqlx::query("UPDATE access_outbox SET appended_at=0")
                .execute(&app.db)
                .await
                .unwrap();
            stortop::source::sync(&app, &shop).await.unwrap();
            let order = order_view(&app, &buyer, &order).await;
            assert_eq!(order["status"], "delivered");
            assert!(order["items"][0]["files"].is_null(), "{order}");
        }
    }
}

/// Where an address leads: the page's status, and the address it sends on to.
async fn visit(app: &App, path: &str) -> (StatusCode, Option<String>) {
    let (status, headers, _) = fetch(app, SHOP, path, &[]).await;
    let to = headers
        .get("location")
        .map(|v| v.to_str().unwrap().to_string());
    (status, to)
}

#[tokio::test]
async fn every_address_is_the_merchants_and_one_left_behind_leads_on() {
    let (app, memory, shop) = live_named(
        &[
            &[
                ("SKU", "sku-1"),
                ("Show", "true"),
                ("Title", "Mug"),
                ("Price", "S: 5 USDC\nL: 6 USDC"),
                ("Section", "shop, blog"),
                ("Slug", "enamel-mug"),
            ],
            &[
                ("SKU", "club"),
                ("Show", "true"),
                ("Title", "Club"),
                ("Price", "5 USDC"),
                ("Duration", "1 month"),
                ("Section", "membership"),
            ],
        ],
        &[
            &[
                ("ID", "p1"),
                ("Publish", "2020-01-01"),
                ("Title", "Hello"),
                ("Body", "Hi"),
                ("Access", "club"),
                ("Section", "blog"),
                ("Slug", "hello"),
            ],
            &[
                ("Publish", "2020-01-02"),
                ("Title", "Made of its title"),
                ("Section", "blog"),
            ],
        ],
    )
    .await;
    assert_eq!(status_line(&memory), "Live · 2 products · 2 posts");
    let found = async |path: &str| {
        let (status, page, _) =
            call(&app, "GET", SHOP, &format!("/v1/pages{path}"), None, &[]).await;
        (status == StatusCode::OK).then(|| {
            (
                page["kind"].clone(),
                page["id"].clone(),
                page["path"].clone(),
            )
        })
    };
    let is = |kind: &str, id: &str, path: &str| Some((json!(kind), json!(id), json!(path)));
    // The section it names first and its Slug, else its SKU or the ID.
    let buyer = Buyer::visit(&app, "shop").await;
    assert_eq!(
        buyer.product(&app, "sku-1").await["path"],
        "/shop/enamel-mug"
    );
    assert_eq!(
        buyer.product(&app, "club").await["path"],
        "/membership/club"
    );
    assert_eq!(
        found("/shop/enamel-mug").await,
        is("product", "sku-1", "/shop/enamel-mug")
    );
    assert_eq!(found("/blog/hello").await, is("post", "p1", "/blog/hello"));
    let made = "/blog/made-of-its-title";
    assert_eq!(found(made).await, is("post", "made-of-its-title", made));
    // One address each: not by the SKU, nor in the other section it is in.
    for nowhere in [
        "/shop/sku-1",
        "/blog/enamel-mug",
        "/blog/p1",
        "/p/sku-1",
        "/post/p1",
    ] {
        assert_eq!(found(nowhere).await, None, "{nowhere}");
    }
    assert_eq!(
        visit(&app, "/shop/enamel-mug").await,
        (StatusCode::OK, None)
    );
    // Whatever shows an item says where it is: posts, what opens them, the bag, an order.
    let (_, posts, _) = feed(&app, (Some(ANYONE), None), "").await;
    assert_eq!(posts["posts"][1]["path"], "/blog/hello");
    assert_eq!(posts["posts"][1]["unlock"][0]["path"], "/membership/club");
    let order = buy(&app, &shop, &buyer, "sku-1~L").await;
    assert_eq!(order["items"][0]["path"], "/shop/enamel-mug");
    let (_, bag) = buyer
        .send(
            &app,
            "PUT",
            "/v1/cart/sku-1~S",
            Some(json!({"quantity": 1})),
        )
        .await;
    assert_eq!(bag["items"][0]["path"], "/shop/enamel-mug");

    // Renamed, then moved: every address it had leads to where it is now, in one step.
    let column = |header: &[&str], name: &str| header.iter().position(|c| *c == name).unwrap();
    let (slug, section) = (
        column(&PRODUCT_HEADER, "Slug"),
        column(&PRODUCT_HEADER, "Section"),
    );
    memory.set("sheet", "Products", 1, slug, "cup");
    stortop::source::sync(&app, &shop).await.unwrap();
    memory.set("sheet", "Products", 1, section, "advertise");
    stortop::source::sync(&app, &shop).await.unwrap();
    memory.set("sheet", "Posts", 1, column(&POST_HEADER, "Slug"), "welcome");
    stortop::source::sync(&app, &shop).await.unwrap();
    for (old, new) in [
        ("/shop/enamel-mug", "/advertise/cup"),
        ("/shop/cup", "/advertise/cup"),
        ("/blog/hello", "/blog/welcome"),
    ] {
        let to = (StatusCode::TEMPORARY_REDIRECT, Some(new.to_string()));
        assert_eq!(visit(&app, old).await, to, "{old}");
    }
    // An address left behind can be taken: what stands there now is what it shows.
    memory.set("sheet", "Products", 2, section, "shop");
    memory.set("sheet", "Products", 2, slug, "cup");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(visit(&app, "/shop/cup").await, (StatusCode::OK, None));
    assert_eq!(found("/shop/cup").await, is("product", "club", "/shop/cup"));
    // Two things can't stand at one address, a product and a post neither.
    memory.set("sheet", "Products", 1, section, "blog");
    memory.set("sheet", "Products", 1, slug, "welcome");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(
        status_line(&memory),
        "Error: Posts row 2: /blog/welcome is the address of Products row 2 already. Write another Slug"
    );
    // Neither is anything Stor's own, whatever it is asked.
    for path in ["/v1/nothing", "/media/nothing", "/stor/a%20b"] {
        assert_eq!(visit(&app, path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

const ETH: &str = "eip155:1/slip44:60";
/// Sends the buyer's order to another token, as its page does.
async fn pay_with(app: &App, buyer: &Buyer, order: &Value, asset: &str) -> (StatusCode, Value) {
    let path = format!("/v1/orders/{}/payment", order["id"].as_str().unwrap());
    buyer
        .send(app, "PUT", &path, Some(json!({"asset": asset})))
        .await
}
/// Until something is paid, an order is paid with whatever its buyer likes, and what is on
/// its way in the token they had picked before still pays it.
#[tokio::test]
async fn an_unpaid_order_changes_its_token_and_loses_no_payment() {
    let price = "10 USDC\n0.01 ETH";
    let products: &[&[&str]] = &[
        &["tea", "Tea", "", price, "9", "", "", "", "", "", "Enjoy"],
        &["cup", "Cup", "", "3 USDC", "", "", "", "", "", "", "Enjoy"],
    ];
    let (app, _, shop) = live(products, &[]).await;
    let (ann, bob) = (
        Buyer::visit(&app, "shop").await,
        Buyer::visit(&app, "shop").await,
    );
    let first = buy(&app, &shop, &ann, "tea").await;
    let options = |order: &Value| -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_string();
        order["payment_options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| (text(&o["asset"]), text(&o["amount"])))
            .collect()
    };
    assert_eq!(
        options(&first),
        [
            (USDC.to_string(), "10000000".to_string()),
            (ETH.into(), "10000000000000000".into())
        ]
    );
    let (status, moved) = pay_with(&app, &ann, &first, ETH).await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_eq!(
        (
            &moved["asset"],
            &moved["amount"],
            &moved["asset_display"]["symbol"]
        ),
        (&json!(ETH), &json!("10000000000000000"), &json!("ETH"))
    );
    // The same address, the same window, the same lines at their price in the new token.
    assert_eq!(moved["address"], first["address"]);
    assert_eq!(moved["expires_at"], first["expires_at"]);
    assert_eq!(moved["items"][0]["unit_amount"], "10000000000000000");
    assert_eq!(moved["items"][0]["amounts"], Value::Null);

    // Nobody else's order, no token it has no price in.
    assert_eq!(
        pay_with(&app, &bob, &first, ETH).await.0,
        StatusCode::NOT_FOUND
    );
    let (status, refused) = pay_with(&app, &ann, &first, "eip155:10/slip44:60").await;
    assert_eq!(
        (status, &refused["error"]),
        (StatusCode::BAD_REQUEST, &json!("unsupported_asset"))
    );
    // Both amounts are the order's: another at that address gets others, in either token.
    let second = buy(&app, &shop, &bob, "tea").await;
    assert_eq!(second["address"], first["address"]);
    assert_eq!(second["amount"], "10000001");
    let (_, second) = pay_with(&app, &bob, &second, ETH).await;
    assert_eq!(second["amount"], "10000100000000000");
    let (_, second) = pay_with(&app, &bob, &second, USDC).await;
    assert_eq!(second["amount"], "10000001");

    // Sent before the change of mind, heard of after it: it pays the order.
    report(&app, &shop, &moved, ("seen", USDC, &first["amount"]), "0").await;
    let seen = order_view(&app, &ann, &first).await;
    assert_eq!(
        (&seen["status"], &seen["asset"], &seen["amount"]),
        (&json!("seen"), &json!(USDC), &json!("10000000"))
    );
    assert_eq!(seen["payment_options"], json!([]));
    let (status, late) = pay_with(&app, &ann, &first, ETH).await;
    assert_eq!(
        (status, &late["error"]),
        (StatusCode::CONFLICT, &json!("payment_started"))
    );
    // Paid in the new token, a second payment in the other one is nobody's: the seller is told.
    let third = buy(&app, &shop, &ann, "tea").await;
    let (_, moved) = pay_with(&app, &ann, &third, ETH).await;
    report(
        &app,
        &shop,
        &moved,
        ("confirmed", ETH, &moved["amount"]),
        "0",
    )
    .await;
    assert_eq!(order_view(&app, &ann, &third).await["status"], "delivered");
    let twice = ("confirmed", USDC, &third["amount"]);
    report(&app, &shop, &moved, twice, "1").await;
    let unclaimed = "SELECT COUNT(*) FROM unclaimed_payments";
    assert_eq!(count(&app, unclaimed).await, 1);
    assert_eq!(order_view(&app, &ann, &third).await["asset"], ETH);
    // The other order is untouched by all of it, and a bag's line without ETH has no choice.
    assert_eq!(
        order_view(&app, &bob, &second).await["status"],
        "awaiting_payment"
    );
    let cup = buy(&app, &shop, &bob, "cup").await;
    assert_eq!(options(&cup).len(), 1);
}
/// An order with an address of its own takes parts. The first one settles its token.
#[tokio::test]
async fn an_order_with_its_own_address_keeps_the_token_of_its_first_payment() {
    let price = "10 USDC\n0.01 ETH";
    let products: &[&[&str]] = &[&["tea", "Tea", "", price, "", "", "", "", "", "", "Enjoy"]];
    let (app, memory, shop) = live(products, &[]).await;
    cell(&memory, 1, "Address", "order");
    stortop::source::sync(&app, &shop).await.unwrap();
    let ann = Buyer::visit(&app, "shop").await;
    let order = buy(&app, &shop, &ann, "tea").await;
    assert_eq!(order["exact"], false);
    let (_, moved) = pay_with(&app, &ann, &order, ETH).await;
    let part = json!("4000000");
    report(&app, &shop, &moved, ("confirmed", USDC, &part), "0").await;
    let seen = order_view(&app, &ann, &order).await;
    assert_eq!(
        (&seen["status"], &seen["asset"], &seen["remaining"]),
        (&json!("partial"), &json!(USDC), &json!("6000000"))
    );
    assert_eq!(
        pay_with(&app, &ann, &order, ETH).await.1["error"],
        "payment_started"
    );
    // What comes in the other token now is a stray payment.
    report(
        &app,
        &shop,
        &moved,
        ("confirmed", ETH, &moved["amount"]),
        "1",
    )
    .await;
    let seen = order_view(&app, &ann, &order).await;
    assert_eq!(
        (&seen["status"], seen["stray"].as_array().unwrap().len()),
        (&json!("partial"), 1)
    );
    report(
        &app,
        &shop,
        &moved,
        ("confirmed", USDC, &json!("6000000")),
        "2",
    )
    .await;
    assert_eq!(order_view(&app, &ann, &order).await["status"], "delivered");
}

/// A stadium is a few cells: a block of seats each, and a seat is kept only once someone has it.
#[tokio::test]
async fn a_stadium_is_sold_seat_by_seat_from_its_blocks() {
    let prices = "Lower: 40 USDC\nBox: 90 USDC";
    let products: &[&[&str]] = &[
        &[
            "cup",
            "Cup final",
            "",
            prices,
            "",
            "",
            "",
            "",
            "",
            "",
            "See you",
        ],
        &[
            "pass", "Season", "", prices, "", "1 year", "", "", "", "", "Hi",
        ],
    ];
    let (app, memory, shop) = live(products, &[]).await;
    let bowl = |blocks: [&str; 2]| {
        let rows = [
            ["Shape: oval", "", ""],
            [blocks[0], "PITCH", "Box | Box 1"],
            ["", "", blocks[1]],
        ];
        Tab {
            title: "Bowl".into(),
            ..Tab::of(70, rows.map(|r| r.map(String::from).to_vec()).to_vec())
        }
    };
    let draw = |blocks| {
        let mut sheets = memory.sheets.lock().unwrap();
        let tabs = sheets.get_mut("sheet").unwrap();
        tabs.retain(|t| t.title != "Bowl");
        tabs.push(bowl(blocks));
    };
    draw([
        "Lower | 101 | 30 rows of 20+20",
        "Lower | 102 | 10 rows of 8 | Shade",
    ]);
    cell(&memory, 1, "Map", "Bowl");
    cell(&memory, 2, "Map", "Bowl");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 2 products");
    let (ann, bob) = (
        Buyer::visit(&app, "shop").await,
        Buyer::visit(&app, "shop").await,
    );
    let product = async || {
        let seen = ann.send(&app, "GET", "/v1/catalog", None).await.1;
        let cup = &seen["products"][0];
        json!([
            cup["choice"],
            cup["choices"],
            cup["open_choices"],
            cup["available"]
        ])
    };
    assert_eq!(product().await, json!(["map", 1281, 1281, 1281]));
    let seen = ann.send(&app, "GET", "/v1/catalog", None).await.1;
    let cost = &seen["products"][0];
    assert_eq!(
        (&cost["price"], &cost["price_from"]),
        (&json!("40 USDC"), &json!(true))
    );
    let rows = "SELECT COUNT(*) FROM products WHERE block<>''";
    assert_eq!(count(&app, rows).await, 0);
    let (_, map) = ann.send(&app, "GET", "/v1/products/cup/map", None).await;
    assert_eq!(
        (&map["oval"], &map["rows"], &map["columns"]),
        (&json!(true), &json!(2), &json!(3))
    );
    assert_eq!(map["places"].as_array().unwrap().len(), 1);
    assert_eq!(
        map["blocks"][0],
        json!({"code":"101","name":"101","note":"","tier":"Lower","access":null,"rows":30,
               "groups":[20,20],"free":1200,"seats":"cup~101."})
    );
    assert_eq!(map["blocks"][1]["note"], "Shade");

    // Two seats at once. None that isn't there, and none twice.
    let seats = |skus: &[&str]| Some(json!({"skus": skus}));
    for gone in [
        "cup~101.31.1",
        "cup~101.1.41",
        "cup~103.1.1",
        "cup~101.01.1",
    ] {
        let (status, _) = ann.send(&app, "POST", "/v1/cart", seats(&[gone])).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
    }
    let two = ["cup~101.5.12", "cup~101.5.13"];
    let (status, bag) = ann.send(&app, "POST", "/v1/cart", seats(&two)).await;
    assert_eq!(status, StatusCode::OK, "{bag}");
    assert_eq!(bag["items"][0]["title"], "Cup final · 101, row 5, seat 12");
    let (_, order) = ann.checkout(&app, &shop).await;
    assert_eq!(order["amount"], "80000000");
    let (status, taken) = bob.send(&app, "POST", "/v1/cart", seats(&two[..1])).await;
    assert_eq!(
        (status, &taken["error"]),
        (StatusCode::CONFLICT, &json!("inventory_unavailable"))
    );
    confirm(&app, &shop, &order).await;
    assert_eq!(product().await, json!(["map", 1281, 1279, 1279]));
    let block = async |path: &str| bob.send(&app, "GET", path, None).await;
    let (_, known) = block("/v1/products/cup/map/101").await;
    let known: Vec<&Value> = known["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["sku"])
        .collect();
    assert_eq!(known, two);
    assert_eq!(
        block("/v1/products/cup/map").await.1["blocks"][0]["free"],
        1198
    );
    assert_eq!(
        block("/v1/products/pass/map").await.1["blocks"][0]["free"],
        1200
    );
    assert_eq!(
        block("/v1/products/cup/map/900").await.0,
        StatusCode::NOT_FOUND
    );

    // A seat held for a year is free again at its end, and is its holder's to renew.
    let year = ["pass~102.1.1"];
    ann.send(&app, "POST", "/v1/cart", seats(&year)).await;
    let (_, order) = ann.checkout(&app, &shop).await;
    confirm(&app, &shop, &order).await;
    let (_, theirs) = block("/v1/products/pass/map/102").await;
    assert!(unix(&theirs["seats"][0]["free_at"]) > stortop::time::now() + 360 * 86400);
    let (_, own) = ann
        .send(&app, "GET", "/v1/products/pass/map/102", None)
        .await;
    assert_eq!(own["seats"][0]["renewal"], true);

    // A seat only put in a bag is forgotten with the bag, a sold one never.
    bob.send(&app, "POST", "/v1/cart", seats(&["cup~102.2.2"]))
        .await;
    assert_eq!(count(&app, rows).await, 4);
    stortop::retention::tick(&app).await.unwrap();
    assert_eq!(count(&app, rows).await, 4);
    let (status, bag) = bob.send(&app, "DELETE", "/v1/cart", Some(json!({}))).await;
    assert_eq!((status, &bag["items"]), (StatusCode::OK, &json!([])));
    stortop::retention::tick(&app).await.unwrap();
    assert_eq!(count(&app, rows).await, 3);

    // Fewer rows, a new price: sold seats stay sold, one that is gone is no longer counted.
    draw(["Box | 101 | 5 rows of 20+20", "Lower | 102 | 10 rows of 8"]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(product().await, json!(["map", 281, 279, 279]));
    let (_, bag) = bob
        .send(&app, "POST", "/v1/cart", seats(&["cup~101.5.14"]))
        .await;
    assert_eq!(
        bag["items"][0]["payment_options"][0]["unit_amount"],
        "90000000"
    );
    draw([
        "Lower | 101 | 4 rows of 20+20",
        "Lower | 102 | 10 rows of 8",
    ]);
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(product().await, json!(["map", 241, 241, 241]));
    let (_, bag) = bob.send(&app, "GET", "/v1/cart", None).await;
    assert_eq!(bag["items"][0]["available"], 0);
    // A product no longer shown takes its seats out of every bag with it, and brings them back.
    let last = async || {
        let bag = bob.send(&app, "GET", "/v1/cart", None).await.1;
        bag["items"][1]["available"].clone()
    };
    bob.send(&app, "POST", "/v1/cart", seats(&["cup~102.3.3"]))
        .await;
    for (show, left) in [("FALSE", 0), ("TRUE", 1)] {
        cell(&memory, 1, "Show", show);
        stortop::source::sync(&app, &shop).await.unwrap();
        assert_eq!(last().await, left);
    }
    for (wrong, said) in [
        ("Lower | 200 rows of 5", "at most 99 rows"),
        ("Lower | 3 rows of 5", "needs a name"),
        ("Lower | 102 | 3 rows of 5", "both the block 102"),
    ] {
        draw([wrong, "Lower | 102 | 10 rows of 8"]);
        stortop::source::sync(&app, &shop).await.unwrap();
        assert!(
            status_line(&memory).contains(said),
            "{}",
            status_line(&memory)
        );
    }
}

/// A flat by the night: each night is sold once, by the day it begins.
#[tokio::test]
async fn nights_are_booked_by_their_day_of_arrival() {
    let products: &[&[&str]] = &[&["flat", "Flat", "", "80 USDC", "", "", "", "", "", "", "Key"]];
    let (app, memory, shop) = live(products, &[]).await;
    cell(
        &memory,
        1,
        "Hours",
        "Daily: 15:00-11:00\nLength: 1 night\nAhead: 10 days\nNotice: 1 day",
    );
    cell(&memory, 1, "Type", "booking");
    stortop::source::sync(&app, &shop).await.unwrap();
    assert_eq!(status_line(&memory), "Live · 1 product");
    let ann = Buyer::visit(&app, "shop").await;
    let (_, seen) = ann.send(&app, "GET", "/v1/catalog", None).await;
    assert_eq!(seen["products"][0]["choice"], "nights");
    let (_, map) = ann.send(&app, "GET", "/v1/products/flat/map", None).await;
    assert_eq!(map["nights"], json!({"from":"15:00","to":"11:00"}));
    let night = map["places"][2]["sku"].as_str().unwrap().to_string();
    assert_eq!(
        night,
        format!("flat~{}", map["places"][2]["name"].as_str().unwrap())
    );
    let order = buy(&app, &shop, &ann, &night).await;
    confirm(&app, &shop, &order).await;
    let (_, map) = ann.send(&app, "GET", "/v1/products/flat/map", None).await;
    let left = |n: usize| map["places"][n]["available"].as_i64().unwrap();
    assert_eq!((left(1), left(2), left(3)), (1, 0, 1));
}
