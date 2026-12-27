//! The Drive files a store's Products and Posts tabs point at. Stor learns what each is
//! (its type and name) once, when a row first names it, and keeps that in the `media`
//! table. That table is also what a media link is checked against: only a file a tab
//! still names is served.
use super::{File, Source, failure};
use crate::{App, media, stores::StoreId};
use sqlx::{Row, SqliteConnection};
use std::collections::{HashMap, HashSet};

/// A Drive file a row names: the row's index and the file's ID.
pub type Wanted = (usize, String);

/// What the tab's rows name, each file once: the type and name already known from an
/// earlier read, else what the source says. A file the source can't show, or one Stor
/// would not serve, is a problem of the first row that has it.
pub async fn learn(
    app: &App,
    source: &dyn Source,
    store: &StoreId,
    wanted: &[Wanted],
) -> anyhow::Result<(Vec<(String, File)>, Vec<(usize, String)>)> {
    let known: HashMap<String, File> =
        sqlx::query("SELECT file_id,mime_type,name FROM media WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&app.db)
            .await?
            .into_iter()
            .map(|r| {
                (
                    r.get("file_id"),
                    File {
                        mime: r.get("mime_type"),
                        name: r.get("name"),
                    },
                )
            })
            .collect();
    let mut asked = HashSet::new();
    let (mut files, mut wrong) = (Vec::new(), Vec::new());
    for (row, id) in wanted {
        if !asked.insert(id) {
            continue;
        }
        let file = match known.get(id) {
            Some(file) => file.clone(),
            None => match source.file(id).await {
                Ok(file) => file,
                Err(error) => {
                    wrong.push((
                        *row,
                        match failure(&error) {
                            super::Failure::Unavailable => {
                                "Google Drive didn't answer. Stor tries again".into()
                            }
                            _ => format!("Drive file {id} is not shared with Stor"),
                        },
                    ));
                    continue;
                }
            },
        };
        if !media::servable(&file.mime) {
            wrong.push((
                *row,
                format!(
                    "Drive file {id} is {}. Use an image, a video, an audio file or a PDF",
                    if file.mime.is_empty() {
                        "of unknown type"
                    } else {
                        &file.mime
                    }
                ),
            ));
            continue;
        }
        files.push((
            id.clone(),
            File {
                mime: file.mime,
                name: file.name.chars().take(media::NAME_MAX).collect(),
            },
        ));
    }
    Ok((files, wrong))
}

/// Makes `files` what `tab` (`products` or `posts`) names, in the transaction that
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

/// The Drive files among `references` (as stored), for the row `at`.
pub fn wanted<'a>(at: usize, references: impl IntoIterator<Item = &'a String>) -> Vec<Wanted> {
    references
        .into_iter()
        .filter_map(|r| match media::Reference::parse(r) {
            Ok(media::Reference::Drive(id)) => Some((at, id)),
            _ => None,
        })
        .collect()
}
