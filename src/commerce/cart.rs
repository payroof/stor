//! The bag: what a customer is buying, grouped into the payments it takes.
use super::{
    ask::{self, Question},
    catalog::Kind,
    codes,
};
use crate::{
    App,
    http::error::{Error, Result},
    stores::StoreId,
};
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::BTreeMap;
/// Most units one line holds, and most of a gift, which is sold by its smallest amount.
const UNITS_MAX: u32 = 100;
const GIFT_MAX: u32 = 10_000;
#[derive(Clone, Deserialize, Serialize)]
pub struct Line {
    pub sku: String,
    /// The product it is an option or a place of, if it is one.
    pub parent: Option<String>,
    pub title: String,
    pub kind: Kind,
    /// Units, or periods of a product with a period.
    pub quantity: u32,
    pub payments: Vec<super::catalog::Payment>,
    /// The price of one as the merchant wrote it, without its unit.
    pub listed: String,
    /// Units that can be bought now: none once the product is sold out or delisted. None:
    /// no limit.
    pub available: Option<i64>,
    /// What buying it grants the bag's access key.
    pub access: Option<super::access::Access>,
    /// The bag's key holds this product already: buying it again renews its period.
    pub renewal: bool,
    /// Whether the product's sale window is open now (see `products.sale_from`).
    pub on_sale: bool,
    /// When the window opens, if it hasn't yet (Unix seconds).
    pub sale_from: Option<i64>,
    /// The free codes of the product's pool, when it has one.
    pub pooled: Option<i64>,
    /// What the product asks before it is bought, and the answers kept for them (one per
    /// question, empty when none was given or the questions changed since).
    pub questions: Vec<Question>,
    pub answers: Vec<String>,
}
impl Line {
    /// The units of stock the line takes: its quantity, or for a product with a period
    /// one unit (its quantity counts periods), and none to renew it.
    pub fn units(&self) -> i64 {
        match self.access {
            Some(access) if access.is_period() => i64::from(!self.renewal),
            _ => i64::from(self.quantity),
        }
    }
    /// The deliveries the line makes: one per unit, or one for the purchase of a
    /// product with a period.
    pub fn copies(&self) -> usize {
        codes::copies(self.kind, self.quantity, self.access)
    }
    /// The codes the line holds from its product's pool, if it has one.
    pub fn codes(&self) -> usize {
        if self.pooled.is_some() {
            self.copies()
        } else {
            0
        }
    }
    /// Whether the whole line can be bought now: its units are in stock and its codes
    /// free (a renewal takes no unit, but still a code).
    pub fn in_stock(&self) -> bool {
        self.available.is_none_or(|left| self.units() <= left)
            && self.codes() as i64 <= self.pooled.unwrap_or(i64::MAX)
    }
    /// Whether every required question has an answer.
    pub fn answered(&self) -> bool {
        self.questions
            .iter()
            .zip(&self.answers)
            .all(|(q, a)| !q.required || !a.is_empty())
    }
}
/// The assets every line accepts, each with the total for all lines in it.
pub fn intersection(lines: &[&Line]) -> anyhow::Result<BTreeMap<String, String>> {
    let Some(first) = lines.first() else {
        return Ok(BTreeMap::new());
    };
    let mut totals = BTreeMap::new();
    for option in &first.payments {
        let mut total = BigUint::default();
        let mut common = true;
        for line in lines {
            if let Some(p) = line.payments.iter().find(|p| p.asset == option.asset) {
                total =
                    super::amount::add(total, super::amount::multiply(&p.amount, line.quantity)?)?;
            } else {
                common = false;
                break;
            }
        }
        if common {
            totals.insert(option.asset.clone(), total.to_string());
        }
    }
    anyhow::ensure!(!totals.is_empty(), "incompatible payment options");
    Ok(totals)
}
/// Lines that can be paid together, and what they can be paid with.
pub struct Group<'a> {
    pub lines: Vec<&'a Line>,
    pub totals: BTreeMap<String, String>,
}
/// One order is paid with one asset, so a bag whose lines share none is split into as
/// few payments as a greedy cover finds: each takes the asset most of the remaining
/// lines accept (ties go to the first asset in order), with every line that accepts it.
pub fn groups(lines: &[Line]) -> anyhow::Result<Vec<Group<'_>>> {
    let mut remaining: Vec<&Line> = lines.iter().collect();
    let mut groups = Vec::new();
    while !remaining.is_empty() {
        let mut counts = BTreeMap::<&str, usize>::new();
        for line in &remaining {
            for payment in &line.payments {
                *counts.entry(payment.asset.as_str()).or_default() += 1;
            }
        }
        let mut best: Option<(&str, usize)> = None;
        for (asset, count) in counts {
            if best.is_none_or(|(_, most)| count > most) {
                best = Some((asset, count));
            }
        }
        let (asset, _) = best.ok_or_else(|| anyhow::anyhow!("line without payment options"))?;
        let asset = asset.to_owned();
        let (members, rest): (Vec<&Line>, Vec<&Line>) = remaining
            .into_iter()
            .partition(|line| line.payments.iter().any(|p| p.asset == asset));
        groups.push(Group {
            totals: intersection(&members)?,
            lines: members,
        });
        remaining = rest;
    }
    Ok(groups)
}
pub async fn lines(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    customer: &[u8],
) -> Result<Vec<Line>> {
    let rows = sqlx::query(
        "SELECT c.sku,c.quantity,c.answers_ciphertext,c.questions_hash,p.parent,p.title,p.kind,
                t.payments_json,t.amount,p.active,p.access,o.sale_from,
                COALESCE(p.sale_until,o.sale_until) AS sale_until,o.questions_json,
                s.available,s.pooled
         FROM carts c JOIN products p ON p.store_id=c.store_id AND p.sku=c.sku
         JOIN products o ON o.store_id=p.store_id AND o.sku=COALESCE(p.parent,p.sku)
         JOIN prices t ON t.store_id=o.store_id AND t.sku=o.sku AND t.tier=p.tier
         JOIN stock s ON s.store_id=p.store_id AND s.sku=p.sku
         WHERE c.store_id=? AND c.customer_hash=? ORDER BY c.sku",
    )
    .bind(&store.0)
    .bind(customer)
    .fetch_all(&mut **tx)
    .await?;
    let held = match key(tx, store, customer).await? {
        Some(key) => super::access::held(tx, store, &key, crate::time::now()).await?,
        None => Default::default(),
    };
    let view: Option<String> = sqlx::query_scalar(
        "SELECT view_json FROM connections WHERE store_id=? AND status='active'",
    )
    .bind(&store.0)
    .fetch_optional(&mut **tx)
    .await?;
    let decimals = match view {
        Some(raw) => crate::payroof::client::decimals(
            &serde_json::from_str(&raw).map_err(|_| Error::internal())?,
        ),
        None => Default::default(),
    };
    let now = crate::time::now();
    let mut lines = Vec::new();
    for r in rows {
        let q: i64 = r.get("quantity");
        let payments = super::catalog::persisted_payments(r.get("payments_json"), &decimals)?;
        if !(1..=i64::from(GIFT_MAX)).contains(&q) {
            return Err(Error::internal());
        }
        for p in &payments {
            super::amount::multiply(&p.amount, q as u32)?;
        }
        let (from, until) = (
            r.get::<Option<i64>, _>("sale_from"),
            r.get::<Option<i64>, _>("sale_until"),
        );
        let on_sale = on_sale(from, until, now);
        // A line another customer's order sold out, or whose sale ended, stays in the bag,
        // marked, so the rest of the bag can still be seen and bought.
        let available = if r.get::<bool, _>("active") && on_sale {
            r.get::<Option<i64>, _>("available")
        } else {
            Some(0)
        };
        let questions: Vec<Question> =
            serde_json::from_str(r.get("questions_json")).map_err(|_| Error::internal())?;
        let sku: String = r.get("sku");
        // Answers belong to the questions they answered: a changed set voids them.
        let answers = match (
            r.get::<Option<String>, _>("answers_ciphertext"),
            r.get::<Option<Vec<u8>>, _>("questions_hash"),
        ) {
            (Some(sealed), Some(hash)) if hash == ask::fingerprint(&questions) => {
                let plain = crate::crypto::open(
                    &app.master,
                    ask::line_purpose(store, customer, &sku).as_bytes(),
                    &sealed,
                )?;
                serde_json::from_slice(&plain).map_err(|_| Error::internal())?
            }
            _ => vec![String::new(); questions.len()],
        };
        let access = r
            .get::<Option<String>, _>("access")
            .map(super::access::Access::try_from)
            .transpose()
            .map_err(|_| Error::internal())?;
        lines.push(Line {
            renewal: access.is_some() && held.contains(&sku),
            sku,
            parent: r.get("parent"),
            title: r.get("title"),
            kind: Kind::stored(r.get("kind")),
            quantity: q as u32,
            payments,
            listed: r.get("amount"),
            available,
            access,
            on_sale,
            sale_from: from.filter(|from| *from > now),
            pooled: r.get("pooled"),
            questions,
            answers,
        });
    }
    Ok(lines)
}
/// The hash of the access key the customer's bag buys for, if it names one.
pub async fn key(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    customer: &[u8],
) -> Result<Option<Vec<u8>>> {
    Ok(
        sqlx::query_scalar("SELECT access_hash FROM customers WHERE store_id=? AND id_hash=?")
            .bind(&store.0)
            .bind(customer)
            .fetch_optional(&mut **tx)
            .await?
            .flatten(),
    )
}
/// Makes `key` the one the customer's bag buys for (None: Stor issues one at checkout). A key
/// opens what it holds in `devices_per_key` browsers at a time: the ones that named it
/// first make room for a new one, so a key passed around keeps nobody in for long. What
/// a customer bought here stays theirs whatever the bag's key is.
pub async fn name_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    app: &App,
    store: &StoreId,
    customer: &[u8],
    key: Option<&str>,
) -> Result<()> {
    let sealed = key
        .map(|key| super::access::seal(app, store, &super::access::customer_purpose(customer), key))
        .transpose()?;
    let hash = key.map(super::access::hash);
    sqlx::query(
        "UPDATE customers SET access_hash=?,access_ciphertext=?,access_at=?
         WHERE store_id=? AND id_hash=?",
    )
    .bind(&hash)
    .bind(sealed)
    .bind(hash.is_some().then(crate::time::now))
    .bind(&store.0)
    .bind(customer)
    .execute(&mut **tx)
    .await?;
    if let Some(hash) = hash {
        sqlx::query(
            "UPDATE customers SET access_hash=NULL,access_ciphertext=NULL,access_at=NULL
             WHERE store_id=?1 AND id_hash IN (
                SELECT id_hash FROM customers
                WHERE store_id=?1 AND access_hash=?2 AND id_hash<>?3
                ORDER BY access_at DESC,rowid DESC LIMIT -1 OFFSET ?4)",
        )
        .bind(&store.0)
        .bind(hash)
        .bind(customer)
        .bind(app.config.devices_per_key - 1)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
/// Sets or forgets the bag's access key, then shows the bag.
pub async fn set_key(
    app: &App,
    store: &StoreId,
    customer: &[u8],
    key: Option<&str>,
) -> Result<Value> {
    if key.is_some_and(|key| !super::access::valid_key(key)) {
        return Err(Error::bad("invalid_access_key"));
    }
    let mut tx = crate::db::write(&app.db).await?;
    name_key(&mut tx, app, store, customer, key).await?;
    tx.commit().await?;
    view(app, store, customer).await
}
/// Whether a sale window (`from`, `until`) is open at `now`.
pub fn on_sale(from: Option<i64>, until: Option<i64>, now: i64) -> bool {
    from.is_none_or(|from| from <= now) && until.is_none_or(|until| until > now)
}
pub async fn view(app: &App, store: &StoreId, customer: &[u8]) -> Result<Value> {
    let mut tx = app.db.begin().await?;
    let lines = lines(app, &mut tx, store, customer).await?;
    let sealed: Option<String> = sqlx::query_scalar(
        "SELECT access_ciphertext FROM customers WHERE store_id=? AND id_hash=?",
    )
    .bind(&store.0)
    .bind(customer)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    tx.commit().await?;
    let key = sealed
        .map(|sealed| {
            super::access::open(
                app,
                store,
                &super::access::customer_purpose(customer),
                &sealed,
            )
        })
        .transpose()?;
    let paths = super::pages::paths(app, store).await?;
    let mut items = Vec::new();
    for line in &lines {
        let mut payments = Vec::new();
        for payment in &line.payments {
            let total = super::amount::multiply(&payment.amount, line.quantity)?;
            payments.push(json!({
                "asset": payment.asset, "unit_amount": payment.amount,
                "line_total": total.to_string()
            }));
        }
        items.push(json!({
            "id": line.sku, "sku": line.sku, "parent": line.parent, "title": line.title,
            "kind": line.kind,
            "path": paths.get(line.parent.as_ref().unwrap_or(&line.sku)),
            "quantity": line.quantity, "available": line.available,
            "access": line.access, "renewal": line.renewal,
            "on_sale": line.on_sale,
            "on_sale_from": line.sale_from.map(crate::time::rfc),
            "questions": line.questions, "answers": line.answers,
            "answered": line.answered(),
            "payment_options": payments
        }));
    }
    // Only what can be bought now is grouped into payments.
    let buyable: Vec<Line> = lines
        .iter()
        .filter(|l| l.on_sale && l.in_stock())
        .cloned()
        .collect();
    let groups: Vec<Value> = groups(&buyable)
        .map_err(|_| Error::internal())?
        .iter()
        .map(|group| {
            json!({
                "skus": group.lines.iter().map(|line| &line.sku).collect::<Vec<_>>(),
                "payment_options": group.totals.iter()
                    .map(|(asset, amount)| json!({"asset": asset, "amount": amount}))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    Ok(json!({"items": items, "groups": groups, "access": key.as_deref().map(String::as_str)}))
}
/// Most lines a bag has.
pub const LINES_MAX: usize = 50;
/// What a request does to the bag.
pub enum Change<'a> {
    /// Each of these holds `quantity` from now on, and with `answers` keeps the buyer's
    /// answers to its questions: all of them, or none when one can't be had.
    Put {
        skus: &'a [String],
        quantity: u32,
        answers: Option<&'a [String]>,
    },
    Remove(&'a str),
    Clear,
}
/// Changes the bag, then shows it. A line put in must end up on sale, answered and in
/// stock.
pub async fn change(
    app: &App,
    store: &StoreId,
    customer: &[u8],
    change: Change<'_>,
) -> Result<Value> {
    let mut tx = crate::db::write(&app.db).await?;
    let creating:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE store_id=? AND customer_hash=? AND status='creating')").bind(&store.0).bind(customer).fetch_one(&mut *tx).await?;
    if creating {
        return Err(Error::conflict("checkout_in_progress"));
    }
    match change {
        Change::Put {
            skus,
            quantity,
            answers,
        } => {
            if !(1..=GIFT_MAX).contains(&quantity) {
                return Err(Error::bad("invalid_quantity"));
            }
            if !(1..=LINES_MAX).contains(&skus.len()) {
                return Err(Error::bad("invalid_items"));
            }
            for sku in skus {
                put(app, &mut tx, store, customer, sku, quantity, answers).await?;
            }
            let lines = lines(app, &mut tx, store, customer).await?;
            if lines.len() > LINES_MAX {
                return Err(Error::conflict("cart_limit"));
            }
            // What a line needs (answers, more than is left) can't be put in the bag.
            // Other lines don't matter here.
            for line in lines.iter().filter(|l| skus.contains(&l.sku)) {
                if !line.answered() {
                    return Err(Error::conflict("answers_required"));
                }
                if !line.in_stock() {
                    return Err(Error::conflict("inventory_unavailable"));
                }
            }
        }
        Change::Remove(sku) => {
            sqlx::query("DELETE FROM carts WHERE store_id=? AND customer_hash=? AND sku=?")
                .bind(&store.0)
                .bind(customer)
                .bind(sku)
                .execute(&mut *tx)
                .await?;
        }
        Change::Clear => {
            sqlx::query("DELETE FROM carts WHERE store_id=? AND customer_hash=?")
                .bind(&store.0)
                .bind(customer)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    view(app, store, customer).await
}
/// Writes one line.
async fn put(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    customer: &[u8],
    sku: &str,
    quantity: u32,
    answers: Option<&[String]>,
) -> Result<()> {
    super::seats::open(tx, store, sku).await?;
    let product = sqlx::query(
        "SELECT p.kind,p.choice,o.questions_json,o.sale_from,
                COALESCE(p.sale_until,o.sale_until) AS sale_until FROM products p
         JOIN products o ON o.store_id=p.store_id AND o.sku=COALESCE(p.parent,p.sku)
         WHERE p.store_id=? AND p.sku=? AND p.active=1 AND o.active=1",
    )
    .bind(&store.0)
    .bind(sku)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(Error::not_found)?;
    // A product with choices is bought by one of them.
    if !product.get::<&str, _>("choice").is_empty() {
        return Err(Error::bad("choice_required"));
    }
    // A post is bought once, and a gift may be as large as one likes.
    let most = match Kind::stored(product.get("kind")) {
        Kind::Post => 1,
        kind if kind.gift() => GIFT_MAX,
        _ => UNITS_MAX,
    };
    if quantity > most {
        return Err(Error::bad("invalid_quantity"));
    }
    if !on_sale(
        product.get("sale_from"),
        product.get("sale_until"),
        crate::time::now(),
    ) {
        return Err(Error::conflict("not_on_sale"));
    }
    let questions: Vec<Question> =
        serde_json::from_str(product.get("questions_json")).map_err(|_| Error::internal())?;
    let answers = answers
        .map(|given| {
            ask::check(&questions, given).map_err(|fault| match fault {
                ask::Fault::Malformed => Error::bad("invalid_answers"),
                ask::Fault::Missing => Error::conflict("answers_required"),
            })
        })
        .transpose()?;
    sqlx::query(
        "INSERT INTO carts(store_id,customer_hash,sku,quantity) VALUES(?,?,?,?)
         ON CONFLICT(store_id,customer_hash,sku) DO UPDATE SET quantity=excluded.quantity",
    )
    .bind(&store.0)
    .bind(customer)
    .bind(sku)
    .bind(quantity)
    .execute(&mut **tx)
    .await?;
    if let Some(answers) = answers {
        // A product that asks nothing keeps nothing.
        let (sealed, bound) = if questions.is_empty() {
            (None, None)
        } else {
            (
                Some(crate::crypto::seal(
                    &app.master,
                    ask::line_purpose(store, customer, sku).as_bytes(),
                    &serde_json::to_vec(&answers)?,
                )?),
                Some(ask::fingerprint(&questions)),
            )
        };
        sqlx::query(
            "UPDATE carts SET answers_ciphertext=?,questions_hash=?
             WHERE store_id=? AND customer_hash=? AND sku=?",
        )
        .bind(sealed)
        .bind(bound)
        .bind(&store.0)
        .bind(customer)
        .bind(sku)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn line(sku: &str, quantity: u32, assets: &[(&str, &str)]) -> Line {
        Line {
            sku: sku.into(),
            parent: None,
            title: sku.into(),
            kind: Kind::Goods,
            quantity,
            payments: assets
                .iter()
                .map(|(asset, amount)| crate::commerce::catalog::Payment {
                    asset: (*asset).into(),
                    amount: (*amount).into(),
                })
                .collect(),
            listed: "1".into(),
            available: Some(100),
            access: None,
            renewal: false,
            on_sale: true,
            sale_from: None,
            pooled: None,
            questions: Vec::new(),
            answers: Vec::new(),
        }
    }
    #[test]
    fn common_assets() {
        let a = line("a", 2, &[("X", "3")]);
        assert_eq!(intersection(&[&a, &a]).unwrap()["X"], "12");
        let (y, x) = (line("a", 1, &[("Y", "3")]), line("b", 1, &[("X", "1")]));
        assert!(intersection(&[&y, &x]).is_err());
    }
    #[test]
    fn a_bag_without_a_shared_asset_splits_into_few_payments() {
        let lines = [
            line("a", 1, &[("X", "1"), ("Y", "5")]),
            line("b", 2, &[("Y", "2")]),
            line("c", 1, &[("Z", "7")]),
            line("d", 1, &[("X", "4"), ("Y", "1")]),
        ];
        let split = groups(&lines).unwrap();
        let skus: Vec<Vec<&str>> = split
            .iter()
            .map(|g| g.lines.iter().map(|l| l.sku.as_str()).collect())
            .collect();
        assert_eq!(skus, [vec!["a", "b", "d"], vec!["c"]]);
        assert_eq!(split[0].totals.len(), 1);
        assert_eq!(split[0].totals["Y"], "10");
        assert_eq!(split[1].totals["Z"], "7");
        // A bag that shares an asset stays one payment with every shared option.
        let shared = groups(&lines[..1]).unwrap();
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].totals.len(), 2);
        assert!(groups(&[]).unwrap().is_empty());
        assert!(groups(&[line("e", 1, &[])]).is_err());
    }
}
