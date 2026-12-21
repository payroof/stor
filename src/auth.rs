//! Who a storefront request is from: the customer, by a host-only cookie.
use crate::{
    App,
    http::error::{Error, Result},
    stores::StoreId,
};
use axum::http::HeaderMap;
/// The value of the cookie `name` in the request, if present.
pub fn cookie(h: &HeaderMap, name: &str) -> Option<String> {
    h.get("cookie")?.to_str().ok()?.split(';').find_map(|s| {
        let (k, v) = s.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}
/// The customer cookie's name. Outside development the `__Host-` prefix makes browsers
/// accept it only as a secure, host-only cookie.
pub fn customer_cookie(app: &App) -> &'static str {
    if app.config.development {
        "stor_customer"
    } else {
        "__Host-stor_customer"
    }
}
/// How often a returning customer is noted as seen (see `retention`): once a day, so
/// browsing costs no write.
const SEEN_EVERY: i64 = 86_400;
/// The storefront's customer: a random ID in a host-only cookie, stored hashed.
pub async fn customer(app: &App, store: &StoreId, h: &HeaderMap) -> Result<Vec<u8>> {
    let c = cookie(h, customer_cookie(app)).ok_or_else(Error::unauthorized)?;
    let hash = crate::crypto::hash(&c);
    let seen: i64 =
        sqlx::query_scalar("SELECT seen_at FROM customers WHERE store_id=? AND id_hash=?")
            .bind(&store.0)
            .bind(&hash)
            .fetch_optional(&app.db)
            .await?
            .ok_or_else(Error::unauthorized)?;
    let now = crate::time::now();
    if now - seen >= SEEN_EVERY {
        sqlx::query("UPDATE customers SET seen_at=? WHERE store_id=? AND id_hash=?")
            .bind(now)
            .bind(&store.0)
            .bind(&hash)
            .execute(&app.db)
            .await?;
    }
    Ok(hash)
}
