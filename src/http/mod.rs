//! The HTTP interface: routes, and the guard every request passes (limits, origin checks,
//! the customer cookie, body and time bounds, security headers).
pub mod access;
pub mod assets;
pub mod create;
pub mod error;
pub mod media;
pub mod posts;
pub mod storefront;
use crate::App;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{ConnectInfo, FromRequest, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post, put},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
/// How long a browser keeps the customer cookie: the longest browsers allow. What someone
/// bought opens by it, so it outlives the visit, and it comes along when they follow a link
/// to the store (`Lax`). It changes nothing by itself: every write is checked for its Origin.
const COOKIE_SECONDS: i64 = 400 * 86_400;
/// The client's address, as the trusted proxies report it.
#[derive(Clone)]
pub struct Client(pub String);
pub struct CheckedJson<T>(pub T);
impl<S, T> FromRequest<S> for CheckedJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = error::Error;
    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(v) = Json::<T>::from_request(req, state)
            .await
            .map_err(|_| error::Error::bad("invalid_json"))?;
        Ok(Self(v))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Purpose {
    purpose: String,
}
async fn challenge(
    State(app): State<App>,
    Query(q): Query<Purpose>,
    h: HeaderMap,
) -> error::Result<Json<altcha::Challenge>> {
    let purpose = if q.purpose == "store" {
        crate::stores::management_host(&app, &h)?;
        q.purpose
    } else if q.purpose == "checkout" {
        let store = crate::stores::from_host(&app, &h).await?;
        format!("checkout:{}", store.0)
    } else {
        return Err(error::Error::bad("invalid_purpose"));
    };
    Ok(Json(crate::altcha::challenge(&app.altcha_key, &purpose)?))
}
/// Any page of a store: one document, which shows the view its address names.
async fn storefront_page(
    State(app): State<App>,
    h: HeaderMap,
) -> error::Result<Html<&'static str>> {
    crate::stores::from_host(&app, &h).await?;
    Ok(Html(include_str!("../../web/storefront/index.html")))
}
/// The page of a section (`/{section}`).
async fn section_page(
    state: State<App>,
    Path(slug): Path<String>,
    h: HeaderMap,
) -> error::Result<Html<&'static str>> {
    if !crate::commerce::sections::valid_slug(&slug) {
        return Err(error::Error::not_found());
    }
    storefront_page(state, h).await
}
/// The page of one product or post (`/{section}/{slug}`). From an address it had before, its
/// visitor is sent on to where it is now.
async fn item_page(
    state: State<App>,
    Path((section, slug)): Path<(String, String)>,
    h: HeaderMap,
) -> error::Result<Response> {
    use crate::commerce::pages;
    if !pages::valid(&section, &slug) {
        return Err(error::Error::not_found());
    }
    let store = crate::stores::from_host(&state.0, &h).await?;
    let now = crate::time::now();
    match pages::find(&state.0, &store, (&section, &slug), now).await? {
        Some(page) if page.path != pages::path(&section, &slug) => {
            Ok(Redirect::temporary(&page.path).into_response())
        }
        _ => Ok(storefront_page(state, h).await?.into_response()),
    }
}
async fn index(State(app): State<App>, h: HeaderMap) -> error::Result<Html<String>> {
    if crate::stores::management_host(&app, &h).is_ok() {
        Ok(Html(include_str!("../../web/create/index.html").to_owned()))
    } else {
        crate::stores::from_host(&app, &h).await?;
        Ok(Html(
            include_str!("../../web/storefront/index.html").to_owned(),
        ))
    }
}
async fn ready(State(app): State<App>) -> error::Result<Json<serde_json::Value>> {
    let _: i64 = sqlx::query_scalar("SELECT 1").fetch_one(&app.db).await?;
    Ok(Json(json!({"ready":true})))
}
/// What a request is, as far as its limits and its origin go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Traffic {
    Webhook,
    /// Access checks come from apps, servers and other sites' pages: no cookie, no Origin,
    /// and nothing they could change. So do requests for posts that name a key (and the
    /// preflights that ask whether they may). Without one, the feed is the storefront's.
    Access,
    Media,
    /// The creation page's own requests.
    Management,
    Proof,
    Checkout,
    Storefront,
}
impl Traffic {
    fn of(req: &Request) -> Self {
        let path = req.uri().path();
        let names_key =
            req.headers().contains_key("authorization") || req.method() == Method::OPTIONS;
        match path {
            "/v1/access" => Self::Access,
            "/v1/stores" | "/v1/info" => Self::Management,
            "/v1/checkout" => Self::Checkout,
            "/v1/altcha" => Self::Proof,
            _ if path.starts_with("/v1/webhooks/") => Self::Webhook,
            _ if path.starts_with("/media/") => Self::Media,
            _ if names_key && (path == "/v1/posts" || path.starts_with("/v1/posts/")) => {
                Self::Access
            }
            _ => Self::Storefront,
        }
    }
    /// The bucket its requests are counted in.
    fn bucket(self) -> &'static str {
        match self {
            Self::Webhook => "webhook",
            Self::Access => "access",
            Self::Media => "media",
            Self::Management => "management",
            Self::Proof => "proof",
            Self::Checkout => "checkout",
            Self::Storefront => "storefront",
        }
    }
    /// How many a client may make in a minute.
    fn limit(self, path: &str, limits: &crate::config::Limits) -> i64 {
        match self {
            Self::Webhook => limits.webhook_per_minute,
            Self::Proof => limits.proof_per_minute,
            Self::Media => limits.media_per_minute,
            Self::Checkout => limits.create_per_minute,
            Self::Management if path == "/v1/stores" => limits.create_per_minute,
            Self::Management | Self::Access | Self::Storefront => limits.ordinary_per_minute,
        }
    }
}
/// A request that changes something comes from the page of its own host: browsers say so in
/// Origin. Store creation is also called by programs, which send neither Origin nor cookies.
fn same_origin(app: &App, headers: &HeaderMap, traffic: Traffic) -> error::Result<()> {
    let header = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    match header("origin") {
        Some(origin) => {
            let own = format!("{}://{}", app.scheme(), header("host").unwrap_or(""));
            if origin != own {
                return Err(error::Error(StatusCode::FORBIDDEN, "origin_mismatch"));
            }
        }
        None if traffic != Traffic::Management || headers.contains_key("cookie") => {
            return Err(error::Error(StatusCode::FORBIDDEN, "origin_required"));
        }
        None => {}
    }
    Ok(())
}
/// Makes a visitor who isn't known yet a customer of the store: the request goes on with the
/// new cookie as if it had come with it. Returns the cookie to set.
async fn welcome(
    app: &App,
    store: &crate::stores::StoreId,
    headers: &mut HeaderMap,
) -> error::Result<Option<String>> {
    if crate::auth::customer(app, store, headers).await.is_ok() {
        return Ok(None);
    }
    let id = crate::crypto::id("cus_")?;
    // Counted and added in one statement, so that visitors at once don't pass the quota.
    let added = sqlx::query(
        "INSERT INTO customers(store_id,id_hash,created_at)
         SELECT ?1,?2,?3 WHERE (SELECT COUNT(*) FROM customers WHERE store_id=?1)<?4",
    )
    .bind(&store.0)
    .bind(crate::crypto::hash(&id))
    .bind(crate::time::now())
    .bind(app.config.limits.customers_per_store)
    .execute(&app.db)
    .await?;
    if added.rows_affected() == 0 {
        return Err(error::Error::conflict("customer_quota"));
    }
    let name = crate::auth::customer_cookie(app);
    let cookie = format!("{name}={id}");
    let others = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .filter(|s| s.trim().split_once('=').is_some_and(|(k, _)| k != name));
    let combined = others
        .chain([cookie.as_str()])
        .collect::<Vec<_>>()
        .join(";");
    headers.insert(
        "cookie",
        combined
            .parse()
            .map_err(|_| error::Error::bad("invalid_cookie"))?,
    );
    let secure = if app.config.development {
        ""
    } else {
        "; Secure"
    };
    Ok(Some(format!(
        "{cookie}; HttpOnly; SameSite=Lax; Path=/; Max-Age={COOKIE_SECONDS}{secure}"
    )))
}
/// Every problem is told the same way: a code, a message and the ID the log has it under.
async fn told(response: Response, request_id: &str) -> Response {
    let status = response.status();
    if !status.is_client_error() && !status.is_server_error() {
        return response;
    }
    let bytes = to_bytes(response.into_body(), 32768)
        .await
        .unwrap_or_default();
    let mut v: serde_json::Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"error":"invalid_request","message":"request rejected"}));
    v["request_id"] = json!(request_id);
    let code = v["error"]
        .as_str()
        .filter(|s| s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        .unwrap_or("internal");
    if status.is_server_error() {
        tracing::error!(%request_id,status=status.as_u16(),code,"HTTP request rejected");
    } else {
        tracing::warn!(%request_id,status=status.as_u16(),code,"HTTP request rejected");
    }
    let mut response = (status, Json(v)).into_response();
    if status == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", HeaderValue::from_static("5"));
    }
    response
}
/// Every response gets these, unless it set its own: a media file is sent to be cached for
/// as long as its link lasts, under a policy that lets it do nothing.
const HEADERS: [(&str, &str); 4] = [
    ("cache-control", "no-store"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    (
        "content-security-policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' https:; media-src 'self' https:; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
    ),
];
/// Anyone may read an answer to a key, with credentials never involved (the key is a header).
const OPEN_HEADERS: [(&str, &str); 5] = [
    ("access-control-allow-origin", "*"),
    ("access-control-allow-methods", "GET"),
    ("access-control-allow-headers", "authorization"),
    ("access-control-expose-headers", "x-request-id"),
    ("access-control-max-age", "86400"),
];
/// Stands before every route: limits, origin and customer on the way in, the shape of
/// problems and the headers on the way out.
async fn guard(State(app): State<App>, mut req: Request, next: Next) -> Response {
    let request_id = crate::crypto::id("req_").unwrap_or_else(|_| "req_unavailable".into());
    let traffic = Traffic::of(&req);
    let mut new_cookie = None;
    let response = async {
        let path = req.uri().path().to_string();
        let limits = &app.config.limits;
        let peer = req
            .extensions()
            .get::<ConnectInfo<std::net::SocketAddr>>()
            .map(|p| {
                crate::trusted_proxy::client_ip(
                    p.0.ip(),
                    req.headers(),
                    &app.config.trusted_proxies,
                )
                .to_string()
            })
            .unwrap_or_else(|| "unknown_peer".into());
        if matches!(traffic, Traffic::Webhook | Traffic::Management) {
            crate::stores::management_host(&app, req.headers())?;
        }
        if !assets::is_asset(&path) {
            let limit = traffic.limit(&path, limits);
            crate::limits::allow(&app, &peer, traffic.bucket(), 60, limit).await?;
        }
        let reads = req.method() == Method::GET || req.method() == Method::HEAD;
        if !reads && !matches!(traffic, Traffic::Webhook | Traffic::Access) {
            same_origin(&app, req.headers(), traffic)?;
        }
        let visits = path == "/"
            || path.starts_with("/v1/")
                && !matches!(
                    traffic,
                    Traffic::Webhook | Traffic::Access | Traffic::Management
                );
        if visits && let Ok(store) = crate::stores::from_host(&app, req.headers()).await {
            new_cookie = welcome(&app, &store, req.headers_mut()).await?;
        }
        req.extensions_mut().insert(Client(peer));
        let max = if traffic == Traffic::Webhook {
            limits.webhook_body
        } else {
            limits.json_body
        };
        let (parts, body) = req.into_parts();
        // The deadline covers reading the request, and the handler's work until it has the
        // response's headers. A response body (a video, streamed from Drive) is not under
        // it: it is sent as it arrives, for as long as the viewer keeps reading.
        tokio::time::timeout(
            std::time::Duration::from_secs(limits.request_timeout_seconds),
            async {
                let bytes = to_bytes(body, max)
                    .await
                    .map_err(|_| error::Error(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large"))?;
                Ok::<_, error::Error>(
                    next.run(Request::from_parts(parts, Body::from(bytes)))
                        .await,
                )
            },
        )
        .await
        .map_err(|_| error::Error(StatusCode::REQUEST_TIMEOUT, "request_timeout"))?
    }
    .await
    .unwrap_or_else(IntoResponse::into_response);
    let mut response = told(response, &request_id).await;
    let headers = response.headers_mut();
    headers.insert("x-request-id", request_id.parse().expect("safe header"));
    for (name, value) in HEADERS {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    if traffic == Traffic::Access {
        for (name, value) in OPEN_HEADERS {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    if let Some(cookie) = new_cookie {
        headers.append("set-cookie", cookie.parse().expect("generated cookie"));
    }
    response
}
pub fn router(app: App) -> Router {
    Router::new()
        .merge(assets::routes())
        .route("/", get(index))
        .route("/{section}", get(section_page))
        .route("/{section}/{slug}", get(item_page))
        .route("/store.css", get(storefront::stylesheet))
        .route("/store-theme.js", get(storefront::theme_script))
        .route("/healthz", get(|| async { Json(json!({"alive":true})) }))
        .route("/readyz", get(ready))
        .route("/v1/altcha", get(challenge))
        .route("/v1/info", get(create::info))
        .route("/v1/templates/{file}", get(create::sample_table))
        .route("/v1/stores", post(create::create))
        .route("/v1/catalog", get(storefront::catalog))
        .route("/v1/pages/{section}/{slug}", get(storefront::page))
        .route("/v1/products/{sku}/map", get(storefront::map))
        .route("/v1/products/{sku}/map/{block}", get(storefront::block))
        .route(
            "/v1/cart",
            get(storefront::cart)
                .post(storefront::add)
                .patch(storefront::name_key)
                .delete(storefront::clear),
        )
        .route(
            "/v1/cart/{sku}",
            put(storefront::quantity).delete(storefront::remove),
        )
        .route("/v1/checkout", post(storefront::checkout))
        .route("/v1/orders", get(storefront::orders))
        .route("/v1/orders/{id}", get(storefront::order))
        .route("/v1/orders/{id}/payment", put(storefront::pay_with))
        .route("/v1/access", get(access::check).options(access::preflight))
        .route("/v1/posts", get(posts::list).options(access::preflight))
        .route("/v1/posts/{id}", get(posts::one).options(access::preflight))
        .route("/media/{token}", get(media::serve))
        .route(
            "/v1/webhooks/{hook}",
            post(crate::payroof::webhook::receive),
        )
        .fallback(|| async { error::Error::not_found() })
        .layer(axum::extract::DefaultBodyLimit::max(
            app.config
                .limits
                .json_body
                .max(app.config.limits.webhook_body),
        ))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .layer(tower::limit::ConcurrencyLimitLayer::new(
            app.config.limits.concurrency,
        ))
        .with_state(app)
}
