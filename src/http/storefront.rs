//! The storefront API: catalog, bag, checkout and orders.
use crate::{
    App,
    commerce::{catalog::Kind, posts},
    stores,
};
use std::collections::BTreeSet;

use super::{CheckedJson, error::Result};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quantity {
    quantity: u32,
    /// The buyer's answers to the product's questions, one per question in order. Left
    /// out, the line keeps the answers it has.
    answers: Option<Vec<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bag {
    /// The access key the bag buys for, or null to forget it.
    access: Option<zeroize::Zeroizing<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    asset: String,
    skus: Vec<String>,
    altcha: altcha::Payload,
}
// Merchant styles are served only on that merchant's storefront origin.
// The shared CSP disallows third-party fonts, imports and connections. Images may
// come from any HTTPS origin, as product photos do.
pub async fn stylesheet(
    State(app): State<App>,
    h: HeaderMap,
) -> Result<impl axum::response::IntoResponse> {
    let store = stores::from_host(&app, &h).await?;
    let raw: String = sqlx::query_scalar("SELECT metadata_json FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&app.db)
        .await?;
    let metadata: crate::commerce::catalog::Metadata = serde_json::from_str(&raw)?;
    Ok((
        [("content-type", "text/css; charset=utf-8")],
        metadata.style,
    ))
}
// Locks the page's theme before first paint when the merchant chose `light` or `dark`.
// It is empty for `auto`. Loaded in the head, ahead of /theme.js.
pub async fn theme_script(
    State(app): State<App>,
    h: HeaderMap,
) -> Result<impl axum::response::IntoResponse> {
    let store = stores::from_host(&app, &h).await?;
    let raw: String = sqlx::query_scalar("SELECT metadata_json FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&app.db)
        .await?;
    let metadata: crate::commerce::catalog::Metadata = serde_json::from_str(&raw)?;
    let script = match metadata.theme.as_str() {
        theme @ ("light" | "dark") => {
            format!("document.documentElement.dataset.lock = \"{theme}\";\n")
        }
        _ => String::new(),
    };
    Ok(([("content-type", "text/javascript; charset=utf-8")], script))
}
pub async fn catalog(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let raw: String = sqlx::query_scalar("SELECT metadata_json FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&app.db)
        .await?;
    let metadata: crate::commerce::catalog::Metadata = serde_json::from_str(&raw)?;
    let now = crate::time::now();
    let rows = sqlx::query(
        "SELECT p.sku,p.kind,p.title,p.description,p.price,p.payments_json,p.images_json,p.access,
                p.sale_from,p.sale_until,p.questions_json,s.available
         FROM products p JOIN stock s ON s.store_id=p.store_id AND s.sku=p.sku
         WHERE p.store_id=?1 AND p.active=1 AND p.kind<>'post' AND (p.sale_until IS NULL OR p.sale_until>?2)
         ORDER BY p.position",
    )
    .bind(&store.0)
    .bind(now)
    .fetch_all(&app.db)
    .await?;
    let decimals = crate::payroof::client::store_decimals(&app, &store).await?;
    let links = crate::media::Links::new(&app, &store, crate::media::origin(&app, &h)).await?;
    // What the bag's access key holds already: buying it again renews it.
    let held = match crate::auth::customer(&app, &store, &h).await {
        Ok(customer) => {
            let mut tx = app.db.begin().await?;
            let held = match crate::commerce::cart::key(&mut tx, &store, &customer).await? {
                Some(key) => {
                    crate::commerce::access::held(&mut tx, &store, &key, crate::time::now()).await?
                }
                None => Default::default(),
            };
            tx.commit().await?;
            held
        }
        Err(_) => Default::default(),
    };
    let opened = posts::opened(&app, &store, now).await?;
    let kinds: Vec<Kind> = rows.iter().map(|r| Kind::stored(r.get("kind"))).collect();
    let mut products = Vec::new();
    for row in rows {
        let kind = Kind::stored(row.get("kind"));
        // How many posts buying it opens.
        let own = opened.get(row.get::<&str, _>("sku"));
        let members = opened
            .get(posts::MEMBERS)
            .filter(|_| kind == Kind::Subscription);
        let opens = own
            .into_iter()
            .chain(members)
            .flatten()
            .collect::<BTreeSet<_>>();
        let payments =
            crate::commerce::catalog::persisted_payments(row.get("payments_json"), &decimals)?;
        let (from, until) = (
            row.get::<Option<i64>, _>("sale_from"),
            row.get::<Option<i64>, _>("sale_until"),
        );
        products.push(json!({
            "sku": row.get::<String,_>("sku"),
            "kind": kind, "opens": opens.len(),
            "title": row.get::<String,_>("title"),
            "description": row.get::<String,_>("description"),
            "price": row.get::<String,_>("price"),
            "images": links.images(&serde_json::from_str::<Vec<String>>(row.get("images_json"))?),
            "payment_options": payments, "available": row.get::<Option<i64>,_>("available"),
            "access": row.get::<Option<String>,_>("access"),
            "on_sale": crate::commerce::cart::on_sale(from, until, now),
            "on_sale_from": from.map(crate::time::rfc),
            "on_sale_until": until.map(crate::time::rfc),
            "questions": serde_json::from_str::<Value>(row.get("questions_json"))?,
            "renewal": row.get::<Option<String>,_>("access").is_some()
                && held.contains(&row.get::<String,_>("sku")),
        }));
    }
    let posts = posts::any(&app, &store, now).await?;
    Ok(Json(
        json!({"store":{"title":metadata.title,"description":metadata.description,"website":metadata.website,"theme":metadata.theme,
            "layout":metadata.layout.of(&kinds,posts),"posts":posts},"status":stores::status(&app,&store).await?,"products":products,
            "assets":crate::payroof::client::store_display_assets(&app,&store).await?}),
    ))
}
pub async fn cart(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(crate::commerce::cart::view(&app, &s, &c).await?))
}
pub async fn quantity(
    State(app): State<App>,
    Path(sku): Path<String>,
    h: HeaderMap,
    CheckedJson(b): CheckedJson<Quantity>,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(
        crate::commerce::cart::set(&app, &s, &c, &sku, Some(b.quantity), b.answers.as_deref())
            .await?,
    ))
}
pub async fn remove(
    State(app): State<App>,
    Path(sku): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(
        crate::commerce::cart::set(&app, &s, &c, &sku, None, None).await?,
    ))
}
pub async fn name_key(
    State(app): State<App>,
    h: HeaderMap,
    CheckedJson(b): CheckedJson<Bag>,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(
        crate::commerce::cart::set_key(&app, &s, &c, b.access.as_deref().map(String::as_str))
            .await?,
    ))
}
pub async fn clear(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(
        crate::commerce::cart::set(&app, &s, &c, "", None, None).await?,
    ))
}
pub async fn checkout(
    State(app): State<App>,
    h: HeaderMap,
    CheckedJson(b): CheckedJson<Checkout>,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    let origin = crate::media::origin(&app, &h);
    Ok(Json(
        crate::commerce::order::checkout(&app, &s, &c, &b.asset, &b.skus, &b.altcha, &origin)
            .await?,
    ))
}
pub async fn orders(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    let orders = crate::commerce::order::list(&app, &s, &c).await?;
    Ok(Json(json!({"orders": orders})))
}
pub async fn order(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    let origin = crate::media::origin(&app, &h);
    Ok(Json(
        crate::commerce::order::view(&app, &s, &c, &id, &origin).await?,
    ))
}
