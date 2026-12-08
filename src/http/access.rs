//! `GET /v1/access`: what an access key holds, for the app or site a buyer paid for.
//! The key is the credential (`Authorization: Bearer <key>`). No cookie, no Origin: any
//! app, server or web page may ask, and asking changes nothing.
use super::error::{Error, Result};
use crate::{
    App,
    commerce::access::{self, Coverage},
    stores,
};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// One product: its answer, whether the key ever held it or not.
    sku: Option<String>,
}

/// The access key of a request: `Authorization: Bearer <key>`, a well-formed key.
pub fn bearer(h: &HeaderMap) -> Result<&str> {
    let key = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let (scheme, key) = v.split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| key.trim())
        })
        .ok_or_else(Error::unauthorized)?;
    if !access::valid_key(key) {
        return Err(Error::bad("invalid_access_key"));
    }
    Ok(key)
}

pub async fn check(
    State(app): State<App>,
    Query(q): Query<Check>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let key = bearer(&h)?;
    if q.sku
        .as_deref()
        .is_some_and(|sku| !crate::commerce::catalog::valid_sku(sku))
    {
        return Err(Error::bad("invalid_sku"));
    }
    let now = crate::time::now();
    let mut grants: BTreeMap<String, Vec<access::Grant>> = BTreeMap::new();
    for r in sqlx::query(
        "SELECT sku,starts_at,ends_at FROM access_effective WHERE store_id=? AND key_hash=?",
    )
    .bind(&store.0)
    .bind(access::hash(key))
    .fetch_all(&app.db)
    .await?
    {
        grants
            .entry(r.get("sku"))
            .or_default()
            .push((r.get("starts_at"), r.get("ends_at")));
    }
    let titles: BTreeMap<String, String> =
        sqlx::query_as::<_, (String, String)>("SELECT sku,title FROM products WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&app.db)
            .await?
            .into_iter()
            .collect();
    let answer = |sku: &str| {
        let now_held = grants
            .get(sku)
            .and_then(|grants| access::coverage(grants, now));
        json!({
            "sku": sku,
            "title": titles.get(sku),
            "active": now_held.is_some(),
            "since": now_held.map(|c: Coverage| crate::time::rfc(c.since)),
            "until": now_held.and_then(|c| c.until).map(crate::time::rfc),
        })
    };
    let checked_at = crate::time::rfc(now);
    Ok(Json(match q.sku {
        Some(sku) => {
            let mut one = answer(&sku);
            one["checked_at"] = json!(checked_at);
            one
        }
        None => json!({
            "checked_at": checked_at,
            "access": grants.keys().map(|sku| answer(sku)).collect::<Vec<_>>(),
        }),
    }))
}

/// A browser's preflight for a cross-origin check (it sends `Authorization`).
pub async fn preflight() -> StatusCode {
    StatusCode::NO_CONTENT
}
