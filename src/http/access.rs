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
use std::collections::{BTreeMap, BTreeSet};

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
    let named: BTreeSet<&str> = grants
        .keys()
        .map(String::as_str)
        .chain(q.sku.as_deref())
        .collect();
    let products: BTreeMap<String, (String, Option<String>)> =
        sqlx::query_as::<_, (String, String, Option<String>)>(
            "SELECT sku,title,parent FROM products
             WHERE store_id=? AND sku IN (SELECT value FROM json_each(?))",
        )
        .bind(&store.0)
        .bind(serde_json::to_string(&named)?)
        .fetch_all(&app.db)
        .await?
        .into_iter()
        .map(|(sku, title, parent)| (sku, (title, parent)))
        .collect();
    let answer = |sku: &str| {
        // Whoever holds an option or a place of a product holds the product.
        let part_of = |held: &str| {
            held == sku
                || products
                    .get(held)
                    .is_some_and(|(_, parent)| parent.as_deref() == Some(sku))
        };
        let parts: Vec<(&String, &Vec<access::Grant>)> =
            grants.iter().filter(|(held, _)| part_of(held)).collect();
        let all: Vec<access::Grant> = parts.iter().flat_map(|(_, g)| g.iter().copied()).collect();
        let now_held = access::coverage(&all, now);
        let options: Vec<&String> = parts
            .iter()
            .filter(|(held, g)| *held != sku && access::coverage(g, now).is_some())
            .map(|(held, _)| *held)
            .collect();
        json!({
            "sku": sku,
            "title": products.get(sku).map(|(title, _)| title),
            "options": options,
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
