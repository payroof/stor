//! The storefront API: catalog, bag, checkout and orders.
use crate::{
    App,
    commerce::{cart::Change, catalog::Kind, posts},
    stores,
};
use std::collections::{BTreeMap, BTreeSet};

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
/// Products put in the bag together, one of each: the seats picked on a map.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Together {
    skus: Vec<String>,
    /// One set of answers, for each of them.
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
        "SELECT p.sku,p.kind,p.choice,p.title,p.description,p.images_json,p.access,p.held_at,
                p.details_json,p.sale_from,p.sale_until,p.questions_json,t.price,t.payments_json,
                (SELECT COUNT(DISTINCT payments_json) FROM prices v
                 WHERE v.store_id=p.store_id AND v.sku=p.sku AND v.tier IN
                   (SELECT tier FROM products c WHERE c.store_id=p.store_id AND c.parent=p.sku AND c.active=1)
                )>1 AS several,
                CASE WHEN p.choice='' THEN s.available ELSE c.available END AS available,
                c.total,c.open
         FROM products p JOIN stock s ON s.store_id=p.store_id AND s.sku=p.sku
         JOIN prices t ON t.store_id=p.store_id AND t.sku=p.sku AND t.tier=''
         LEFT JOIN choice_stock c ON c.store_id=p.store_id AND c.sku=p.sku
         WHERE p.store_id=?1 AND p.active=1 AND p.parent IS NULL AND p.kind<>'post'
           AND (p.sale_until IS NULL OR p.sale_until>?2)
         ORDER BY p.position",
    )
    .bind(&store.0)
    .bind(now)
    .fetch_all(&app.db)
    .await?;
    let decimals = crate::payroof::client::store_decimals(&app, &store).await?;
    let links = crate::media::Links::new(&app, &store, crate::media::origin(&app, &h)).await?;
    let held = held(&app, &store, &h).await?;
    let opened = posts::opened(&app, &store, now).await?;
    let kinds: Vec<Kind> = rows.iter().map(|r| Kind::stored(r.get("kind"))).collect();
    let mut options = choices(&app, &store, Which::Options, &decimals, &held).await?;
    let mut products = Vec::new();
    for row in rows {
        let kind = Kind::stored(row.get("kind"));
        let sku: String = row.get("sku");
        // How many posts buying it opens.
        let own = opened.get(&sku);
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
        let options = options.remove(&sku).unwrap_or_default();
        products.push(json!({
            "kind": kind, "opens": opens.len(),
            "choice": row.get::<String,_>("choice"), "options": options,
            // How many options or places there are, and how many can be bought now.
            "choices": row.get::<Option<i64>,_>("total"),
            "open_choices": row.get::<Option<i64>,_>("open"),
            "title": row.get::<String,_>("title"),
            "description": row.get::<String,_>("description"),
            // The lowest price, when its choices cost differently.
            "price": row.get::<String,_>("price"), "price_from": row.get::<bool,_>("several"),
            "date": row.get::<Option<i64>,_>("held_at").map(crate::time::wall),
            "details": serde_json::from_str::<Value>(row.get("details_json"))?,
            "images": links.images(&serde_json::from_str::<Vec<String>>(row.get("images_json"))?),
            "payment_options": payments, "available": row.get::<Option<i64>,_>("available"),
            "access": row.get::<Option<String>,_>("access"),
            "on_sale": crate::commerce::cart::on_sale(from, until, now),
            "on_sale_from": from.map(crate::time::rfc),
            "on_sale_until": until.map(crate::time::rfc),
            "questions": serde_json::from_str::<Value>(row.get("questions_json"))?,
            "renewal": row.get::<Option<String>,_>("access").is_some() && held.contains(&sku),
            "free_at": Value::Null,
            "sku": sku,
        }));
    }
    // When a place that is taken for a while is free again.
    let taken: Vec<&str> = products
        .iter()
        .filter(|p| p["available"] == 0 && p["choice"] == "" && p["access"].is_string())
        .filter_map(|p| p["sku"].as_str())
        .collect();
    let ends = crate::commerce::access::free_at(&app, &store, &taken, now).await?;
    for product in &mut products {
        if let Some(at) = product["sku"].as_str().and_then(|sku| ends.get(sku)) {
            product["free_at"] = json!(crate::time::rfc(*at));
        }
    }
    let posts = posts::any(&app, &store, now).await?;
    Ok(Json(
        json!({"store":{"title":metadata.title,"description":metadata.description,"website":metadata.website,"theme":metadata.theme,
            "layout":metadata.layout.of(&kinds,posts),"posts":posts},"status":stores::status(&app,&store).await?,"products":products,
            "assets":crate::payroof::client::store_display_assets(&app,&store).await?}),
    ))
}
/// What the bag's access key holds already: buying it again renews it.
async fn held(app: &App, store: &stores::StoreId, h: &HeaderMap) -> Result<BTreeSet<String>> {
    let Ok(customer) = crate::auth::customer(app, store, h).await else {
        return Ok(BTreeSet::new());
    };
    let mut tx = app.db.begin().await?;
    let held = match crate::commerce::cart::key(&mut tx, store, &customer).await? {
        Some(key) => {
            crate::commerce::access::held(&mut tx, store, &key, crate::time::now()).await?
        }
        None => BTreeSet::new(),
    };
    tx.commit().await?;
    Ok(held)
}
/// Which choices are asked for: every product's options, or one product's places.
enum Which<'a> {
    Options,
    Places(&'a str),
}
/// Choices as the storefront shows them, by product. Options say what they cost; the places
/// of a map are many, and name a tier that does.
async fn choices(
    app: &App,
    store: &stores::StoreId,
    which: Which<'_>,
    decimals: &crate::commerce::catalog::Decimals,
    held: &BTreeSet<String>,
) -> Result<BTreeMap<String, Vec<Value>>> {
    let now = crate::time::now();
    let (choice, only) = match which {
        Which::Options => ("options", None),
        Which::Places(sku) => ("map", Some(sku)),
    };
    let rows = sqlx::query(
        "SELECT c.parent,c.sku,c.name,c.note,c.tier,c.access,s.available,t.price,t.payments_json
         FROM products o JOIN products c ON c.store_id=o.store_id AND c.parent=o.sku AND c.active=1
         JOIN prices t ON t.store_id=o.store_id AND t.sku=o.sku AND t.tier=c.tier
         JOIN stock s ON s.store_id=c.store_id AND s.sku=c.sku
         WHERE o.store_id=?1 AND o.active=1 AND o.choice=?2 AND (?3 IS NULL OR o.sku=?3)
         ORDER BY c.parent,c.position",
    )
    .bind(&store.0)
    .bind(choice)
    .bind(only)
    .fetch_all(&app.db)
    .await?;
    let taken: Vec<&str> = rows
        .iter()
        .filter(|r| {
            r.get::<Option<i64>, _>("available") == Some(0)
                && r.get::<Option<&str>, _>("access").is_some()
        })
        .map(|r| r.get("sku"))
        .collect();
    let ends = crate::commerce::access::free_at(app, store, &taken, now).await?;
    let mut choices: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for r in &rows {
        let sku: &str = r.get("sku");
        let mut choice = json!({
            "sku": sku, "name": r.get::<&str,_>("name"),
            "available": r.get::<Option<i64>,_>("available"),
            "access": r.get::<Option<&str>,_>("access"),
            "renewal": r.get::<Option<&str>,_>("access").is_some() && held.contains(sku),
            "free_at": ends.get(sku).map(|at| crate::time::rfc(*at)),
        });
        if only.is_some() {
            choice["tier"] = json!(r.get::<&str, _>("tier"));
            choice["note"] = json!(r.get::<&str, _>("note"));
        } else {
            choice["price"] = json!(r.get::<&str, _>("price"));
            choice["payment_options"] = serde_json::to_value(
                crate::commerce::catalog::persisted_payments(r.get("payments_json"), decimals)?,
            )?;
        }
        choices.entry(r.get("parent")).or_default().push(choice);
    }
    Ok(choices)
}
/// `GET /v1/products/{sku}/map`: how the places of a product are laid out, what each costs
/// and which can be bought now.
pub async fn map(
    State(app): State<App>,
    Path(sku): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let grid: String = sqlx::query_scalar(
        "SELECT m.grid_json FROM maps m JOIN products p ON p.store_id=m.store_id AND p.sku=m.sku
         WHERE m.store_id=? AND m.sku=? AND p.active=1 AND p.choice='map'
           AND (p.sale_until IS NULL OR p.sale_until>?)",
    )
    .bind(&store.0)
    .bind(&sku)
    .bind(crate::time::now())
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(super::error::Error::not_found)?;
    let decimals = crate::payroof::client::store_decimals(&app, &store).await?;
    let held = held(&app, &store, &h).await?;
    let places = choices(&app, &store, Which::Places(&sku), &decimals, &held)
        .await?
        .remove(&sku)
        .unwrap_or_default();
    let used: BTreeSet<&str> = places.iter().filter_map(|p| p["tier"].as_str()).collect();
    let mut tiers = Vec::new();
    for r in sqlx::query(
        "SELECT tier,price,payments_json FROM prices WHERE store_id=? AND sku=? AND tier<>''
         ORDER BY position",
    )
    .bind(&store.0)
    .bind(&sku)
    .fetch_all(&app.db)
    .await?
    {
        if used.contains(r.get::<&str, _>("tier")) {
            tiers.push(json!({
                "name": r.get::<&str,_>("tier"), "price": r.get::<&str,_>("price"),
                "payment_options": crate::commerce::catalog::persisted_payments(
                    r.get("payments_json"), &decimals)?,
            }));
        }
    }
    let mut map: Value = serde_json::from_str(&grid)?;
    map["tiers"] = json!(tiers);
    map["places"] = json!(places);
    Ok(Json(map))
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
        crate::commerce::cart::change(
            &app,
            &s,
            &c,
            Change::Put {
                skus: std::slice::from_ref(&sku),
                quantity: b.quantity,
                answers: b.answers.as_deref(),
            },
        )
        .await?,
    ))
}
pub async fn add(
    State(app): State<App>,
    h: HeaderMap,
    CheckedJson(b): CheckedJson<Together>,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    Ok(Json(
        crate::commerce::cart::change(
            &app,
            &s,
            &c,
            Change::Put {
                skus: &b.skus,
                quantity: 1,
                answers: b.answers.as_deref(),
            },
        )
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
        crate::commerce::cart::change(&app, &s, &c, Change::Remove(&sku)).await?,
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
        crate::commerce::cart::change(&app, &s, &c, Change::Clear).await?,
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
