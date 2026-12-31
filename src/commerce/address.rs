//! Where an order is paid. A product has one address of its own, made once and used by all
//! its orders, so that a hundred payments of ten cents are collected for one network fee
//! and not a hundred. Orders waiting there are told apart by their exact amount: when the
//! price itself is taken, the next asks for a hair more, in digits nobody misses. An order
//! for several products is paid to the store's common address.
//!
//! A product (or the store) may ask for an address for each order instead, which keeps
//! buyers apart at the cost of a fee for each. Then the address alone tells the order.
use super::{amount, cart::Line};
use crate::{App, http::error::Result, stores::StoreId};
use num_bigint::BigUint;
use std::collections::BTreeSet;

/// Most amounts tried at one address, and most addresses a product spreads its orders over
/// once every amount at the first is waited for.
const AMOUNTS: u32 = 1_000;
const ADDRESSES: u32 = 50;
/// The most an amount grows, as a part of the price: one hundredth.
const PART: u32 = 100;
/// The finest digit an amount differs in. Wallets and exchanges take six decimals, and
/// where a token's price needs more, six significant digits are as fine as the price is.
const PLACES: u32 = 6;

/// Where an order is paid, and how much exactly.
pub struct Payto {
    /// What the payment server knows the address by.
    pub reference: String,
    /// Other orders are paid there too.
    pub shared: bool,
    /// In the token's smallest unit.
    pub amount: String,
}

/// The amounts an order of `price` may ask for, the price first: up to a hundredth more.
/// Only the price when the token has no digits to spare.
fn amounts(price: &BigUint, decimals: u32) -> Vec<String> {
    let digits = price.to_string().len() as u32;
    let exponent = decimals
        .saturating_sub(PLACES)
        .min(digits.saturating_sub(PLACES));
    let step = BigUint::from(10u32).pow(exponent);
    let room = price / PART / &step;
    let count = u32::try_from(&room).unwrap_or(AMOUNTS).min(AMOUNTS - 1);
    (0..=count)
        .map(|n| (price + &step * n).to_string())
        .collect()
}

/// The first of the [`amounts`] for `price` free at an address: one no order there ever asked
/// for, else the one asked for longest ago, once no payment for that order can be under way
/// any more.
pub async fn free(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    app: &App,
    store: &StoreId,
    reference: &str,
    asset: &str,
    (price, decimals): (&str, u32),
) -> Result<Option<String>> {
    let amounts = serde_json::to_string(&amounts(&amount::atomic(price)?, decimals))?;
    let fresh: Option<String> = sqlx::query_scalar(
        "SELECT value FROM json_each(?4) WHERE NOT EXISTS(
           SELECT 1 FROM order_quotes WHERE store_id=?1 AND reference=?2 AND asset=?3 AND amount=value)
         LIMIT 1",
    )
    .bind(&store.0)
    .bind(reference)
    .bind(asset)
    .bind(&amounts)
    .fetch_optional(&mut **tx)
    .await?;
    if fresh.is_some() {
        return Ok(fresh);
    }
    // A payment in time can still be heard of until the hold ends.
    let config = &app.config;
    let over = crate::time::now()
        - config.inclusion_grace_minutes * 60
        - config.seen_hold_hours.max(24) * 3600;
    Ok(sqlx::query_scalar(
        "SELECT value FROM (
           SELECT value,(SELECT MAX(o.expires_at) FROM order_quotes q
             JOIN orders o ON o.store_id=q.store_id AND o.id=q.order_id
             WHERE q.store_id=?1 AND q.reference=?2 AND q.asset=?3 AND q.amount=value) AS last
           FROM json_each(?4))
         WHERE last<?5 ORDER BY last LIMIT 1",
    )
    .bind(&store.0)
    .bind(reference)
    .bind(asset)
    .bind(&amounts)
    .bind(over)
    .fetch_optional(&mut **tx)
    .await?)
}

/// Where the order `id` for these lines is paid, `price` (and the token's decimals) being
/// what they cost.
pub async fn choose(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    app: &App,
    store: &StoreId,
    lines: &[&Line],
    asset: &str,
    (price, decimals): (&str, u32),
    id: &str,
) -> Result<Payto> {
    let own = || Payto {
        reference: id.into(),
        shared: false,
        amount: price.into(),
    };
    let products: BTreeSet<&str> = lines
        .iter()
        .map(|line| line.parent.as_deref().unwrap_or(&line.sku))
        .collect();
    let apart: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM products WHERE store_id=? AND address='order'
                       AND sku IN (SELECT value FROM json_each(?)))",
    )
    .bind(&store.0)
    .bind(serde_json::to_string(&products)?)
    .fetch_one(&mut **tx)
    .await?;
    if apart {
        return Ok(own());
    }
    let slug: String = sqlx::query_scalar("SELECT slug FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&mut **tx)
        .await?;
    let first = match products.first() {
        Some(product) if products.len() == 1 => format!("{slug}.{product}"),
        _ => slug.clone(),
    };
    for n in 1..=ADDRESSES {
        let reference = if n == 1 {
            first.clone()
        } else {
            // Neither a store's name nor what follows it holds a `~` there.
            format!("{slug}~{n}{}", &first[slug.len()..])
        };
        if let Some(amount) = free(tx, app, store, &reference, asset, (price, decimals)).await? {
            return Ok(Payto {
                reference,
                shared: true,
                amount,
            });
        }
    }
    Ok(own())
}
/// Whether a reference (`shop.sku`, `shop`, or a further one of either, `shop~2.sku`) is one
/// of the addresses shared by the orders of the store `slug`.
pub fn is_shared(slug: &str, reference: &str) -> bool {
    reference
        .strip_prefix(slug)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '~']))
}
/// The product whose address a shared reference is, as its SKU. None: the store's own.
pub fn product<'a>(slug: &str, reference: &'a str) -> Option<&'a str> {
    let rest = reference.strip_prefix(slug)?;
    rest.split_once('.').map(|(_, sku)| sku)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn of(price: &str, decimals: u32) -> Vec<String> {
        amounts(&amount::atomic(price).unwrap(), decimals)
    }
    #[test]
    fn amounts_grow_by_a_hair_and_never_past_a_hundredth() {
        // Ten cents in USDC: a thousand orders at once, the dearest a tenth of a cent more.
        let cents = of("100000", 6);
        assert_eq!(cents.len(), 1000);
        assert_eq!(
            (cents[0].as_str(), cents[1].as_str(), cents[999].as_str()),
            ("100000", "100001", "100999")
        );
        // The same price in a token of 18 decimals differs in the same sixth decimal.
        let long = of("100000000000000000", 18);
        assert_eq!(long[1], "100001000000000000");
        // An amount of ether differs in its sixth significant digit: 0.00623053.
        assert_eq!(of("6230530000000000", 18)[1], "6230540000000000");
        assert_eq!(of("6230530000000000", 18).len(), 1000);
        // No digits to spare: the price alone.
        assert_eq!(of("50", 6), ["50"]);
        assert_eq!(of("25", 0), ["25"]);
    }
    #[test]
    fn a_shared_reference_is_the_stores_own() {
        assert!(is_shared("shop", "shop") && is_shared("shop", "shop.a.b.2"));
        assert!(!is_shared("shop", "shop-2.a") && !is_shared("shop", "ord_x"));
        assert_eq!(product("shop", "shop.a.b"), Some("a.b"));
        assert_eq!(product("shop", "shop~2.a.b"), Some("a.b"));
        assert_eq!(product("shop", "shop"), None);
        assert_eq!(product("shop", "shop~2"), None);
    }
}
