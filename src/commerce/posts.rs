//! Posts: the store's feed. One row of the source's Posts tab is one post, for everyone or
//! only for whoever holds one of the things that open it: a product, any subscription
//! (`members`), an order, or the post itself, bought by its own price. A locked post still
//! shows what it is about (its title, teaser and how much is in it) and what opens it.
//! Its body and media are sealed like a delivery, and leave Stor only for who may read them.
use super::{access, catalog::Kind};
use crate::{App, stores::StoreId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::{BTreeMap, BTreeSet};

/// What the feed's page cursors sign, apart from everything else Stor signs.
const CURSOR_LABEL: &str = "stortop:v1:posts-cursor";
/// Orders are named by their ID, which starts so.
pub const ORDER_PREFIX: &str = "ord_";
/// What whoever holds any subscription has.
pub const MEMBERS: &str = "members";

/// How a post's images are laid out when there are several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    /// Told by how many there are.
    #[default]
    Auto,
    /// Equal tiles.
    Grid,
    /// One at a time, swiped.
    Slider,
    /// Columns, each image whole.
    Masonry,
    /// One under another.
    Stack,
}
impl Display {
    pub const NAMES: [&str; 5] = ["auto", "grid", "slider", "masonry", "stack"];
    pub fn parse(cell: &str) -> anyhow::Result<Self> {
        let all = [
            Self::Auto,
            Self::Grid,
            Self::Slider,
            Self::Masonry,
            Self::Stack,
        ];
        if cell.is_empty() {
            return Ok(Self::Auto);
        }
        Self::NAMES
            .iter()
            .position(|name| cell.eq_ignore_ascii_case(name))
            .map(|at| all[at])
            .ok_or_else(|| anyhow::anyhow!("Layout must be one of {}", Self::NAMES.join(", ")))
    }
}

/// One Posts row, as published.
#[derive(Clone, Debug)]
pub struct Post {
    pub id: String,
    /// The section it is in, by slug, and its place in the tab.
    pub section: String,
    pub position: i64,
    /// What its address ends with.
    pub slug: String,
    /// Unix seconds, when it appears.
    pub published: i64,
    /// What opens it. Empty: everyone.
    pub requires: Vec<String>,
    pub summary: Summary,
    pub body: String,
    /// Media references as stored (see [`crate::media::Reference`]).
    pub media: Vec<String>,
}
/// What anyone may see of a post, locked or not.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Summary {
    pub title: String,
    pub teaser: String,
    /// The part of a course it belongs to.
    pub chapter: String,
    /// Media everyone sees, as references: a cover, a sample, a trailer.
    pub preview: Vec<String>,
    pub layout: Display,
    /// How many files of each kind it has: `{"image": 3, "video": 1}`.
    pub media: BTreeMap<String, usize>,
    /// Words in its body.
    pub words: usize,
}
/// What is sealed of a post.
#[derive(Serialize, Deserialize)]
struct Sealed {
    body: String,
    media: Vec<String>,
}

/// Binds a sealed post to its store and ID, so it can't be moved to another.
fn aad(store: &StoreId, id: &str) -> String {
    format!("stortop:v1:{}:post:{id}", store.0)
}
pub fn seal(app: &App, store: &StoreId, post: &Post) -> anyhow::Result<String> {
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(&Sealed {
        body: post.body.clone(),
        media: post.media.clone(),
    })?);
    crate::crypto::seal(&app.master, aad(store, &post.id).as_bytes(), &plain)
}
/// Changes when anything in the post does. Where it stands isn't in it.
pub fn digest(post: &Post) -> anyhow::Result<Vec<u8>> {
    let requires: BTreeSet<&String> = post.requires.iter().collect();
    Ok(Sha256::digest(serde_json::to_vec(&(
        post.published,
        requires,
        &post.summary,
        &post.body,
        &post.media,
    ))?)
    .to_vec())
}

/// Who is reading.
pub enum Viewer {
    /// An access key (its hash): what it holds, and the orders that granted it.
    Key(Vec<u8>),
    /// A storefront customer (their hash): the bag's key and the keys of their own
    /// orders, and the orders themselves.
    Customer(Vec<u8>),
}
impl Viewer {
    /// What this viewer can open now: the SKUs held at `now`, exactly as the access check
    /// finds them (grants Stor appended but hasn't read back count), the orders that are
    /// paid and theirs, and `members` with any subscription among the SKUs.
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
        let mut member = false;
        for key in keys {
            // An option or a place opens what its product does.
            type Held = (bool, Option<String>, Vec<access::Grant>);
            let mut grants: BTreeMap<String, Held> = BTreeMap::new();
            for r in sqlx::query(
                "SELECT e.sku,e.starts_at,e.ends_at,p.kind,p.parent FROM access_effective e
                 LEFT JOIN products p ON p.store_id=e.store_id AND p.sku=e.sku
                 WHERE e.store_id=? AND e.key_hash=?",
            )
            .bind(&store.0)
            .bind(&key)
            .fetch_all(&app.db)
            .await?
            {
                let subscription = r
                    .get::<Option<&str>, _>("kind")
                    .is_some_and(|kind| Kind::stored(kind) == Kind::Subscription);
                let sku = grants.entry(r.get("sku")).or_default();
                sku.0 = subscription;
                sku.1 = r.get("parent");
                sku.2.push((r.get("starts_at"), r.get("ends_at")));
            }
            for (sku, (subscription, product, grants)) in grants {
                if access::coverage(&grants, now).is_some() {
                    member |= subscription;
                    held.push(sku);
                    held.extend(product);
                }
            }
        }
        if member {
            held.push(MEMBERS.into());
        }
        Ok(held)
    }
}

/// A product that opens a locked post.
#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    pub sku: String,
    pub kind: Kind,
    pub title: String,
    pub price: String,
    pub access: Option<String>,
    /// The page it is read about on.
    pub path: Option<String>,
}
/// A post as the viewer sees it.
pub struct Item {
    pub id: String,
    pub section: String,
    pub path: String,
    pub published: i64,
    pub updated: i64,
    pub summary: Summary,
    /// Everyone can read it.
    pub free: bool,
    pub content: Content,
}
pub enum Content {
    Open {
        body: String,
        /// Media references as stored.
        media: Vec<String>,
    },
    /// What opens it, the post's own price first.
    Locked(Vec<Offer>),
}
/// Where a page of the feed goes on: after this date and ID (newest come first).
pub type After = (i64, String);

/// What is asked of the feed.
#[derive(Default)]
pub struct Ask<'a> {
    /// Just this post.
    pub id: Option<&'a str>,
    /// Just this section.
    pub section: Option<&'a str>,
    /// What is there and not what it says, in the order of the tab: a course's contents.
    pub outline: bool,
    /// Only what the viewer can open.
    pub unlocked: bool,
    pub after: Option<&'a After>,
    pub limit: usize,
}

/// The posts published by `now`, newest first (an outline in the order of the tab, its open
/// posts without what is in them): those `viewer` can open, and the locked ones
/// something on sale would open. A post nothing on sale opens (an order's own, say) is
/// not shown to anyone else. The second is whether there are more.
pub async fn feed(
    app: &App,
    store: &StoreId,
    viewer: &Viewer,
    now: i64,
    ask: &Ask<'_>,
) -> anyhow::Result<(Vec<Item>, bool)> {
    let holdings = serde_json::to_string(&viewer.holdings(app, store, now).await?)?;
    let paths = super::pages::paths(app, store).await?;
    let offers: Vec<Offer> = sqlx::query(
        "SELECT p.sku,p.kind,p.title,t.price,p.access FROM products p
         JOIN prices t ON t.store_id=p.store_id AND t.sku=p.sku AND t.tier=''
         WHERE p.store_id=? AND p.active=1 AND p.parent IS NULL AND p.access IS NOT NULL
           AND (p.sale_until IS NULL OR p.sale_until>?) ORDER BY p.position",
    )
    .bind(&store.0)
    .bind(now)
    .fetch_all(&app.db)
    .await?
    .iter()
    .map(|r| Offer {
        sku: r.get("sku"),
        kind: Kind::stored(r.get("kind")),
        title: r.get("title"),
        price: r.get("price"),
        access: r.get("access"),
        path: paths.get(r.get::<&str, _>("sku")).cloned(),
    })
    .collect();
    let mut offered: Vec<&str> = offers.iter().map(|o| o.sku.as_str()).collect();
    if offers.iter().any(|o| o.kind == Kind::Subscription) {
        offered.push(MEMBERS);
    }
    let rows = sqlx::query(
        "WITH held AS (SELECT value FROM json_each(?3)), offered AS (SELECT value FROM json_each(?4)),
         seen AS (
           SELECT p.*,
             NOT EXISTS(SELECT 1 FROM post_access a WHERE a.store_id=p.store_id AND a.post_id=p.id) AS free,
             EXISTS(SELECT 1 FROM post_access a WHERE a.store_id=p.store_id AND a.post_id=p.id
                      AND a.requirement IN (SELECT value FROM held)) AS held,
             EXISTS(SELECT 1 FROM post_access a WHERE a.store_id=p.store_id AND a.post_id=p.id
                      AND a.requirement IN (SELECT value FROM offered)) AS offered
           FROM posts p
           WHERE p.store_id=?1 AND p.published_at<=?2 AND (?5 IS NULL OR p.id=?5)
             AND (?6 IS NULL OR (p.published_at,p.id)<(?6,?7))
             AND (?10 IS NULL OR p.section=?10))
         SELECT id,section,slug,published_at,updated_at,summary_json,sealed,free,free OR held AS open
         FROM seen WHERE free OR held OR (offered AND NOT ?8)
         ORDER BY CASE WHEN ?11 THEN position END,published_at DESC,id DESC LIMIT ?9",
    )
    .bind(&store.0)
    .bind(now)
    .bind(holdings)
    .bind(serde_json::to_string(&offered)?)
    .bind(ask.id)
    .bind(ask.after.map(|(date, _)| *date))
    .bind(ask.after.map(|(_, id)| id.as_str()))
    .bind(ask.unlocked)
    .bind(ask.limit as i64 + 1)
    .bind(ask.section)
    .bind(ask.outline)
    .fetch_all(&app.db)
    .await?;
    let more = rows.len() > ask.limit;
    let mut items = Vec::new();
    for r in rows.iter().take(ask.limit) {
        let id: String = r.get("id");
        let open: bool = r.get("open");
        let content = if open && ask.outline {
            Content::Open {
                body: String::new(),
                media: Vec::new(),
            }
        } else if open {
            let plain =
                crate::crypto::open(&app.master, aad(store, &id).as_bytes(), r.get("sealed"))?;
            let sealed: Sealed = serde_json::from_slice(&plain)?;
            Content::Open {
                body: sealed.body,
                media: sealed.media,
            }
        } else {
            let requires: Vec<String> = sqlx::query_scalar(
                "SELECT requirement FROM post_access WHERE store_id=? AND post_id=?",
            )
            .bind(&store.0)
            .bind(&id)
            .fetch_all(&app.db)
            .await?;
            let members = requires.iter().any(|r| r == MEMBERS);
            let mut opens: Vec<Offer> = offers
                .iter()
                .filter(|o| requires.contains(&o.sku) || members && o.kind == Kind::Subscription)
                .cloned()
                .collect();
            opens.sort_by_key(|o| o.kind != Kind::Post);
            Content::Locked(opens)
        };
        items.push(Item {
            published: r.get("published_at"),
            updated: r.get("updated_at"),
            summary: serde_json::from_str(r.get("summary_json"))?,
            free: r.get("free"),
            path: super::pages::path(r.get("section"), r.get("slug")),
            section: r.get("section"),
            id,
            content,
        });
    }
    Ok((items, more))
}

/// How many posts each section has published, whoever may read them.
pub async fn counts(app: &App, store: &StoreId, now: i64) -> sqlx::Result<BTreeMap<String, i64>> {
    Ok(sqlx::query_as::<_, (String, i64)>(
        "SELECT section,COUNT(*) FROM posts WHERE store_id=? AND published_at<=? GROUP BY section",
    )
    .bind(&store.0)
    .bind(now)
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .collect())
}
/// How many published posts each product opens, by SKU. `members` counts the ones any
/// subscription opens.
pub async fn opened(
    app: &App,
    store: &StoreId,
    now: i64,
) -> sqlx::Result<BTreeMap<String, BTreeSet<String>>> {
    let mut opened: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (requirement, id) in sqlx::query_as::<_, (String, String)>(
        "SELECT a.requirement,a.post_id FROM post_access a
         JOIN posts p ON p.store_id=a.store_id AND p.id=a.post_id
         WHERE a.store_id=? AND p.published_at<=?",
    )
    .bind(&store.0)
    .bind(now)
    .fetch_all(&app.db)
    .await?
    {
        opened.entry(requirement).or_default().insert(id);
    }
    Ok(opened)
}

/// The cursor after `item`: its date and ID, signed for this store, so a client can only
/// ask for the page that follows what it was given.
pub fn cursor(app: &App, store: &StoreId, item: &Item) -> String {
    crate::crypto::sign(
        &app.master,
        CURSOR_LABEL,
        format!("{}:{}:{}", store.0, item.published, item.id).as_bytes(),
    )
}
/// Where a cursor points, if it is one Stor signed for this store.
pub fn after(app: &App, store: &StoreId, cursor: &str) -> Option<After> {
    let data = crate::crypto::verify(&app.master, CURSOR_LABEL, cursor)?;
    let mut parts = std::str::from_utf8(&data).ok()?.splitn(3, ':');
    (parts.next()? == store.0).then_some(())?;
    Some((parts.next()?.parse().ok()?, parts.next()?.into()))
}

/// An ID for a post that has none, made of its title when that has letters a link shows
/// as they are, and unlike any in `taken`.
pub fn make_id(title: &str, taken: &dyn Fn(&str) -> bool) -> anyhow::Result<String> {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    // A title in another script leaves nothing worth reading.
    if slug.len() >= 3 && !super::catalog::reserved_sku(slug) {
        for n in 1..100 {
            let id = if n == 1 {
                slug.to_string()
            } else {
                format!("{slug}-{n}")
            };
            if !taken(&id) {
                return Ok(id);
            }
        }
    }
    loop {
        let id = format!("post-{}", hex::encode(crate::crypto::random::<4>()?));
        if !taken(&id) {
            return Ok(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn post(title: &str, requires: &[&str]) -> Post {
        Post {
            id: "a".into(),
            section: "posts".into(),
            position: 1,
            slug: "a".into(),
            published: 100,
            requires: requires.iter().map(|r| r.to_string()).collect(),
            summary: Summary {
                title: title.into(),
                ..Summary::default()
            },
            body: String::new(),
            media: Vec::new(),
        }
    }
    #[test]
    fn a_digest_follows_what_the_post_says() {
        let first = digest(&post("A", &["x", "y"])).unwrap();
        // The order a row lists its requirements in changes nothing.
        assert_eq!(digest(&post("A", &["y", "x"])).unwrap(), first);
        assert_ne!(digest(&post("A2", &["x", "y"])).unwrap(), first);
        assert_ne!(digest(&post("A", &["x"])).unwrap(), first);
    }
    #[test]
    fn a_made_id_reads_like_the_title_and_is_free() {
        let none = |_: &str| false;
        assert_eq!(
            make_id("  How I ship, week 1! ", &none).unwrap(),
            "how-i-ship-week-1"
        );
        let taken = |id: &str| id == "news" || id == "news-2";
        assert_eq!(make_id("News", &taken).unwrap(), "news-3");
        for title in ["", "Привет, мир", "Members", "✨"] {
            let id = make_id(title, &none).unwrap();
            assert!(id.starts_with("post-") && id.len() == 13, "{title}: {id}");
        }
        let long = make_id(&"word ".repeat(40), &none).unwrap();
        assert!(long.len() <= 48 && !long.ends_with('-'));
        assert!(super::super::catalog::valid_sku(&long));
    }
    #[test]
    fn layouts_are_words() {
        assert_eq!(Display::parse("").unwrap(), Display::Auto);
        assert_eq!(Display::parse("Masonry").unwrap(), Display::Masonry);
        assert!(Display::parse("carousel").is_err());
        for name in Display::NAMES {
            assert_eq!(
                serde_json::to_value(Display::parse(name).unwrap()).unwrap(),
                name
            );
        }
    }
}
