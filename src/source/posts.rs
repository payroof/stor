//! The Posts tab, taken in: its rows replace the last ones when a read of it is good.
use super::{File, files};
use crate::{
    App,
    commerce::{
        access::Access,
        catalog::{Kind, Payment, Price, Product, Tier},
        posts::{self, Post},
    },
    stores::StoreId,
    time::now,
};
use std::collections::{BTreeMap, BTreeSet};

/// A post, and when it has a price of its own, what it is sold for: the price as written
/// and its payment options.
pub struct Entry {
    pub post: Post,
    pub sold: Option<(Price, Vec<Payment>)>,
}

/// Replaces the store's posts with `entries` (and the Drive files they name with `named`)
/// in one transaction. A post with a price is a product too, of kind `post` and with the
/// post's ID as its SKU: buying it grants that SKU for good, which opens the post. A post
/// that didn't change is left as it is. `own_addresses`: each order of one is paid to an
/// address of its own.
pub async fn publish(
    app: &App,
    store: &StoreId,
    entries: &[Entry],
    named: &[(String, File)],
    own_addresses: bool,
) -> anyhow::Result<()> {
    let products: Vec<Product> = entries
        .iter()
        .filter_map(|e| {
            let (price, payments) = e.sold.clone()?;
            Some(Product {
                sku: e.post.id.clone(),
                kind: Kind::Post,
                title: e.post.summary.title.clone(),
                description: e.post.summary.teaser.clone(),
                tiers: vec![Tier {
                    name: String::new(),
                    price: price.label(),
                    amount: price.amount,
                    payments,
                }],
                access: Some(Access::Lifetime),
                own_addresses,
                ..Default::default()
            })
        })
        .collect();
    let mut tx = crate::db::write(&app.db).await?;
    super::list(app, &mut tx, store, &products, true).await?;
    let kept: BTreeMap<String, Vec<u8>> =
        sqlx::query_as::<_, (String, Vec<u8>)>("SELECT id,digest FROM posts WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    let wanted: BTreeSet<&str> = entries.iter().map(|e| e.post.id.as_str()).collect();
    for gone in kept.keys().filter(|id| !wanted.contains(id.as_str())) {
        // What opens a post goes with it.
        sqlx::query("DELETE FROM posts WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(gone)
            .execute(&mut *tx)
            .await?;
    }
    for Entry { post, .. } in entries {
        let digest = posts::digest(post)?;
        if kept.get(&post.id) == Some(&digest) {
            // Moved, it is the same post: its date of change stays.
            sqlx::query(
                "UPDATE posts SET section=?1,position=?2,slug=?5
                 WHERE store_id=?3 AND id=?4 AND (section<>?1 OR position<>?2 OR slug<>?5)",
            )
            .bind(&post.section)
            .bind(post.position)
            .bind(&store.0)
            .bind(&post.id)
            .bind(&post.slug)
            .execute(&mut *tx)
            .await?;
            continue;
        }
        sqlx::query(
            "INSERT INTO posts(store_id,id,section,slug,position,published_at,updated_at,summary_json,
                               sealed,digest)
             VALUES(?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(store_id,id) DO UPDATE SET section=excluded.section,slug=excluded.slug,
                 position=excluded.position,published_at=excluded.published_at,
                 updated_at=excluded.updated_at,summary_json=excluded.summary_json,
                 sealed=excluded.sealed,digest=excluded.digest",
        )
        .bind(&store.0)
        .bind(&post.id)
        .bind(&post.section)
        .bind(&post.slug)
        .bind(post.position)
        .bind(post.published)
        .bind(now())
        .bind(serde_json::to_string(&post.summary)?)
        .bind(posts::seal(app, store, post)?)
        .bind(digest)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM post_access WHERE store_id=? AND post_id=?")
            .bind(&store.0)
            .bind(&post.id)
            .execute(&mut *tx)
            .await?;
        for requirement in &post.requires {
            sqlx::query("INSERT INTO post_access(store_id,post_id,requirement) VALUES(?,?,?)")
                .bind(&store.0)
                .bind(&post.id)
                .bind(requirement)
                .execute(&mut *tx)
                .await?;
        }
    }
    files::keep(&mut tx, store, "posts", named).await?;
    tx.commit().await?;
    Ok(())
}
