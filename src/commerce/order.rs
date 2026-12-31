//! Checkout and orders: an order is made in one transaction (stock, codes and answers held),
//! then given its payment address by the payment server, and shown to its customer.
use super::{
    access,
    address::{self, Payto},
    rules::{Status, Times},
};
use crate::{
    App,
    http::error::{Error, Result},
    payroof::client,
    stores::StoreId,
};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::BTreeMap;
use zeroize::Zeroizing;
/// The seconds a buyer has to pay.
pub const WINDOW_SECONDS: i64 = 3600;
pub fn aad(store: &StoreId, order: &str) -> String {
    format!("stortop:v1:{}:order:{order}:delivery", store.0)
}
pub async fn checkout(
    app: &App,
    store: &StoreId,
    customer: &[u8],
    asset: &str,
    skus: &[String],
    proof: &altcha::Payload,
    origin: &str,
) -> Result<Value> {
    // The bag lines this order pays for: one payment group, named by its SKUs.
    let mut wanted: Vec<&str> = skus.iter().map(String::as_str).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() || wanted.len() != skus.len() || wanted.len() > 50 {
        return Err(Error::bad("invalid_items"));
    }
    crate::altcha::consume(app, proof, &format!("checkout:{}", store.0)).await?;
    let connection = client::active(app, store)
        .await
        .map_err(|_| Error::conflict("payment_unavailable"))?;
    if !client::supports(&connection.view, asset) {
        return Err(Error::bad("unsupported_asset"));
    }
    let chain = super::catalog::asset(asset)?;
    let mut tx = crate::db::write(&app.db).await?;
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM connections WHERE store_id=? AND id=? AND status='active')",
    )
    .bind(&store.0)
    .bind(&connection.id)
    .fetch_one(&mut *tx)
    .await?;
    if !active {
        return Err(Error::conflict("connection_changed"));
    }
    let pending:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE store_id=? AND customer_hash=? AND status='creating')").bind(&store.0).bind(customer).fetch_one(&mut *tx).await?;
    if pending {
        return Err(Error::conflict("checkout_in_progress"));
    }
    let bag = super::cart::lines(app, &mut tx, store, customer).await?;
    if bag.is_empty() {
        return Err(Error::conflict("empty_cart"));
    }
    let lines: Vec<&super::cart::Line> = bag
        .iter()
        .filter(|line| wanted.binary_search(&line.sku.as_str()).is_ok())
        .collect();
    if lines.len() != wanted.len() {
        return Err(Error::conflict("cart_changed"));
    }
    // An order is made inside the window, with its questions answered, and in stock.
    // Once made it is paid whatever happens to any of them.
    if lines.iter().any(|line| !line.on_sale) {
        return Err(Error::conflict("not_on_sale"));
    }
    if lines.iter().any(|line| !line.answered()) {
        return Err(Error::conflict("answers_required"));
    }
    if lines.iter().any(|line| !line.in_stock()) {
        return Err(Error::conflict("inventory_unavailable"));
    }
    let totals = super::cart::intersection(&lines)
        .map_err(|_| Error::conflict("incompatible_payment_options"))?;
    let amount = totals
        .get(asset)
        .cloned()
        .ok_or_else(|| Error::conflict("incompatible_payment_options"))?;
    let now = crate::time::now();
    // The key the order grants access to: the bag's, or a new one when a line grants
    // access and the bag names none. A new key becomes the bag's, for what it buys next.
    let key = if lines.iter().any(|line| line.access.is_some()) {
        let sealed: Option<String> = sqlx::query_scalar(
            "SELECT access_ciphertext FROM customers WHERE store_id=? AND id_hash=?",
        )
        .bind(&store.0)
        .bind(customer)
        .fetch_one(&mut *tx)
        .await?;
        Some(match sealed {
            Some(sealed) => access::open(app, store, &access::customer_purpose(customer), &sealed)?,
            None => {
                let key = access::issue()?;
                super::cart::name_key(&mut tx, app, store, customer, Some(&key)).await?;
                key
            }
        })
    } else {
        None
    };
    if let Some(key) = &key {
        let hash = access::hash(key);
        for line in lines.iter().filter(|line| line.access.is_some()) {
            let grants = access::grants(&mut tx, store, &hash, &line.sku).await?;
            // Access for good can't be bought again.
            if access::coverage(&grants, now).is_some_and(|c| c.until.is_none()) {
                return Err(Error::conflict("access_held"));
            }
        }
    }
    let id = crate::crypto::id("ord_")?;
    let decimals = client::decimals(&connection.view)
        .get(asset)
        .copied()
        .ok_or_else(|| Error::bad("unsupported_asset"))?;
    // Where it is paid, and exactly how much: at an address other orders are paid to as
    // well, the amount says which of them a payment is for.
    let Payto {
        reference,
        shared,
        amount,
    } = address::choose(&mut tx, app, store, &lines, asset, (&amount, decimals), &id).await?;
    let mut deliveries = Zeroizing::new(Vec::<String>::new());
    let mut items = Vec::new();
    let mut answers = super::ask::Answers::new();
    for line in &lines {
        let p = sqlx::query(
            "SELECT sku,source_revision,delivery_ciphertext FROM products
             WHERE store_id=? AND sku=? AND active=1",
        )
        .bind(&store.0)
        .bind(line.parent.as_ref().unwrap_or(&line.sku))
        .fetch_one(&mut *tx)
        .await?;
        let secret = crate::source::delivery(app, store, &p)?;
        let secret = Zeroizing::new(
            String::from_utf8(secret.to_vec()).map_err(|_| Error::bad("invalid_delivery"))?,
        );
        // A unit is delivered once per unit bought. The periods of a product with a
        // period are one purchase, delivered once. A product with a pool of codes adds
        // a code to each when the payment confirms: room is kept for them.
        let copies = line.copies();
        let per_code = if line.pooled.is_some() {
            super::codes::MAX_LEN * 4
        } else {
            0
        };
        if deliveries.iter().map(String::len).sum::<usize>() + (secret.len() + per_code) * copies
            > 2 * 1024 * 1024
        {
            return Err(Error::conflict("fulfillment_size_limit"));
        }
        if !line.questions.is_empty() {
            answers.insert(
                line.sku.clone(),
                line.questions
                    .iter()
                    .zip(&line.answers)
                    .map(|(q, a)| super::ask::Answer {
                        question: q.text.clone(),
                        answer: a.clone(),
                    })
                    .collect(),
            );
        }
        for _ in 0..copies {
            deliveries.push(secret.to_string());
        }
        // What one costs in each token that pays for all of them.
        let amounts: BTreeMap<&str, &str> = line
            .payments
            .iter()
            .filter(|p| totals.contains_key(&p.asset))
            .map(|p| (p.asset.as_str(), p.amount.as_str()))
            .collect();
        items.push(json!({"sku":line.sku,"parent":line.parent,"title":line.title,"kind":line.kind,"quantity":line.quantity,"listed":line.listed,"access":line.access,"amounts":amounts}));
    }
    let plaintext = Zeroizing::new(serde_json::to_string(&*deliveries)?);
    let sealed = crate::crypto::seal(
        &app.master,
        aad(store, &id).as_bytes(),
        plaintext.as_bytes(),
    )?;
    let sealed_key = key
        .as_deref()
        .map(|key| access::seal(app, store, &access::order_purpose(&id), key))
        .transpose()?;
    let sealed_answers = (!answers.is_empty())
        .then(|| super::ask::seal_order(app, store, &id, &answers))
        .transpose()?;
    sqlx::query(
        "INSERT INTO orders
         (store_id,id,customer_hash,connection_id,reference,shared,status,chain,asset,expected_amount,
          items_json,delivery_ciphertext,created_at,expires_at,access_hash,access_ciphertext,
          answers_ciphertext,due_at)
         VALUES(?,?,?,?,?,?,'creating',?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&store.0)
    .bind(&id)
    .bind(customer)
    .bind(&connection.id)
    .bind(&reference)
    .bind(shared)
    .bind(&chain)
    .bind(asset)
    .bind(&amount)
    .bind(serde_json::to_string(&items)?)
    .bind(sealed)
    .bind(now)
    .bind(now + WINDOW_SECONDS)
    .bind(key.as_deref().map(|key| access::hash(key)))
    .bind(sealed_key)
    .bind(sealed_answers)
    .bind(
        Times::new(
            now + WINDOW_SECONDS,
            app.config.inclusion_grace_minutes,
            app.config.seen_hold_hours,
        )
        .due(Status::Creating, now),
    )
    .execute(&mut *tx)
    .await?;
    for line in &lines {
        // A renewal takes no stock: the key holds the product already. It still takes
        // a code, when the product has a pool.
        let (units, codes) = (line.units(), line.codes());
        if units == 0 && codes == 0 {
            continue;
        }
        if units > 0 {
            let n = sqlx::query(
                "UPDATE products SET reserved=reserved+?
                 WHERE store_id=? AND sku=? AND active=1
                   AND (SELECT s.available IS NULL OR s.available>=? FROM stock s
                        WHERE s.store_id=products.store_id AND s.sku=products.sku)",
            )
            .bind(units)
            .bind(&store.0)
            .bind(&line.sku)
            .bind(units)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if n != 1 {
                return Err(Error::conflict("inventory_unavailable"));
            }
        }
        if codes > 0 && !super::codes::reserve(&mut tx, store, &line.sku, codes).await? {
            return Err(Error::conflict("inventory_unavailable"));
        }
        sqlx::query("INSERT INTO allocations(store_id,order_id,sku,quantity,codes,state,seat) VALUES(?,?,?,?,?,'reserved',?)")
            .bind(&store.0)
            .bind(&id)
            .bind(&line.sku)
            .bind(units)
            .bind(codes as i64)
            .bind(line.access.is_some_and(|a| a.is_period()))
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    // Idempotent PUT happens outside the writer. A crash leaves a durable creating order for the worker.
    if let Err(error) = map(app, store, &id, &connection).await {
        abandon(app, store, &id, &connection, &error).await?;
        return Err(match error {
            MapError::Refused(_) => Error(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "orders_unavailable",
            ),
            _ => Error(axum::http::StatusCode::BAD_GATEWAY, "mapping_unavailable"),
        });
    }
    view(app, store, customer, &id, origin).await
}
/// Why an order got no payment address.
#[derive(Debug)]
pub enum MapError {
    /// The payment server takes no new orders for now: why, for the seller.
    Refused(&'static str),
    /// Its answer can't be used: there is no address on the order's network.
    Unusable,
    /// It couldn't be asked, or what it said couldn't be stored: worth another try.
    Unavailable(anyhow::Error),
}
impl From<anyhow::Error> for MapError {
    fn from(error: anyhow::Error) -> Self {
        match error
            .downcast_ref::<client::Rejection>()
            .and_then(client::Rejection::refusal)
        {
            Some(reason) => Self::Refused(reason),
            None => Self::Unavailable(error),
        }
    }
}
impl From<sqlx::Error> for MapError {
    fn from(error: sqlx::Error) -> Self {
        Self::Unavailable(error.into())
    }
}
/// The addresses by chain of a reference's `destinations`. They may differ between chains.
fn destinations(mapping: &Value) -> Option<BTreeMap<String, String>> {
    let mut addresses = BTreeMap::new();
    for destination in mapping["destinations"].as_array()? {
        let chain = destination["chain"].as_str()?;
        let address = destination["address"].as_str()?;
        let valid = (1..=128).contains(&chain.len())
            && !chain.chars().any(char::is_control)
            && address.len() == 42
            && address.starts_with("0x")
            && address[2..].bytes().all(|b| b.is_ascii_hexdigit());
        if !valid
            || addresses
                .insert(chain.to_string(), address.to_ascii_lowercase())
                .is_some()
        {
            return None;
        }
    }
    Some(addresses)
}
/// Gives a `creating` order its payment addresses, every one the payment server returns.
pub async fn map(
    app: &App,
    store: &StoreId,
    id: &str,
    connection: &client::Connection,
) -> std::result::Result<(), MapError> {
    let r=sqlx::query("SELECT reference,chain,customer_hash,items_json FROM orders WHERE store_id=? AND id=? AND status='creating'").bind(&store.0).bind(id).fetch_one(&app.db).await?;
    let mapping = client::call(
        app,
        &connection.origin,
        &connection.token,
        reqwest::Method::PUT,
        &format!("/v1/references/{}", r.get::<&str, _>("reference")),
        None,
    )
    .await?;
    let addresses = destinations(&mapping)
        .filter(|a| a.contains_key(r.get::<&str, _>("chain")))
        .ok_or(MapError::Unusable)?;
    let mut tx = crate::db::write(&app.db).await?;
    let n = sqlx::query(
        "UPDATE orders SET status='awaiting_payment'
         WHERE store_id=? AND id=? AND status='creating' AND expires_at>?",
    )
    .bind(&store.0)
    .bind(id)
    .bind(crate::time::now())
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n != 1 {
        return Err(anyhow::anyhow!("order no longer creating").into());
    }
    for (chain, address) in &addresses {
        sqlx::query("INSERT INTO order_addresses(store_id,order_id,chain,address) VALUES(?,?,?,?)")
            .bind(&store.0)
            .bind(id)
            .bind(chain)
            .bind(address)
            .execute(&mut *tx)
            .await?;
    }
    // Only this order's lines leave the bag. Other payment groups stay in it.
    sqlx::query(
        "DELETE FROM carts WHERE store_id=? AND customer_hash=?
         AND sku IN (SELECT json_extract(value,'$.sku') FROM json_each(?))",
    )
    .bind(&store.0)
    .bind(r.get::<Vec<u8>, _>("customer_hash"))
    .bind(r.get::<String, _>("items_json"))
    .execute(&mut *tx)
    .await?;
    // The server takes orders again.
    sqlx::query("UPDATE connections SET refusal=NULL WHERE store_id=? AND id=?")
        .bind(&store.0)
        .bind(&connection.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
/// Ends a `creating` order that gets no address: it is `failed`, its stock goes back on
/// sale, and a refusal of the payment server is kept for the seller's status line.
pub async fn abandon(
    app: &App,
    store: &StoreId,
    id: &str,
    connection: &client::Connection,
    error: &MapError,
) -> anyhow::Result<()> {
    let mut tx = crate::db::write(&app.db).await?;
    let n = sqlx::query(
        "UPDATE orders SET status='failed',due_at=NULL
         WHERE store_id=? AND id=? AND status='creating'",
    )
    .bind(&store.0)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 1 {
        super::inventory::transition(&mut tx, store, id, false).await?;
    }
    if let MapError::Refused(reason) = error {
        sqlx::query("UPDATE connections SET refusal=?,refused_at=? WHERE store_id=? AND id=?")
            .bind(reason)
            .bind(crate::time::now())
            .bind(&store.0)
            .bind(&connection.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    tracing::warn!(
        worker = "commerce",
        operation = "map",
        ?error,
        "order got no payment address"
    );
    Ok(())
}
/// What one unit of an order's line costs in `asset`, in its smallest unit.
pub fn unit_amount<'a>(item: &'a Value, asset: &str) -> Option<&'a str> {
    item["amounts"][asset].as_str()
}
/// An order's lines as they are shown: each with what one costs in the order's token alone.
fn priced(items: &str, asset: &str) -> serde_json::Result<Vec<Value>> {
    let mut items: Vec<Value> = serde_json::from_str(items)?;
    for item in &mut items {
        let unit = json!(unit_amount(item, asset));
        if let Some(item) = item.as_object_mut() {
            item.remove("amounts");
            item.insert("unit_amount".into(), unit);
        }
    }
    Ok(items)
}
/// What an order's lines cost together in each token that pays for all of them.
fn totals(items: &str) -> anyhow::Result<BTreeMap<String, String>> {
    let items: Vec<Value> = serde_json::from_str(items)?;
    let mut totals = BTreeMap::new();
    let Some(assets) = items.first().and_then(|item| item["amounts"].as_object()) else {
        return Ok(totals);
    };
    'assets: for asset in assets.keys() {
        let mut total = num_bigint::BigUint::default();
        for item in &items {
            let Some(unit) = unit_amount(item, asset) else {
                continue 'assets;
            };
            let quantity = u32::try_from(item["quantity"].as_u64().unwrap_or_default())?;
            total = super::amount::add(total, super::amount::multiply(unit, quantity)?)?;
        }
        totals.insert(asset.clone(), total.to_string());
    }
    Ok(totals)
}
/// The tokens an order nobody has paid yet can be paid with, each with its amount: what it
/// asked for before in it, else its price. Only on networks the order has an address on, and
/// none once a payment is under way or the window has ended.
async fn payment_options(
    db: &mut sqlx::SqliteConnection,
    store: &StoreId,
    id: &str,
) -> Result<BTreeMap<String, String>> {
    let Some(items) = sqlx::query_scalar::<_, String>(
        "SELECT items_json FROM orders o WHERE store_id=? AND id=?
           AND status='awaiting_payment' AND expires_at>?
           AND NOT EXISTS(SELECT 1 FROM payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
           AND NOT EXISTS(SELECT 1 FROM stray_payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)",
    )
    .bind(&store.0)
    .bind(id)
    .bind(crate::time::now())
    .fetch_optional(&mut *db)
    .await?
    else {
        return Ok(BTreeMap::new());
    };
    let chains: Vec<String> =
        sqlx::query_scalar("SELECT chain FROM order_addresses WHERE store_id=? AND order_id=?")
            .bind(&store.0)
            .bind(id)
            .fetch_all(&mut *db)
            .await?;
    let mut options = totals(&items)?;
    options
        .retain(|asset, _| super::catalog::asset(asset).is_ok_and(|chain| chains.contains(&chain)));
    for (asset, amount) in sqlx::query_as::<_, (String, String)>(
        "SELECT asset,amount FROM order_quotes WHERE store_id=? AND order_id=?",
    )
    .bind(&store.0)
    .bind(id)
    .fetch_all(&mut *db)
    .await?
    {
        options.insert(asset, amount);
    }
    Ok(options)
}
/// Lets the buyer pay an order with another token or on another network, for as long as
/// nothing has been paid. It keeps its address, its window, and what its lines cost when it
/// was made. The amounts it asked for before stay its own, so a payment already on its way
/// isn't lost ([`super::payment`]).
pub async fn pay_with(
    app: &App,
    store: &StoreId,
    customer: &[u8],
    id: &str,
    asset: &str,
    origin: &str,
) -> Result<Value> {
    let mut tx = crate::db::write(&app.db).await?;
    let order = sqlx::query(
        "SELECT o.asset,o.reference,o.shared,c.view_json FROM orders o
         JOIN connections c ON c.store_id=o.store_id AND c.id=o.connection_id
         WHERE o.store_id=? AND o.id=? AND o.customer_hash=?",
    )
    .bind(&store.0)
    .bind(id)
    .bind(customer)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::not_found)?;
    if order.get::<&str, _>("asset") != asset {
        let options = payment_options(&mut tx, store, id).await?;
        if options.is_empty() {
            return Err(Error::conflict("payment_started"));
        }
        let price = options
            .get(asset)
            .ok_or_else(|| Error::bad("unsupported_asset"))?;
        let asked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM order_quotes WHERE store_id=? AND order_id=? AND asset=?)",
        )
        .bind(&store.0)
        .bind(id)
        .bind(asset)
        .fetch_one(&mut *tx)
        .await?;
        let amount = if asked || !order.get::<bool, _>("shared") {
            price.clone()
        } else {
            let decimals = client::decimals(&serde_json::from_str(order.get("view_json"))?)
                .get(asset)
                .copied()
                .ok_or_else(|| Error::bad("unsupported_asset"))?;
            address::free(
                &mut tx,
                app,
                store,
                order.get("reference"),
                asset,
                (price, decimals),
            )
            .await?
            .ok_or_else(|| Error::conflict("amount_unavailable"))?
        };
        sqlx::query(
            "UPDATE orders SET chain=?,asset=?,expected_amount=? WHERE store_id=? AND id=?",
        )
        .bind(super::catalog::asset(asset)?)
        .bind(asset)
        .bind(amount)
        .bind(&store.0)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    view(app, store, customer, id, origin).await
}
/// Orders the storefront lists, at most.
const LISTED: i64 = 50;
/// The customer's orders, newest first: those they placed, and those delivered to the key
/// their bag names, so whoever moves to another device with their key finds what they
/// bought.
pub async fn list(app: &App, store: &StoreId, customer: &[u8]) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT id,status,created_at,expires_at,asset,expected_amount,items_json,connection_id
         FROM orders WHERE store_id=?1 AND customer_hash=?2
         UNION
         SELECT id,status,created_at,expires_at,asset,expected_amount,items_json,connection_id
         FROM orders WHERE store_id=?1 AND status='delivered' AND access_hash=
            (SELECT access_hash FROM customers WHERE store_id=?1 AND id_hash=?2)
         ORDER BY created_at DESC,id LIMIT ?3",
    )
    .bind(&store.0)
    .bind(customer)
    .bind(LISTED)
    .fetch_all(&app.db)
    .await?;
    let mut shown: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for r in sqlx::query("SELECT id,view_json FROM connections WHERE store_id=?")
        .bind(&store.0)
        .fetch_all(&app.db)
        .await?
    {
        let view: Value = serde_json::from_str(r.get("view_json"))?;
        shown.insert(r.get("id"), crate::payroof::client::display_assets(&view));
    }
    rows.iter()
        .map(|r| {
            let asset: String = r.get("asset");
            let display = shown
                .get(r.get::<&str, _>("connection_id"))
                .and_then(|assets| assets.iter().find(|a| a["id"] == asset.as_str()));
            Ok(json!({
                "id": r.get::<String,_>("id"), "status": r.get::<String,_>("status"),
                "created_at": crate::time::rfc(r.get("created_at")),
                "expires_at": crate::time::rfc(r.get("expires_at")),
                "items": priced(r.get("items_json"), &asset)?,
                "asset_display": display, "asset": asset,
                "amount": r.get::<String,_>("expected_amount"),
            }))
        })
        .collect()
}
/// An order as its customer sees it, or once delivered, whoever's bag names the key it
/// granted access to. `origin` is the address the request came to, which the links to its
/// products' media are made on.
pub async fn view(
    app: &App,
    store: &StoreId,
    customer: &[u8],
    id: &str,
    origin: &str,
) -> Result<Value> {
    // The address is the one on the order's own network.
    let r = sqlx::query(
        "SELECT o.*,a.address FROM orders o LEFT JOIN order_addresses a
           ON a.store_id=o.store_id AND a.order_id=o.id AND a.chain=o.chain
         WHERE o.store_id=?1 AND o.id=?3 AND (o.customer_hash=?2
           OR o.status='delivered' AND o.access_hash=
              (SELECT access_hash FROM customers WHERE store_id=?1 AND id_hash=?2))",
    )
    .bind(&store.0)
    .bind(customer)
    .bind(id)
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(Error::not_found)?;
    let mut paid = num_bigint::BigUint::default();
    for a in sqlx::query_scalar::<_, String>(
        "SELECT amount FROM payments WHERE store_id=? AND order_id=?",
    )
    .bind(&store.0)
    .bind(id)
    .fetch_all(&app.db)
    .await?
    {
        paid = crate::commerce::amount::add(paid, crate::commerce::amount::atomic(&a)?)?;
    }
    let expected = crate::commerce::amount::atomic(r.get("expected_amount"))?;
    let remaining = if expected > paid {
        &expected - &paid
    } else {
        Default::default()
    };
    let mut value = json!({
        "paid": paid.to_string(), "remaining": remaining.to_string(),
        "id": id, "status": r.get::<String,_>("status"),
        "chain": r.get::<String,_>("chain"),
        "asset": r.get::<String,_>("asset"),
        "amount": r.get::<String,_>("expected_amount"),
        "address": r.get::<Option<String>,_>("address"),
        // Told from other payments to that address by its exact amount alone.
        "exact": r.get::<bool,_>("shared"),
        "items": priced(r.get("items_json"), r.get("asset"))?,
        "expires_at": crate::time::rfc(r.get("expires_at")),
        "transaction": r.get::<Option<String>,_>("transaction_id")
    });
    // An order keeps the display metadata of its own (possibly retired)
    // connection, not a newer integration or a guessed token decimal count.
    let view: String =
        sqlx::query_scalar("SELECT view_json FROM connections WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(r.get::<String, _>("connection_id"))
            .fetch_one(&app.db)
            .await?;
    let assets = crate::payroof::client::display_assets(&serde_json::from_str::<Value>(&view)?);
    value["asset_display"] = assets
        .iter()
        .find(|asset| asset["id"] == value["asset"])
        .cloned()
        .unwrap_or(Value::Null);
    // What else it can be paid with, for whoever placed it.
    let mut options = Vec::new();
    if r.get::<&[u8], _>("customer_hash") == customer {
        let mut db = app.db.acquire().await?;
        for (asset, amount) in payment_options(&mut db, store, id).await? {
            if let Some(display) = assets.iter().find(|a| a["id"] == asset.as_str()) {
                options.push(json!({"asset": asset, "amount": amount, "asset_display": display}));
            }
        }
    }
    value["payment_options"] = Value::Array(options);
    // What reached the address in another token or on another network, shown as the
    // order's own payments are: exact, with the display of the token when it is known.
    // Confirmed, it is for the merchant to refund.
    let mut stray = Vec::new();
    for t in sqlx::query(
        "SELECT chain,asset,amount,confirmed FROM stray_payments
         WHERE store_id=? AND order_id=? ORDER BY rowid",
    )
    .bind(&store.0)
    .bind(id)
    .fetch_all(&app.db)
    .await?
    {
        let asset: String = t.get("asset");
        stray.push(json!({
            "chain": t.get::<String,_>("chain"),
            "amount": t.get::<String,_>("amount"),
            "confirmed": t.get::<bool,_>("confirmed"),
            "asset_display": assets.iter().find(|a| a["id"] == asset.as_str()).cloned(),
            "asset": asset,
        }));
    }
    value["stray"] = Value::Array(stray);
    // Each line shows its product's current first photo, when the product has one.
    let photos = sqlx::query(
        "SELECT p.sku,o.images_json FROM json_each(?2) i
         JOIN products p ON p.store_id=?1 AND p.sku=json_extract(i.value,'$.sku')
         JOIN products o ON o.store_id=?1 AND o.sku=COALESCE(p.parent,p.sku)",
    )
    .bind(&store.0)
    .bind(r.get::<String, _>("items_json"))
    .fetch_all(&app.db)
    .await?;
    if let Some(items) = value["items"].as_array_mut() {
        let links = crate::media::Links::new(app, store, origin.into()).await?;
        let paths = super::pages::paths(app, store).await?;
        for item in items {
            // Where it is read about now, while the store has it.
            let product = item["parent"].as_str().or(item["sku"].as_str());
            item["path"] = json!(product.and_then(|sku| paths.get(sku)));
            let image = photos
                .iter()
                .find(|p| item["sku"] == p.get::<String, _>("sku"))
                .and_then(|p| serde_json::from_str::<Vec<String>>(p.get("images_json")).ok())
                .and_then(|images| {
                    links
                        .public(&images)
                        .into_iter()
                        .find(|m| m["type"] == "image")
                });
            item["image"] = image.unwrap_or(Value::Null);
        }
    }
    // The buyer's answers (a postal address, say), with the line they belong to: only for
    // whoever gave them, since a key may be known to the app or site that checks it.
    let answers = if r.get::<&[u8], _>("customer_hash") == customer {
        super::ask::of_order(app, store, id).await?
    } else {
        Default::default()
    };
    if let Some(items) = value["items"].as_array_mut() {
        for item in items {
            if let Some(answered) = item["sku"].as_str().and_then(|sku| answers.get(sku)) {
                item["answers"] = serde_json::to_value(answered)?;
            }
        }
    }
    if r.get::<String, _>("status") == "delivered" {
        let plain = crate::crypto::open(
            &app.master,
            aad(store, id).as_bytes(),
            r.get("delivery_ciphertext"),
        )?;
        let mut delivery: Vec<String> = serde_json::from_slice(&plain)?;
        // A product with a pool delivers a code per unit in place of its text, which is
        // shown beside them as the item's instructions.
        let codes = super::codes::of_order(app, store, id).await?;
        let mut at = 0;
        if let Some(items) = value["items"].as_array_mut() {
            for item in items {
                let access = item["access"]
                    .as_str()
                    .map(|a| access::Access::try_from(a.to_string()))
                    .transpose()?;
                let quantity = u32::try_from(item["quantity"].as_u64().unwrap_or(0))
                    .map_err(|_| Error::internal())?;
                let kind = super::catalog::Kind::stored(item["kind"].as_str().unwrap_or_default());
                let copies = super::codes::copies(kind, quantity, access);
                if let Some(given) = item["sku"].as_str().and_then(|sku| codes.get(sku)) {
                    if given.len() != copies || at + copies > delivery.len() {
                        return Err(Error::internal());
                    }
                    if !delivery[at].is_empty() {
                        item["instructions"] = Value::String(delivery[at].clone());
                    }
                    delivery.splice(at..at + copies, given.iter().cloned());
                }
                at += copies;
            }
        }
        value["delivery"] = serde_json::to_value(delivery)?;
        if let Some(items) = value["items"].as_array_mut() {
            let key = r.get::<Option<Vec<u8>>, _>("access_hash");
            files(app, store, key.as_deref(), items, origin).await?;
        }
        // The key the order granted access to: what an app or site checks.
        if let Some(sealed) = r.get::<Option<String>, _>("access_ciphertext") {
            let key = access::open(app, store, &access::order_purpose(id), &sealed)?;
            value["access"] = Value::String(key.to_string());
        }
    }
    Ok(value)
}
/// Adds to each delivered item the files of its product, as links that last a while. They
/// are the ones the product has now, so whoever bought it gets its new versions too. What
/// gives access for a time, or was revoked, opens its files only while the key holds it.
async fn files(
    app: &App,
    store: &StoreId,
    key: Option<&[u8]>,
    items: &mut [Value],
    origin: &str,
) -> Result<()> {
    let now = crate::time::now();
    let expires = now + app.config.content_link_seconds;
    let held = match key {
        Some(key) => {
            let mut tx = app.db.begin().await?;
            access::held(&mut tx, store, key, now).await?
        }
        None => Default::default(),
    };
    let links = crate::media::Links::new(app, store, origin.into()).await?;
    for item in items {
        let Some(sku) = item["sku"].as_str() else {
            continue;
        };
        if item["access"].is_string() && !held.contains(sku) {
            continue;
        }
        let product = item["parent"].as_str().unwrap_or(sku);
        let Some(row) = sqlx::query(
            "SELECT sku,source_revision,files_ciphertext FROM products
             WHERE store_id=? AND sku=? AND files_ciphertext IS NOT NULL",
        )
        .bind(&store.0)
        .bind(product)
        .fetch_optional(&app.db)
        .await?
        else {
            continue;
        };
        item["files"] = crate::source::files_of(app, store, &row)?
            .iter()
            .filter_map(|reference| links.view(reference, expires))
            .collect();
    }
    Ok(())
}
