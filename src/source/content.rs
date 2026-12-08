//! The Content tab, taken in: its rows replace the last ones when a read of it is good.
use super::{File, files};
use crate::{
    App,
    commerce::content::{self, Entry},
    stores::StoreId,
};
use std::collections::BTreeSet;

/// The most items a store holds: the rows Stor reads from the tab.
const MAX: usize = super::sheet::ROWS - 1;

/// Replaces the store's items with `entries` (and the Drive files they name with `files`)
/// in one transaction. An ID is a hash of its row's content, so an item already there is
/// the same item, and is left as it is.
pub async fn publish(
    app: &App,
    store: &StoreId,
    entries: &[Entry],
    named: &[(String, File)],
) -> anyhow::Result<()> {
    anyhow::ensure!(entries.len() <= MAX, "Content has more than {MAX} rows");
    let ids = content::ids(entries);
    let mut tx = crate::db::write(&app.db).await?;
    let kept: BTreeSet<String> = sqlx::query_scalar("SELECT id FROM content WHERE store_id=?")
        .bind(&store.0)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
    let wanted: BTreeSet<&String> = ids.iter().collect();
    for gone in kept.iter().filter(|id| !wanted.contains(id)) {
        // The requirements go with their item.
        sqlx::query("DELETE FROM content WHERE store_id=? AND id=?")
            .bind(&store.0)
            .bind(gone)
            .execute(&mut *tx)
            .await?;
    }
    for (id, entry) in ids.iter().zip(entries) {
        if kept.contains(id) {
            continue;
        }
        sqlx::query("INSERT INTO content(store_id,id,starts_at,sealed) VALUES(?,?,?,?)")
            .bind(&store.0)
            .bind(id)
            .bind(entry.date.unwrap_or(0))
            .bind(content::seal(app, store, id, entry)?)
            .execute(&mut *tx)
            .await?;
        for requirement in &entry.requires {
            sqlx::query(
                "INSERT INTO content_requirements(store_id,item_id,requirement) VALUES(?,?,?)",
            )
            .bind(&store.0)
            .bind(id)
            .bind(requirement)
            .execute(&mut *tx)
            .await?;
        }
    }
    files::keep(&mut tx, store, "content", named).await?;
    tx.commit().await?;
    Ok(())
}
