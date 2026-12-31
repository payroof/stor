//! Pages: where each product and post is, `/{section}/{slug}`. Both parts are the
//! merchant's: the section is the first the item is in, the slug its Slug (its SKU or ID
//! when that is empty). An item that moved is still found where it was, so a link that was
//! sent to someone keeps working until another item takes its address.
use super::{catalog::valid_sku, sections::valid_slug};
use crate::{App, stores::StoreId};
use serde::Serialize;
use sqlx::Row;
use std::collections::BTreeMap;

/// What stands at an address.
#[derive(Debug, PartialEq, Serialize)]
pub struct Page {
    /// `product` or `post`.
    pub kind: String,
    /// Its SKU or ID.
    pub id: String,
    /// Where it is now, which may not be where it was asked for.
    pub path: String,
}
pub fn path(section: &str, slug: &str) -> String {
    format!("/{section}/{slug}")
}
/// Whether an address can end so: like a SKU, but `.` and `..` mean something else in a link.
pub fn valid_end(slug: &str) -> bool {
    valid_sku(slug) && ![".", ".."].contains(&slug)
}
/// Whether this could be an address at all.
pub fn valid(section: &str, slug: &str) -> bool {
    valid_slug(section) && valid_end(slug)
}
/// The product or published post at an address: the one there now, else the last that was.
pub async fn find(
    app: &App,
    store: &StoreId,
    (section, slug): (&str, &str),
    now: i64,
) -> sqlx::Result<Option<Page>> {
    Ok(sqlx::query(
        "WITH items AS (
           SELECT 'product' AS kind,sku AS id,section,slug FROM products
           WHERE store_id=?1 AND active=1 AND section<>''
           UNION ALL
           SELECT 'post',id,section,slug FROM posts WHERE store_id=?1 AND published_at<=?4)
         SELECT kind,id,section,slug,0 AS former FROM items WHERE section=?2 AND slug=?3
         UNION ALL
         SELECT i.kind,i.id,i.section,i.slug,1 FROM former_addresses f JOIN items i ON i.id=f.item
         WHERE f.store_id=?1 AND f.section=?2 AND f.slug=?3
         ORDER BY former LIMIT 1",
    )
    .bind(&store.0)
    .bind(section)
    .bind(slug)
    .bind(now)
    .fetch_optional(&app.db)
    .await?
    .map(|r| Page {
        kind: r.get("kind"),
        id: r.get("id"),
        path: path(r.get("section"), r.get("slug")),
    }))
}
/// Where every product and post is, by SKU and ID.
pub async fn paths(app: &App, store: &StoreId) -> sqlx::Result<BTreeMap<String, String>> {
    Ok(sqlx::query_as::<_, (String, String, String)>(
        "SELECT sku,section,slug FROM products WHERE store_id=?1 AND active=1 AND section<>''
         UNION ALL SELECT id,section,slug FROM posts WHERE store_id=?1",
    )
    .bind(&store.0)
    .fetch_all(&app.db)
    .await?
    .into_iter()
    .map(|(id, section, slug)| (id, path(&section, &slug)))
    .collect())
}
