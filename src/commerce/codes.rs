//! Codes: a pool of per-unit deliveries. A product whose SKU the source's Codes tab lists
//! delivers one code per unit sold (a license key, a voucher, a download link, a seat),
//! taken from the free rows (those with no order) when the payment confirms. Checkout
//! holds the codes an order will need, as it holds stock, so a paid order finds them.
//! Codes are sealed, and found by a keyed hash.
use super::catalog::Kind;
use crate::{App, stores::StoreId};
use sqlx::Row;
use std::collections::BTreeMap;

/// Longest code, in characters.
pub const MAX_LEN: usize = 500;
/// What the keyed hash of a code is made under, apart from everything else Stor derives.
const HASH_LABEL: &str = "stortop:v1:code-hash";

/// What a code is found by: keyed, because codes are often short and guessable, and
/// bound to its store.
pub fn hash(app: &App, store: &StoreId, code: &str) -> Vec<u8> {
    crate::crypto::keyed_hash(
        &app.master,
        HASH_LABEL,
        format!("{}\0{code}", store.0).as_bytes(),
    )
}
/// Binds a sealed code to its store and hash, so it can't be moved to another row.
fn aad(store: &StoreId, hash: &[u8]) -> String {
    format!("stortop:v1:{}:code:{}", store.0, hex::encode(hash))
}
pub fn seal(app: &App, store: &StoreId, hash: &[u8], code: &str) -> anyhow::Result<String> {
    crate::crypto::seal(&app.master, aad(store, hash).as_bytes(), code.as_bytes())
}
fn open(
    app: &App,
    store: &StoreId,
    hash: &[u8],
    sealed: &str,
) -> anyhow::Result<zeroize::Zeroizing<String>> {
    let plain = crate::crypto::open(&app.master, aad(store, hash).as_bytes(), sealed)?;
    Ok(zeroize::Zeroizing::new(String::from_utf8(plain.to_vec())?))
}
/// Where an order's codes are sealed.
fn order_aad(store: &StoreId, order: &str) -> String {
    format!("stortop:v1:{}:order:{order}:codes", store.0)
}

/// How many deliveries a line makes: one per unit bought, or one for the purchase of a
/// product with an access period, however many periods it covers, and of a gift, however
/// large.
pub fn copies(kind: Kind, quantity: u32, access: Option<super::access::Access>) -> usize {
    if kind.gift() || access.is_some_and(|a| a.is_period()) {
        1
    } else {
        quantity as usize
    }
}

/// Holds `count` codes of a product's pool (which all its options and places share) for an order in checkout. False when fewer
/// than that are free (after the ones held for other orders).
pub async fn reserve(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    sku: &str,
    count: usize,
) -> sqlx::Result<bool> {
    let n = sqlx::query(
        "UPDATE products SET codes_reserved=codes_reserved+?3
         WHERE store_id=?1 AND active=1
           AND sku=(SELECT COALESCE(parent,sku) FROM products WHERE store_id=?1 AND sku=?2)
           AND (SELECT pooled FROM stock s WHERE s.store_id=?1 AND s.sku=products.sku)>=?3",
    )
    .bind(&store.0)
    .bind(sku)
    .bind(count as i64)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Gives a paid order the codes its lines held in `state` (`reserved`, or `released`
/// when its window had ended): the first free ones of each product, in the tab's order.
/// They are sealed with the order, and queued to be written into the tab's Order cell.
/// False, and nothing changed, when a pool has fewer free codes than the order needs (rows
/// deleted since checkout, or filled in by hand): the order is then left to the merchant,
/// like one whose stock is gone.
pub async fn assign(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    state: &str,
) -> anyhow::Result<bool> {
    let needs = sqlx::query(
        "SELECT a.sku,a.codes,COALESCE(p.parent,p.sku) AS pool FROM allocations a
         JOIN products p ON p.store_id=a.store_id AND p.sku=a.sku
         WHERE a.store_id=? AND a.order_id=? AND a.state=? AND a.codes>0 ORDER BY a.sku",
    )
    .bind(&store.0)
    .bind(order)
    .bind(state)
    .fetch_all(&mut **tx)
    .await?;
    if needs.is_empty() {
        return Ok(true);
    }
    let mut taken: Vec<(String, Vec<u8>, String)> = Vec::new();
    // Codes each pool has given to earlier lines of this order.
    let mut given: BTreeMap<String, i64> = BTreeMap::new();
    for need in &needs {
        let (sku, pool, count): (String, String, i64) =
            (need.get("sku"), need.get("pool"), need.get("codes"));
        let skipped = given.entry(pool.clone()).or_default();
        let free = sqlx::query(
            "SELECT c.hash,c.ciphertext FROM codes c JOIN stores s ON s.id=c.store_id
             WHERE c.store_id=? AND c.sku=? AND c.order_id=''
               AND NOT EXISTS(SELECT 1 FROM code_outbox o
                              WHERE o.store_id=c.store_id AND o.hash=c.hash
                                AND (o.written_at IS NULL OR o.written_at>=s.codes_read_at))
             ORDER BY c.row LIMIT ? OFFSET ?",
        )
        .bind(&store.0)
        .bind(&pool)
        .bind(count)
        .bind(*skipped)
        .fetch_all(&mut **tx)
        .await?;
        if (free.len() as i64) < count {
            return Ok(false);
        }
        *skipped += count;
        for r in free {
            taken.push((sku.clone(), r.get("hash"), r.get("ciphertext")));
        }
    }
    let mut sealed: BTreeMap<&str, Vec<zeroize::Zeroizing<String>>> = BTreeMap::new();
    for (sku, hash, ciphertext) in &taken {
        sealed
            .entry(sku)
            .or_default()
            .push(open(app, store, hash, ciphertext)?);
        sqlx::query("INSERT INTO code_outbox(store_id,order_id,sku,hash) VALUES(?,?,?,?)")
            .bind(&store.0)
            .bind(order)
            .bind(sku)
            .bind(hash)
            .execute(&mut **tx)
            .await?;
    }
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(
        &sealed
            .iter()
            .map(|(sku, codes)| (*sku, codes.iter().map(|c| c.as_str()).collect::<Vec<_>>()))
            .collect::<BTreeMap<_, _>>(),
    )?);
    sqlx::query("UPDATE orders SET codes_ciphertext=? WHERE store_id=? AND id=?")
        .bind(crate::crypto::seal(
            &app.master,
            order_aad(store, order).as_bytes(),
            &plain,
        )?)
        .bind(&store.0)
        .bind(order)
        .execute(&mut **tx)
        .await?;
    Ok(true)
}

/// The codes an order was given, by SKU, in the order they were taken. Empty until its
/// payment confirmed, and for an order none of whose products has codes.
pub async fn of_order(
    app: &App,
    store: &StoreId,
    order: &str,
) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    let sealed: Option<String> =
        sqlx::query_scalar("SELECT codes_ciphertext FROM orders WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(order)
            .fetch_one(&app.db)
            .await?;
    let Some(sealed) = sealed else {
        return Ok(BTreeMap::new());
    };
    let plain = crate::crypto::open(&app.master, order_aad(store, order).as_bytes(), &sealed)?;
    Ok(serde_json::from_slice(&plain)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commerce::access::Access;
    #[test]
    fn a_period_is_one_delivery_and_other_products_one_per_unit() {
        let month = Access::parse("1 month").unwrap();
        assert_eq!(copies(Kind::Software, 3, month), 1);
        assert_eq!(copies(Kind::Goods, 3, None), 3);
        assert_eq!(copies(Kind::Donation, 3, None), 1);
        assert_eq!(copies(Kind::Software, 3, Some(Access::Lifetime)), 3);
    }
}
