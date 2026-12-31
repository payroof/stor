//! The storefront API: catalog, bag, checkout and orders.
use crate::{
    App,
    commerce::{
        cart::Change,
        catalog::{Kind, Price},
        pages, posts,
        sections::Section,
    },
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
/// What an order is to be paid with from now on.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayWith {
    asset: String,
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
/// What each campaign raised, in the unit of its goal, and from how many orders.
async fn raised(app: &App, store: &stores::StoreId) -> Result<BTreeMap<String, (f64, i64)>> {
    Ok(sqlx::query_as::<_, (String, f64, i64)>(
        "SELECT sku,SUM(amount),COUNT(*) FROM pledges WHERE store_id=? GROUP BY sku",
    )
    .bind(&store.0)
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|(sku, amount, orders)| (sku, (amount, orders)))
    .collect())
}
pub async fn catalog(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let (raw, sections): (String, String) =
        sqlx::query_as("SELECT metadata_json,sections_json FROM stores WHERE id=?")
            .bind(&store.0)
            .fetch_one(&app.db)
            .await?;
    let metadata: crate::commerce::catalog::Metadata = serde_json::from_str(&raw)?;
    let now = crate::time::now();
    let rows = sqlx::query(
        "SELECT p.sku,p.kind,p.choice,p.title,p.description,p.images_json,p.access,p.held_at,
                p.sections_json,p.section,p.slug,p.tags_json,p.goal_json,p.details_json,p.sale_from,p.sale_until,p.questions_json,t.price,t.payments_json,
                (SELECT COUNT(DISTINCT payments_json) FROM prices v
                 WHERE v.store_id=p.store_id AND v.sku=p.sku AND v.tier IN
                   (SELECT tier FROM products c WHERE c.store_id=p.store_id AND c.parent=p.sku AND c.active=1
                    UNION ALL SELECT tier FROM blocks b WHERE b.store_id=p.store_id AND b.sku=p.sku)
                )>1 AS several,
                CASE WHEN p.choice='' THEN s.available ELSE c.available END AS available,
                c.total,c.open
         FROM products p JOIN stock s ON s.store_id=p.store_id AND s.sku=p.sku
         JOIN prices t ON t.store_id=p.store_id AND t.sku=p.sku AND t.tier=''
         LEFT JOIN choice_stock c ON c.store_id=?1 AND c.sku=p.sku
         WHERE p.store_id=?1 AND p.active=1 AND p.parent IS NULL AND p.kind<>'post'
           AND (p.sale_until IS NULL OR p.sale_until>?2 OR p.kind='campaign')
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
    let raised = raised(&app, &store).await?;
    let mut placed: BTreeMap<String, Vec<String>> = BTreeMap::new();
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
        for section in serde_json::from_str::<Vec<String>>(row.get("sections_json"))? {
            placed.entry(section).or_default().push(sku.clone());
        }
        // A goal, and what the orders delivered so far gave toward it, in its unit.
        let campaign = match row.get::<Option<String>, _>("goal_json") {
            Some(goal) => {
                let goal: Price = serde_json::from_str(&goal)?;
                let (raised, backers) = raised.get(&sku).copied().unwrap_or_default();
                json!({"goal": goal.amount, "unit": goal.unit, "raised": raised, "backers": backers})
            }
            None => Value::Null,
        };
        products.push(json!({
            "kind": kind, "opens": opens.len(), "campaign": campaign,
            "path": pages::path(row.get("section"), row.get("slug")),
            "tags": serde_json::from_str::<Value>(row.get("tags_json"))?,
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
            "images": links.public(&serde_json::from_str::<Vec<String>>(row.get("images_json"))?),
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
    let posts = posts::counts(&app, &store, now).await?;
    let sections: Vec<Value> = serde_json::from_str::<Vec<Section>>(&sections)?
        .into_iter()
        .filter(|s| s.shown)
        .filter_map(|s| {
            let products = placed.remove(&s.slug).unwrap_or_default();
            let posts = posts.get(&s.slug).copied().unwrap_or_default();
            // One with nothing in it yet is the merchant's to see, in the sheet.
            (posts > 0 || !products.is_empty()).then(|| {
                json!({"slug": s.slug, "title": s.title, "description": s.description,
                       "view": s.view, "icon": s.icon, "products": products, "posts": posts})
            })
        })
        .collect();
    let home = sections
        .iter()
        .find(|s| s["slug"] == metadata.home.as_str())
        .or_else(|| sections.first())
        .map(|s| s["slug"].clone());
    Ok(Json(
        json!({"store":{"title":metadata.title,"description":metadata.description,"website":metadata.website,"theme":metadata.theme,
            "home":home,"sections":sections},"status":stores::status(&app,&store).await?,"products":products,
            "assets":crate::payroof::client::store_display_assets(&app,&store).await?}),
    ))
}
/// `GET /v1/pages/{section}/{slug}`: what stands at an address of the store, and where it is
/// now.
pub async fn page(
    State(app): State<App>,
    Path((section, slug)): Path<(String, String)>,
    h: HeaderMap,
) -> Result<Json<pages::Page>> {
    let store = stores::from_host(&app, &h).await?;
    let found = pages::find(&app, &store, (&section, &slug), crate::time::now()).await?;
    Ok(Json(found.ok_or_else(super::error::Error::not_found)?))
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
/// Which choices are asked for: every product's options, one product's places or times, or
/// the seats of one of its blocks that somebody has had.
enum Which<'a> {
    Options,
    Places(&'a str),
    Seats(&'a str, &'a str),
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
    let (choice, only, block) = match which {
        Which::Options => (json!(["options"]), None, ""),
        Which::Places(sku) => (json!(["map", "hours", "nights"]), Some(sku), ""),
        Which::Seats(sku, block) => (json!(["map"]), Some(sku), block),
    };
    let rows = sqlx::query(
        "SELECT c.parent,c.sku,c.name,c.note,c.tier,c.access,s.available,t.price,t.payments_json
         FROM products o JOIN products c ON c.store_id=o.store_id AND c.parent=o.sku AND c.active=1 AND c.block=?5
         JOIN prices t ON t.store_id=o.store_id AND t.sku=o.sku AND t.tier=c.tier
         JOIN stock s ON s.store_id=c.store_id AND s.sku=c.sku
         WHERE o.store_id=?1 AND o.active=1 AND o.choice IN (SELECT value FROM json_each(?2))
           AND (?3 IS NULL OR o.sku=?3) AND (c.sale_until IS NULL OR c.sale_until>?4)
         ORDER BY c.parent,c.position",
    )
    .bind(&store.0)
    .bind(choice.to_string())
    .bind(only)
    .bind(now)
    .bind(block)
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
/// `GET /v1/products/{sku}/map`: how the places of a product are laid out (or how long its
/// times are, and by which clock), what each costs and which can be bought now. Of a block of
/// seats it says how many are free: [`block`] says which.
pub async fn map(
    State(app): State<App>,
    Path(sku): Path<String>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let grid: String = sqlx::query_scalar(
        "SELECT m.grid_json FROM maps m JOIN products p ON p.store_id=m.store_id AND p.sku=m.sku
         WHERE m.store_id=? AND m.sku=? AND p.active=1 AND p.choice IN ('map','hours','nights')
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
    let blocks = crate::commerce::seats::list(&app, &store, &sku).await?;
    let used: BTreeSet<&str> = places
        .iter()
        .chain(&blocks)
        .filter_map(|p| p["tier"].as_str())
        .collect();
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
    map["blocks"] = json!(blocks);
    Ok(Json(map))
}
/// `GET /v1/products/{sku}/map/{block}`: the seats of a block that are not simply free: taken,
/// or the reader's own to renew. Every other seat of its rows can be bought.
pub async fn block(
    State(app): State<App>,
    Path((sku, block)): Path<(String, String)>,
    h: HeaderMap,
) -> Result<Json<Value>> {
    let store = stores::from_host(&app, &h).await?;
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM blocks b JOIN products p ON p.store_id=b.store_id AND p.sku=b.sku
         WHERE b.store_id=? AND b.sku=? AND b.code=? AND p.active=1
           AND (p.sale_until IS NULL OR p.sale_until>?))",
    )
    .bind(&store.0)
    .bind(&sku)
    .bind(&block)
    .bind(crate::time::now())
    .fetch_one(&app.db)
    .await?;
    if !known {
        return Err(super::error::Error::not_found());
    }
    let held = held(&app, &store, &h).await?;
    let mut seats = choices(
        &app,
        &store,
        Which::Seats(&sku, &block),
        &Default::default(),
        &held,
    )
    .await?
    .remove(&sku)
    .unwrap_or_default();
    seats.retain(|seat| seat["available"] == 0 || seat["renewal"] == true);
    Ok(Json(json!({"seats": seats})))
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
/// `PUT /v1/orders/{id}/payment`: another token or network for an order nobody has paid yet.
pub async fn pay_with(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    CheckedJson(b): CheckedJson<PayWith>,
) -> Result<Json<Value>> {
    let s = stores::from_host(&app, &h).await?;
    let c = crate::auth::customer(&app, &s, &h).await?;
    let origin = crate::media::origin(&app, &h);
    Ok(Json(
        crate::commerce::order::pay_with(&app, &s, &c, &id, &b.asset, &origin).await?,
    ))
}
