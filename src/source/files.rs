//! The Drive files a store's Catalog and Content tabs point at. Stor learns what each is
//! (its type and name) once, when a row first names it, and keeps that in the `media`
//! table. That table is also what a media link is checked against: only a file a tab
//! still names is served.
use super::{File, Source, failure};
use crate::{App, media, stores::StoreId};
use sqlx::{Row, SqliteConnection};

/// A Drive file a row names: `(what to call the row in an error, file ID)`.
pub type Wanted = (String, String);

/// What the tab's rows name, each file once: the type and name already known from an
/// earlier read, else what the source says. A file the source can't show, or one Stor
/// would not serve, is an error naming the first row that has it.
pub async fn learn(
    app: &App,
    source: &dyn Source,
    store: &StoreId,
    wanted: &[Wanted],
) -> anyhow::Result<Vec<(String, File)>> {
    let mut files: Vec<(String, File)> = Vec::new();
    for (row, id) in wanted {
        if files.iter().any(|(known, _)| known == id) {
            continue;
        }
        let kept = sqlx::query("SELECT mime_type,name FROM media WHERE store_id=? AND file_id=?")
            .bind(&store.0)
            .bind(id)
            .fetch_optional(&app.db)
            .await?
            .map(|r| File {
                mime: r.get("mime_type"),
                name: r.get("name"),
            });
        let file = match kept {
            Some(file) => file,
            None => source
                .file(id)
                .await
                .map_err(|error| match failure(&error) {
                    super::Failure::Unavailable => {
                        anyhow::anyhow!("{row}: Google Drive didn't answer. Stor tries again")
                    }
                    _ => anyhow::anyhow!("{row}: Drive file {id} is not shared with Stor"),
                })?,
        };
        anyhow::ensure!(
            media::servable(&file.mime),
            "{row}: Drive file {id} is {}. Use an image, a video, an audio file or a PDF",
            if file.mime.is_empty() {
                "of unknown type"
            } else {
                &file.mime
            }
        );
        files.push((
            id.clone(),
            File {
                mime: file.mime,
                name: file.name.chars().take(media::NAME_MAX).collect(),
            },
        ));
    }
    Ok(files)
}

/// Makes `files` what `tab` (`catalog` or `content`) names, in the transaction that
/// publishes the tab.
pub async fn keep(
    db: &mut SqliteConnection,
    store: &StoreId,
    tab: &str,
    files: &[(String, File)],
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM media WHERE store_id=? AND tab=?")
        .bind(&store.0)
        .bind(tab)
        .execute(&mut *db)
        .await?;
    for (id, file) in files {
        sqlx::query("INSERT INTO media(store_id,file_id,tab,mime_type,name) VALUES(?,?,?,?,?)")
            .bind(&store.0)
            .bind(id)
            .bind(tab)
            .bind(&file.mime)
            .bind(&file.name)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}

/// The Drive files among `references` (as stored), for the row `label`.
pub fn wanted<'a>(label: &str, references: impl IntoIterator<Item = &'a String>) -> Vec<Wanted> {
    references
        .into_iter()
        .filter_map(|r| match media::Reference::parse(r) {
            Ok(media::Reference::Drive(id)) => Some((label.to_string(), id)),
            _ => None,
        })
        .collect()
}
