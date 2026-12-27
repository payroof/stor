//! The feed: `GET /v1/posts` and `GET /v1/posts/{id}`. Who is reading is an access key
//! (`Authorization: Bearer <key>`: any app, server or page may ask, no cookie, no Origin)
//! or, without one, the storefront's customer. A post they can't open says what would open
//! it, and nothing of what is inside.
use super::{
    access::bearer,
    error::{Error, Result},
};
use crate::{
    App,
    commerce::posts::{self, Ask, Content, Item, Viewer},
    media::{self, Links},
    stores::{self, StoreId},
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Posts in a page when the client doesn't say, and the most it may ask for.
const PAGE: usize = 20;
const PAGE_MAX: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    limit: Option<usize>,
    /// The `next` of the page before.
    cursor: Option<String>,
    /// Only the posts the reader can open.
    #[serde(default)]
    unlocked: bool,
}

/// A key in the header is the reader. Otherwise the cookie's customer is, with the keys and
/// orders that are theirs.
async fn viewer(app: &App, store: &StoreId, h: &HeaderMap) -> Result<Viewer> {
    Ok(if h.contains_key("authorization") {
        Viewer::Key(crate::commerce::access::hash(bearer(h)?))
    } else {
        Viewer::Customer(crate::auth::customer(app, store, h).await?)
    })
}

fn view(item: &Item, links: &Links<'_>, expires: i64) -> Value {
    let mut post = json!({
        "id": item.id,
        "published_at": crate::time::rfc(item.published),
        "updated_at": crate::time::rfc(item.updated),
        "title": item.summary.title,
        "teaser": item.summary.teaser,
        "layout": item.summary.layout,
        "contains": item.summary.media,
        "words": item.summary.words,
        "free": item.free,
        "locked": matches!(item.content, Content::Locked(_)),
    });
    match &item.content {
        Content::Open { body, media } => {
            post["body"] = json!(body);
            // One entry per file listed, in its place: the body names them by number.
            post["media"] = media
                .iter()
                .map(|m| links.view(m, expires).unwrap_or(Value::Null))
                .collect();
        }
        Content::Locked(offers) => post["unlock"] = json!(offers),
    }
    post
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
            Some(posts::after(&app, &store, cursor).ok_or_else(|| Error::bad("invalid_cursor"))?)
        }
        None => None,
    };
    let viewer = viewer(&app, &store, &h).await?;
    let now = crate::time::now();
    let ask = Ask {
        id: None,
        unlocked: q.unlocked,
        after: after.as_ref(),
        limit,
    };
    let (items, more) = posts::feed(&app, &store, &viewer, now, &ask).await?;
    let links = Links::new(&app, &store, media::origin(&app, &h)).await?;
    // What a reader opens now is theirs to open for a while: links last as configured.
    let expires = now + app.config.content_link_seconds;
    Ok(Json(json!({
        "checked_at": crate::time::rfc(now),
        "posts": items.iter().map(|item| view(item, &links, expires)).collect::<Vec<_>>(),
        "next": items.last().filter(|_| more).map(|item| posts::cursor(&app, &store, item)),
    })))
}

pub async fn one(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let viewer = viewer(&app, &store, &h).await?;
    let now = crate::time::now();
    let ask = Ask {
        id: Some(&id),
        limit: 1,
        ..Ask::default()
    };
    let (items, _) = posts::feed(&app, &store, &viewer, now, &ask).await?;
    let item = items.first().ok_or_else(Error::not_found)?;
    let links = Links::new(&app, &store, media::origin(&app, &h)).await?;
    Ok(Json(view(
        item,
        &links,
        now + app.config.content_link_seconds,
    )))
}
