//! `GET /media/{token}`: a file from Google Drive, streamed through Stor. The link is the
//! credential (a capability Stor signed for one file of one store, until a time), so
//! it can be used in an `<img>` or `<video>` tag, on the store's page or anyone's.
use super::error::{Error, Result};
use crate::{App, media, source::Failure, stores};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::Response,
};

/// What a file may do when it is a page of its own, opened by its link. An image (an SVG may
/// carry scripts) and a PDF do nothing. For video and audio the browser builds a page
/// around a player that loads this same address, which a sandbox would forbid.
fn policy(mime: &str) -> &'static str {
    match media::kind_of_mime(mime) {
        "video" | "audio" => "default-src 'none'; media-src 'self'; style-src 'unsafe-inline'",
        _ => "default-src 'none'; sandbox",
    }
}
/// The `Range` header when it asks for one stretch of bytes (`bytes=0-1023`, `bytes=5-`,
/// `bytes=-500`). Anything else is ignored, and the whole file is sent.
fn range(h: &HeaderMap) -> Option<&str> {
    let value = h.get("range")?.to_str().ok()?;
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    let digits = |s: &str| s.len() <= 18 && s.bytes().all(|b| b.is_ascii_digit());
    (digits(from) && digits(to) && !(from.is_empty() && to.is_empty())).then_some(value)
}

pub async fn serve(
    State(app): State<App>,
    Path(token): Path<String>,
    h: HeaderMap,
) -> Result<Response> {
    let store = stores::from_host(&app, &h).await?;
    let now = crate::time::now();
    // Anything wrong with the link, its file or its type is the same answer.
    let (owner, file, expires) =
        media::open_link(&app, &token, now).ok_or_else(Error::not_found)?;
    if owner != store.0 {
        return Err(Error::not_found());
    }
    // Only a file a tab still names, and of a type Stor serves.
    let named: Option<(String, String)> = sqlx::query_as(
        "SELECT s.source_kind,m.mime_type FROM media m JOIN stores s ON s.id=m.store_id
         WHERE m.store_id=? AND m.file_id=? LIMIT 1",
    )
    .bind(&store.0)
    .bind(&file)
    .fetch_optional(&app.db)
    .await?;
    let source = named
        .filter(|(_, mime)| media::servable(mime))
        .and_then(|(kind, _)| app.source(&kind))
        .ok_or_else(Error::not_found)?;
    let download = source.download(&file, range(&h)).await.map_err(|error| {
        match crate::source::failure(&error) {
            Failure::Unavailable => Error(StatusCode::BAD_GATEWAY, "media_unavailable"),
            _ => Error::not_found(),
        }
    })?;
    if !media::servable(&download.content_type) {
        return Err(Error::not_found());
    }
    if download.status == 416 {
        return Err(Error(
            StatusCode::RANGE_NOT_SATISFIABLE,
            "range_not_satisfiable",
        ));
    }
    let mut response = Response::new(download.body);
    *response.status_mut() =
        StatusCode::from_u16(download.status).map_err(|_| Error::internal())?;
    let headers = response.headers_mut();
    let header = |value: &str| HeaderValue::from_str(value).map_err(|_| Error::internal());
    headers.insert("content-type", header(&download.content_type)?);
    if let Some(length) = download.length {
        headers.insert("content-length", HeaderValue::from(length));
    }
    if let Some(range) = &download.range {
        headers.insert("content-range", header(range)?);
    }
    headers.insert("accept-ranges", HeaderValue::from_static("bytes"));
    // The link ends at `expires`: so may the browser's copy.
    headers.insert(
        "cache-control",
        header(&format!("private, max-age={}", expires - now))?,
    );
    // A file is shown as what it is and does nothing else, wherever it is embedded.
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("content-security-policy", policy(&download.content_type)),
        ("content-disposition", "inline"),
        ("cross-origin-resource-policy", "cross-origin"),
    ] {
        headers.insert(k, HeaderValue::from_static(v));
    }
    Ok(response)
}
