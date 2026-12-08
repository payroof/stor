//! `GET /v1/library`: everything a viewer can open now, from the Content tab. The viewer
//! is an access key (`Authorization: Bearer <key>`: any app, server or page may ask, no
//! cookie, no Origin) or, without one, the storefront's customer.
use super::{
    access::bearer,
    error::{Error, Result},
};
use crate::{
    App,
    commerce::content::{self, Viewer},
    media, stores,
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Items in a page when the client doesn't say, and the most it may ask for.
const PAGE: usize = 50;
const PAGE_MAX: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    limit: Option<usize>,
    /// The `next` of the page before.
    cursor: Option<String>,
}

pub async fn list(
    State(app): State<App>,
    Query(q): Query<Page>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let limit = q.limit.unwrap_or(PAGE);
    if !(1..=PAGE_MAX).contains(&limit) {
        return Err(Error::bad("invalid_limit"));
    }
    let after = match &q.cursor {
        Some(cursor) => {
            Some(content::after(&app, &store, cursor).ok_or_else(|| Error::bad("invalid_cursor"))?)
        }
        None => None,
    };
    // A key in the header is the viewer. Otherwise the cookie's customer is, with the
    // keys and orders that are theirs.
    let viewer = if h.contains_key("authorization") {
        Viewer::Key(crate::commerce::access::hash(bearer(&h)?))
    } else {
        Viewer::Customer(crate::auth::customer(&app, &store, &h).await?)
    };
    let now = crate::time::now();
    let (items, more) = content::library(&app, &store, &viewer, now, limit, after.as_ref()).await?;
    let links = media::Links::new(&app, &store, media::origin(&app, &h)).await?;
    // What a viewer opens now is theirs to open for a while: links last as configured.
    let expires = now + app.config.content_link_seconds;
    let next = items
        .last()
        .filter(|_| more)
        .map(|item| content::cursor(&app, &store, item));
    Ok(Json(json!({
        "checked_at": crate::time::rfc(now),
        "items": items.iter().map(|item| json!({
            "id": item.id,
            "date": item.date.map(crate::time::rfc),
            "title": item.title,
            "text": item.text,
            "media": item.media.iter().filter_map(|m| links.view(m, expires)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "next": next,
    })))
}
