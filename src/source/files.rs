//! The Drive files a store's Products and Posts tabs point at. Stor learns what each is
//! (its type and name) once, when a row first names it, and keeps that in the `media`
//! table. That table is also what a media link is checked against: only a file a tab
//! still names is served.
use super::{File, Source, failure};
use crate::{App, media, stores::StoreId};
use sqlx::{Row, SqliteConnection};
use std::collections::{HashMap, HashSet};

/// A Drive file a row names.
pub struct Wanted {
    /// The row's index.
    pub at: usize,
    pub id: String,
    /// It is shown on a page, not only downloaded.
    pub shown: bool,
}

/// What the tab's rows name, each file once: the type and name already known from an
/// earlier read, else what the source says. A file the source can't show, one that isn't of
/// a kind to be shown where it is named, or one with nothing to download, is a problem of the first row that has it.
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
    for Wanted { at: row, id, shown } in wanted {
        if !asked.insert((id, shown)) {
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
        if *shown && !media::servable(&file.mime) || !media::downloadable(&file.mime) {
            wrong.push((
                *row,
                format!(
                    "Drive file {id} is {}. {}",
                    if file.mime.is_empty() {
                        "of unknown type"
                    } else {
                        &file.mime
                    },
                    if *shown {
                        "Use an image, a video, an audio file or a PDF"
                    } else {
                        "It has no file to download: save it as one first (File → Download)"
                    }
                ),
            ));
            continue;
        }
        if files.iter().any(|(known, _)| known == id) {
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

/// The Drive files among `references` (as stored), for the row `at`: `shown` on a page, or
/// only downloaded.
pub fn wanted<'a>(
    at: usize,
    references: impl IntoIterator<Item = &'a String>,
    shown: bool,
) -> Vec<Wanted> {
    references
        .into_iter()
        .filter_map(|r| match media::Reference::parse(r) {
            Ok(media::Reference::Drive(id)) => Some(Wanted { at, id, shown }),
            _ => None,
        })
        .collect()
}
