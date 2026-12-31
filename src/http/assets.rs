//! The files of Stor's own pages, compiled in. A browser keeps them and asks before each
//! use whether they changed (`ETag`), so a page costs one short answer per file, and a new
//! release is never mixed with the old one's.
use super::*;
use axum::http::{HeaderMap, Uri, header};
use std::sync::LazyLock;

const JS: &str = "text/javascript; charset=utf-8";

struct Asset {
    path: &'static str,
    kind: &'static str,
    body: &'static [u8],
    tag: String,
}
impl Asset {
    fn new(path: &'static str, kind: &'static str, body: &'static [u8]) -> Self {
        let tag = hex::encode(&crate::crypto::hash_bytes(body)[..12]);
        Self {
            path,
            kind,
            body,
            tag,
        }
    }
    fn answer(&self, headers: &HeaderMap) -> Response {
        // A proxy that compresses adds its own suffix to the tag, and `W/` before it.
        let kept = headers
            .get_all(header::IF_NONE_MATCH)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .any(|v| v.contains(&self.tag));
        let caching = [
            (header::ETAG, format!("\"{}\"", self.tag)),
            (header::CACHE_CONTROL, "no-cache".into()),
        ];
        if kept {
            return (StatusCode::NOT_MODIFIED, caching).into_response();
        }
        (caching, [(header::CONTENT_TYPE, self.kind)], self.body).into_response()
    }
}

macro_rules! web {
    ($file:literal) => {
        include_bytes!(concat!("../../web/", $file)).as_slice()
    };
}
/// The files every host serves.
static SHARED: LazyLock<Vec<Asset>> = LazyLock::new(|| {
    vec![
        Asset::new("/style.css", "text/css; charset=utf-8", web!("style.css")),
        Asset::new(
            "/layouts.css",
            "text/css; charset=utf-8",
            web!("layouts.css"),
        ),
        Asset::new("/theme.js", JS, web!("theme.js")),
        Asset::new("/ui.js", JS, web!("ui.js")),
        Asset::new("/markdown.js", JS, web!("markdown.js")),
        Asset::new("/posts.js", JS, web!("posts.js")),
        Asset::new("/collections.js", JS, web!("collections.js")),
        Asset::new("/sections.js", JS, web!("sections.js")),
        Asset::new("/booking.js", JS, web!("booking.js")),
        Asset::new("/products.js", JS, web!("products.js")),
        Asset::new("/layouts.js", JS, web!("layouts.js")),
        Asset::new("/map.js", JS, web!("map.js")),
        Asset::new("/skeleton.js", JS, web!("skeleton.js")),
        Asset::new("/proof.js", JS, web!("proof.js")),
        Asset::new("/qr.js", JS, web!("qr.js")),
        Asset::new("/favicon.svg", "image/svg+xml", web!("favicon.svg")),
        Asset::new("/favicon.ico", "image/x-icon", web!("favicon.ico")),
    ]
});
static CREATION: LazyLock<Asset> =
    LazyLock::new(|| Asset::new("/app.js", JS, web!("create/app.js")));
static STOREFRONT: LazyLock<Asset> =
    LazyLock::new(|| Asset::new("/app.js", JS, web!("storefront/app.js")));

/// Whether `path` is one of these files: they cost nothing to send, and a page asks for all
/// of them at once, so they don't count against a visitor's requests.
pub fn is_asset(path: &str) -> bool {
    path == STOREFRONT.path || SHARED.iter().any(|asset| asset.path == path)
}
async fn shared(uri: Uri, headers: HeaderMap) -> error::Result<Response> {
    SHARED
        .iter()
        .find(|asset| asset.path == uri.path())
        .map(|asset| asset.answer(&headers))
        .ok_or_else(error::Error::not_found)
}
/// The page's own script: the creation page's on Stor's host, else the storefront's.
async fn app_script(State(app): State<App>, headers: HeaderMap) -> error::Result<Response> {
    if crate::stores::management_host(&app, &headers).is_ok() {
        return Ok(CREATION.answer(&headers));
    }
    crate::stores::from_host(&app, &headers).await?;
    Ok(STOREFRONT.answer(&headers))
}
pub fn routes() -> Router<App> {
    SHARED
        .iter()
        .fold(Router::new(), |router, asset| {
            router.route(asset.path, get(shared))
        })
        .route(STOREFRONT.path, get(app_script))
}
