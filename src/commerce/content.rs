//! Content: what holding something unlocks. One row of the source's Content tab is one
//! item, shown to everyone, or only to whoever holds one of the SKUs or owns one of the
//! paid orders it requires. Its words and media are sealed like a delivery. When it
//! appears and what it requires stay in the clear, to be filtered on.
use super::access;
use crate::{App, stores::StoreId};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::{BTreeMap, BTreeSet};

/// What the library's page cursors sign, apart from everything else Stor signs.
const CURSOR_LABEL: &str = "stortop:v1:library-cursor";
/// Orders are required by their ID, which starts so.
pub const ORDER_PREFIX: &str = "ord_";

/// One Content row, as published.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Unix seconds, when it appears. None: already.
    pub date: Option<i64>,
    /// SKUs and orders whose holder sees it. Empty: everyone.
    pub requires: Vec<String>,
    pub title: String,
    pub text: String,
    pub media: Vec<String>,
}
/// What is sealed of an item.
#[derive(Serialize, Deserialize)]
struct Sealed {
    title: String,
    text: String,
    media: Vec<String>,
}

/// Item IDs. An ID is a hash of the row's content, so it stays when the row moves in the
/// sheet and changes only when the row does: apps polling for new items can tell what
/// they have seen. Rows that are exactly alike get a number after the hash.
pub fn ids(entries: &[Entry]) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    entries
        .iter()
        .map(|e| {
            let requires: BTreeSet<&String> = e.requires.iter().collect();
            let digest = Sha256::digest(
                serde_json::to_vec(&(e.date, requires, &e.title, &e.text, &e.media))
                    .unwrap_or_default(),
            );
            let id = format!("itm_{}", URL_SAFE_NO_PAD.encode(&digest[..16]));
            let n = seen.entry(id.clone()).or_default();
            *n += 1;
            if *n == 1 { id } else { format!("{id}_{n}") }
        })
        .collect()
}

/// Binds a sealed item to its store and ID, so it can't be moved to another.
fn aad(store: &StoreId, id: &str) -> String {
    format!("stortop:v1:{}:content:{id}", store.0)
}
pub fn seal(app: &App, store: &StoreId, id: &str, entry: &Entry) -> anyhow::Result<String> {
    let plain = serde_json::to_vec(&Sealed {
        title: entry.title.clone(),
        text: entry.text.clone(),
        media: entry.media.clone(),
    })?;
    crate::crypto::seal(&app.master, aad(store, id).as_bytes(), &plain)
}

/// A viewer of the library: who is asking.
pub enum Viewer {
    /// An access key (its hash): what it holds, and the orders that granted it.
    Key(Vec<u8>),
    /// A storefront customer (their hash): the bag's key and the keys of their own
    /// orders, and the orders themselves.
    Customer(Vec<u8>),
}
impl Viewer {
    /// What this viewer can open now: the SKUs held at `now`, exactly as the access check
    /// finds them (grants Stor appended but hasn't read back count), and the orders that
    /// are paid and theirs.
    async fn holdings(&self, app: &App, store: &StoreId, now: i64) -> anyhow::Result<Vec<String>> {
        let (keys, orders): (Vec<Vec<u8>>, Vec<String>) = match self {
            Self::Key(key) => (
                vec![key.clone()],
                sqlx::query_scalar(
                    "SELECT id FROM orders WHERE store_id=? AND access_hash=? AND status='delivered'",
                )
                .bind(&store.0)
                .bind(key)
                .fetch_all(&app.db)
                .await?,
            ),
            Self::Customer(customer) => (
                sqlx::query_scalar(
                    "SELECT access_hash FROM customers
                     WHERE store_id=? AND id_hash=? AND access_hash IS NOT NULL
                     UNION
                     SELECT access_hash FROM orders
                     WHERE store_id=? AND customer_hash=? AND access_hash IS NOT NULL",
                )
                .bind(&store.0)
                .bind(customer)
                .bind(&store.0)
                .bind(customer)
                .fetch_all(&app.db)
                .await?,
                sqlx::query_scalar(
                    "SELECT id FROM orders WHERE store_id=? AND customer_hash=? AND status='delivered'",
                )
                .bind(&store.0)
                .bind(customer)
                .fetch_all(&app.db)
                .await?,
            ),
        };
        let mut held = orders;
        for key in keys {
            let mut grants: BTreeMap<String, Vec<access::Grant>> = BTreeMap::new();
            for r in sqlx::query(
                "SELECT sku,starts_at,ends_at FROM access_effective WHERE store_id=? AND key_hash=?",
            )
            .bind(&store.0)
            .bind(&key)
            .fetch_all(&app.db)
            .await?
            {
                grants
                    .entry(r.get("sku"))
                    .or_default()
                    .push((r.get("starts_at"), r.get("ends_at")));
            }
            held.extend(
                grants
                    .into_iter()
                    .filter(|(_, grants)| access::coverage(grants, now).is_some())
                    .map(|(sku, _)| sku),
            );
        }
        Ok(held)
    }
}

/// An item as the viewer reads it.
pub struct Item {
    pub id: String,
    /// Unix seconds. None: it has no date.
    pub date: Option<i64>,
    pub title: String,
    pub text: String,
    /// Media references as stored.
    pub media: Vec<String>,
}
/// Where a page of the library goes on: after this date and ID (newest come first).
pub type After = (i64, String);

/// The items `viewer` can open at `now`, newest first (undated ones last), `limit` of
/// them after `after`. The second is whether there are more.
pub async fn library(
    app: &App,
    store: &StoreId,
    viewer: &Viewer,
    now: i64,
    limit: usize,
    after: Option<&After>,
) -> anyhow::Result<(Vec<Item>, bool)> {
    let holdings = serde_json::to_string(&viewer.holdings(app, store, now).await?)?;
    let rows = sqlx::query(
        "SELECT c.id,c.starts_at,c.sealed FROM content c
         WHERE c.store_id=?1 AND c.starts_at<=?2
           AND (NOT EXISTS(SELECT 1 FROM content_requirements q
                           WHERE q.store_id=c.store_id AND q.item_id=c.id)
                OR EXISTS(SELECT 1 FROM content_requirements q
                          WHERE q.store_id=c.store_id AND q.item_id=c.id
                            AND q.requirement IN (SELECT value FROM json_each(?3))))
           AND (?4 IS NULL OR (c.starts_at,c.id)<(?4,?5))
         ORDER BY c.starts_at DESC,c.id DESC LIMIT ?6",
    )
    .bind(&store.0)
    .bind(now)
    .bind(holdings)
    .bind(after.map(|(date, _)| *date))
    .bind(after.map(|(_, id)| id.as_str()))
    .bind(limit as i64 + 1)
    .fetch_all(&app.db)
    .await?;
    let more = rows.len() > limit;
    let mut items = Vec::new();
    for r in rows.iter().take(limit) {
        let id: String = r.get("id");
        let plain = crate::crypto::open(&app.master, aad(store, &id).as_bytes(), r.get("sealed"))?;
        let sealed: Sealed = serde_json::from_slice(&plain)?;
        let date: i64 = r.get("starts_at");
        items.push(Item {
            date: (date != 0).then_some(date),
            id,
            title: sealed.title,
            text: sealed.text,
            media: sealed.media,
        });
    }
    Ok((items, more))
}

/// Whether the store has any content at all, whoever may see it.
pub async fn any(app: &App, store: &StoreId) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM content WHERE store_id=?)")
        .bind(&store.0)
        .fetch_one(&app.db)
        .await
}

/// The cursor after `item`: its date and ID, signed for this store, so a client can only
/// ask for the page that follows what it was given.
pub fn cursor(app: &App, store: &StoreId, item: &Item) -> String {
    crate::crypto::sign(
        &app.master,
        CURSOR_LABEL,
        format!("{}:{}:{}", store.0, item.date.unwrap_or(0), item.id).as_bytes(),
    )
}
/// Where a cursor points, if it is one Stor signed for this store.
pub fn after(app: &App, store: &StoreId, cursor: &str) -> Option<After> {
    let data = crate::crypto::verify(&app.master, CURSOR_LABEL, cursor)?;
    let mut parts = std::str::from_utf8(&data).ok()?.splitn(3, ':');
    (parts.next()? == store.0).then_some(())?;
    Some((parts.next()?.parse().ok()?, parts.next()?.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(title: &str, requires: &[&str]) -> Entry {
        Entry {
            date: Some(100),
            requires: requires.iter().map(|r| r.to_string()).collect(),
            title: title.into(),
            text: String::new(),
            media: Vec::new(),
        }
    }
    #[test]
    fn ids_follow_the_content_not_the_place() {
        let (a, b) = (entry("A", &["x", "y"]), entry("B", &[]));
        let first = ids(&[a.clone(), b.clone()]);
        let moved = ids(&[b.clone(), a.clone()]);
        assert_eq!([&first[0], &first[1]], [&moved[1], &moved[0]]);
        // The order a row lists its requirements in is not content.
        assert_eq!(ids(&[entry("A", &["y", "x"])])[0], first[0]);
        // A change is a new item. Exact copies are told apart by a number.
        assert_ne!(ids(&[entry("A2", &["x", "y"])])[0], first[0]);
        let twice = ids(&[a.clone(), a.clone(), a]);
        assert_eq!(twice[1], format!("{}_2", twice[0]));
        assert_eq!(twice[2], format!("{}_3", twice[0]));
        assert!(first[0].starts_with("itm_") && first[0].len() == 26);
    }
}
