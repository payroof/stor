//! Media a sheet points at: Google Drive files and links elsewhere. Stor never copies or
//! stores a file. A Drive file the merchant shared with Stor's account is streamed from
//! Drive when someone asks for it, through a link only Stor can make (`/media/{token}`).
use crate::{App, stores::StoreId};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::BTreeMap;

/// Most references in a product's `Images` cell.
pub const IMAGES_MAX: usize = 5;
/// Most references in a post's `Media` cell.
pub const POST_MAX: usize = 30;
/// Most references in a post's `Preview` cell.
pub const PREVIEW_MAX: usize = 3;
/// Longest external link.
const URL_MAX: usize = 2048;
/// Longest file name kept from Drive.
pub const NAME_MAX: usize = 200;

/// What a cell's entry points at, written as Stor stores it: `drive:<ID>`, or the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reference {
    /// A file in Google Drive, by ID.
    Drive(String),
    /// Any other HTTPS link, shown by the buyer's browser as it is.
    Link(String),
}
impl std::fmt::Display for Reference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Drive(id) => write!(f, "drive:{id}"),
            Self::Link(url) => f.write_str(url),
        }
    }
}

/// A Drive file ID: letters, digits, `-` and `_`, as long as Drive makes them.
pub fn valid_drive_id(id: &str) -> bool {
    (20..=100).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Reference {
    /// One entry: `drive:<ID>`, a Drive link (`/file/d/<ID>/…`, `/open?id=<ID>`,
    /// `/uc?…id=<ID>`) or another HTTPS link without credentials.
    pub fn parse(entry: &str) -> anyhow::Result<Self> {
        if let Some(id) = entry.strip_prefix("drive:") {
            anyhow::ensure!(valid_drive_id(id), "{entry} is not a Drive file ID");
            return Ok(Self::Drive(id.into()));
        }
        let invalid = || anyhow::anyhow!("{entry} is not a Drive file or an HTTPS link");
        let url = url::Url::parse(entry).map_err(|_| invalid())?;
        anyhow::ensure!(
            entry.len() <= URL_MAX
                && url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none(),
            invalid()
        );
        if url.host_str() == Some("drive.google.com") {
            let path: Vec<&str> = url.path_segments().into_iter().flatten().collect();
            let query = |name: &str| {
                url.query_pairs()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.into_owned())
            };
            let id = match path.as_slice() {
                ["file", "d", id, ..] => Some((*id).to_string()),
                ["open"] | ["uc"] => query("id"),
                _ => return Ok(Self::Link(entry.into())),
            };
            return match id.filter(|id| valid_drive_id(id)) {
                Some(id) => Ok(Self::Drive(id)),
                None => Err(anyhow::anyhow!("{entry} is not a Drive file link")),
            };
        }
        Ok(Self::Link(entry.into()))
    }
}

/// A cell's references, separated by whitespace, commas or new lines: at most `most`.
pub fn parse(cell: &str, most: usize) -> anyhow::Result<Vec<Reference>> {
    let entries: Vec<&str> = cell
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    anyhow::ensure!(
        entries.len() <= most,
        "at most {most} files or links, found {}",
        entries.len()
    );
    entries.into_iter().map(Reference::parse).collect()
}

/// Whether Drive has bytes to give for a file of this type. A Google Doc or a folder has none.
pub fn downloadable(mime: &str) -> bool {
    mime.contains('/')
        && !mime
            .to_lowercase()
            .starts_with("application/vnd.google-apps")
}
/// Whether a browser may show a file of this type on its own: images, video, audio and PDF.
/// Anything else (an archive, a program, a web page) is only ever saved.
pub fn servable(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or("").trim().to_lowercase();
    ["image/", "video/", "audio/"]
        .iter()
        .any(|kind| base.len() > kind.len() && base.starts_with(kind))
        || base == "application/pdf"
}

/// How clients show a file by its type: `image`, `video`, `audio`, or `file`.
pub fn kind_of_mime(mime: &str) -> &'static str {
    let base = mime.trim().to_lowercase();
    ["image", "video", "audio"]
        .into_iter()
        .find(|kind| base.starts_with(&format!("{kind}/")))
        .unwrap_or("file")
}

/// How clients show a link, by its file extension: `image`, `video`, `audio`, `file` for
/// what is downloaded, or `link`.
pub fn kind_of_url(link: &str) -> &'static str {
    let Ok(url) = url::Url::parse(link) else {
        return "link";
    };
    let name = url.path().rsplit('/').next().unwrap_or("").to_lowercase();
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "bmp") => "image",
        Some("mp4" | "webm" | "mov" | "m4v" | "ogv") => "video",
        Some("mp3" | "wav" | "ogg" | "oga" | "m4a" | "flac" | "aac" | "opus") => "audio",
        Some(
            "pdf" | "epub" | "mobi" | "zip" | "7z" | "rar" | "tar" | "gz" | "dmg" | "pkg" | "exe"
            | "msi" | "apk" | "deb" | "rpm" | "appimage" | "stl" | "obj" | "3mf" | "step" | "csv"
            | "json" | "txt" | "docx" | "xlsx" | "pptx" | "ttf" | "otf" | "woff2" | "psd" | "ai"
            | "fig",
        ) => "file",
        _ => "link",
    }
}

/// What the media link signs, apart from everything else Stor signs.
const LINK_LABEL: &str = "stortop:v1:media-link";
/// When a link to a public file (a catalog image) ends: the end of the next UTC day.
/// Every request in a day gets the same link, so browsers keep the file meanwhile.
pub fn public_expiry(now: i64) -> i64 {
    (now.div_euclid(86_400) + 2) * 86_400
}
/// A capability for one file of one store until `expires` (Unix seconds).
pub fn link_token(app: &App, store: &StoreId, file: &str, expires: i64) -> String {
    crate::crypto::sign(
        &app.master,
        LINK_LABEL,
        format!("{expires}:{}:{file}", store.0).as_bytes(),
    )
}
/// The store and file of a link, when it is Stor's and hasn't ended.
pub fn open_link(app: &App, token: &str, now: i64) -> Option<(String, String, i64)> {
    let data = crate::crypto::verify(&app.master, LINK_LABEL, token)?;
    let mut parts = std::str::from_utf8(&data).ok()?.splitn(3, ':');
    let expires: i64 = parts.next()?.parse().ok().filter(|e| *e > now)?;
    Some((parts.next()?.into(), parts.next()?.into(), expires))
}

/// How the API shows a store's media: links on the address the request came to (apps
/// and sites outside the storefront use them too), for the Drive files Stor knows.
pub struct Links<'a> {
    app: &'a App,
    store: &'a StoreId,
    origin: String,
    /// Each referenced Drive file's type and name, learnt when its sheet was read.
    files: BTreeMap<String, (String, String)>,
}
impl<'a> Links<'a> {
    pub async fn new(app: &'a App, store: &'a StoreId, origin: String) -> sqlx::Result<Self> {
        let files = sqlx::query("SELECT file_id,mime_type,name FROM media WHERE store_id=?")
            .bind(&store.0)
            .fetch_all(&app.db)
            .await?
            .iter()
            .map(|r| (r.get("file_id"), (r.get("mime_type"), r.get("name"))))
            .collect();
        Ok(Self {
            app,
            store,
            origin,
            files,
        })
    }
    /// One stored reference as `{"url", "type", "name"?}`, its link good until `expires`.
    /// A Drive file Stor has no record of is left out.
    pub fn view(&self, reference: &str, expires: i64) -> Option<Value> {
        Some(match Reference::parse(reference).ok()? {
            Reference::Drive(id) => {
                let (mime, name) = self.files.get(&id)?;
                let token = link_token(self.app, self.store, &id, expires);
                json!({"url": format!("{}/media/{token}", self.origin),
                       "type": kind_of_mime(mime), "name": name})
            }
            Reference::Link(url) => json!({"type": kind_of_url(&url), "url": url}),
        })
    }
    /// A stored reference's kind, without a link to it.
    pub fn kind(&self, reference: &str) -> Option<&'static str> {
        Some(match Reference::parse(reference).ok()? {
            Reference::Drive(id) => kind_of_mime(&self.files.get(&id)?.0),
            Reference::Link(url) => kind_of_url(&url),
        })
    }
    /// What everyone may see of a product or a post, as API media, public links. What the
    /// merchant lists there is an image, even when its link has no extension to tell (an
    /// image server's often don't).
    pub fn public(&self, references: &[String]) -> Vec<Value> {
        let expires = public_expiry(crate::time::now());
        references
            .iter()
            .filter_map(|r| self.view(r, expires))
            .map(|mut media| {
                if media["type"] == "link" {
                    media["type"] = json!("image");
                }
                media
            })
            .collect()
    }
}

/// The address a request came to, as a base for links: only a store's host gets here.
pub fn origin(app: &App, h: &axum::http::HeaderMap) -> String {
    let scheme = if app.config.development {
        "http"
    } else {
        "https"
    };
    let host = h.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    format!("{scheme}://{host}")
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "1AbCdEfGhIjKlMnOpQrStUvWxYz_-0123";
    #[test]
    fn drive_files_are_named_by_link_or_id() {
        for entry in [
            format!("https://drive.google.com/file/d/{ID}/view?usp=sharing"),
            format!("https://drive.google.com/file/d/{ID}"),
            format!("https://drive.google.com/open?id={ID}"),
            format!("https://drive.google.com/uc?export=view&id={ID}"),
            format!("drive:{ID}"),
        ] {
            assert_eq!(
                Reference::parse(&entry).unwrap(),
                Reference::Drive(ID.into()),
                "{entry}"
            );
        }
        assert_eq!(
            Reference::Drive(ID.into()).to_string(),
            format!("drive:{ID}")
        );
        for bad in [
            "drive:short",
            "drive:",
            &format!("drive:{ID}/../x"),
            &format!("drive:{ID}?x"),
            "https://drive.google.com/file/d/short/view",
            "https://drive.google.com/open?id=",
            "https://drive.google.com/uc?export=view",
            "http://drive.google.com/file/d/x",
            "https://u:p@example.com/a.png",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "not a link",
        ] {
            assert!(Reference::parse(bad).is_err(), "{bad}");
        }
        // Other Drive pages are links like any other.
        assert_eq!(
            Reference::parse("https://drive.google.com/drive/folders/abc").unwrap(),
            Reference::Link("https://drive.google.com/drive/folders/abc".into())
        );
        // A host that only looks like Drive is a plain link.
        assert!(matches!(
            Reference::parse(&format!(
                "https://drive.google.com.evil.example/file/d/{ID}"
            )),
            Ok(Reference::Link(_))
        ));
    }
    #[test]
    fn cells_hold_a_bounded_list_in_any_separator() {
        let cell = format!("drive:{ID}, https://a.example/b.png\nhttps://a.example/c.mp4  ");
        let list = parse(&cell, 3).unwrap();
        assert_eq!(list.len(), 3);
        assert!(parse(&cell, 2).is_err());
        assert!(parse("", 2).unwrap().is_empty());
        assert!(parse("https://a.example/ok http://a.example/no", 5).is_err());
        let long = format!("https://a.example/{}", "x".repeat(URL_MAX));
        assert!(parse(&long, 5).is_err());
    }
    #[test]
    fn only_images_video_audio_and_pdf_are_served() {
        for mime in [
            "image/png",
            "video/mp4",
            "audio/mpeg",
            "application/pdf",
            "IMAGE/JPEG",
            "image/svg+xml; charset=utf-8",
        ] {
            assert!(servable(mime), "{mime}");
        }
        for mime in [
            "text/html",
            "application/javascript",
            "application/vnd.google-apps.document",
            "application/octet-stream",
            "image/",
            "",
        ] {
            assert!(!servable(mime), "{mime}");
        }
        assert_eq!(kind_of_mime("image/png"), "image");
        assert_eq!(kind_of_mime("Video/mp4"), "video");
        assert_eq!(kind_of_mime("audio/ogg"), "audio");
        assert_eq!(kind_of_mime("application/pdf"), "file");
        assert_eq!(kind_of_url("https://a.example/x/Photo.JPG?w=1"), "image");
        assert_eq!(kind_of_url("https://a.example/clip.webm"), "video");
        assert_eq!(kind_of_url("https://a.example/song.mp3"), "audio");
        assert_eq!(kind_of_url("https://a.example/page"), "link");
        assert_eq!(kind_of_url("https://a.example/doc.pdf"), "file");
        assert_eq!(kind_of_url("https://a.example/app-2.4.dmg"), "file");
        // Files with bytes of their own are downloaded. A Google Doc has none.
        assert!(downloadable("application/zip") && downloadable("text/html"));
        assert!(!downloadable("application/vnd.google-apps.document") && !downloadable(""));
    }
    #[test]
    fn public_links_last_to_the_end_of_the_next_day_and_are_the_same_all_day() {
        let day = 1_767_225_600; // 2026-01-01T00:00:00Z
        assert_eq!(public_expiry(day), day + 2 * 86_400);
        assert_eq!(public_expiry(day + 86_399), day + 2 * 86_400);
        assert_eq!(public_expiry(day + 86_400), day + 3 * 86_400);
        assert!(public_expiry(day + 86_399) - (day + 86_399) > 86_400);
    }
}
