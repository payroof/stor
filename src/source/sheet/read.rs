//! Reading a source's tabs: what each role's rows mean.
use super::*;

pub struct TokenRow {
    pub symbol: String,
    pub asset: String,
    pub rate: Option<f64>,
    /// When CoinGecko last priced it (Unix seconds). None for a rate typed in.
    pub updated: Option<i64>,
    /// It should get its rate from CoinGecko (a CoinGecko ID is set).
    pub fetched: bool,
}
/// The Tokens tab's rows. A rate that isn't a positive number (empty, or a formula that
/// failed) leaves the token out of dollar prices only.
pub fn tokens(tab: &Tab) -> anyhow::Result<Vec<TokenRow>> {
    let mut rows = Vec::new();
    for r in 1..tab.rows.len() {
        let (symbol, asset) = (tab.cell(r, 0), tab.cell(r, 2));
        if symbol.is_empty() && asset.is_empty() {
            continue;
        }
        let row = (|| {
            anyhow::ensure!(
                (1..=16).contains(&symbol.len())
                    && symbol
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && !symbol.eq_ignore_ascii_case("USD"),
                "Token must be a short name like USDC"
            );
            catalog::asset(asset).map_err(|_| {
                anyhow::anyhow!(
                    "Asset must be eip155:<chain>/erc20:<contract> or eip155:<chain>/slip44:<coin>"
                )
            })?;
            anyhow::ensure!(
                !rows.iter().any(|t: &TokenRow| t.asset == asset),
                "{asset} is listed twice"
            );
            Ok(TokenRow {
                symbol: symbol.into(),
                asset: asset.into(),
                rate: tab
                    .cell(r, 4)
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0 && *v < 1e12),
                updated: tab
                    .cell(r, 5)
                    .parse::<f64>()
                    .ok()
                    .filter(|t| *t > 0.0 && *t < 1e11)
                    .map(|t| t as i64),
                fetched: !tab.cell(r, 3).is_empty(),
            })
        })()
        .map_err(|e: anyhow::Error| anyhow::anyhow!("Tokens row {}: {e}", r + 1))?;
        rows.push(row);
    }
    Ok(rows)
}
/// Whether the Tokens tab lists no token yet.
pub fn tokens_empty(tab: &Tab) -> bool {
    (1..tab.rows.len()).all(|r| tab.cell(r, 0).is_empty() && tab.cell(r, 2).is_empty())
}
/// A product as written in the Catalog, before its prices are resolved.
pub struct Row {
    pub sku: String,
    pub title: String,
    pub description: String,
    pub prices: Vec<Price>,
    pub quantity: i64,
    pub access: Option<Access>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub questions: Vec<Question>,
    pub images: Vec<String>,
    pub delivery: Zeroizing<String>,
}
/// The Catalog's products. An error names the row to fix.
pub fn catalog(tab: &Tab) -> anyhow::Result<Vec<Row>> {
    let mut products = Vec::new();
    for r in 1..tab.rows.len() {
        if (0..CATALOG.len()).all(|c| tab.cell(r, c).is_empty()) {
            continue;
        }
        let row = (|| {
            let sku = tab.cell(r, 0).to_string();
            anyhow::ensure!(
                catalog::valid_sku(&sku),
                "SKU must be letters, digits, - . _ or ~"
            );
            let quantity = tab.cell(r, 4);
            let from = date(tab.cell(r, 6)).map_err(|_| anyhow::anyhow!("From must be a date"))?;
            let until =
                date(tab.cell(r, 7)).map_err(|_| anyhow::anyhow!("Until must be a date"))?;
            anyhow::ensure!(
                from.zip(until).is_none_or(|(from, until)| until > from),
                "Until must be after From"
            );
            Ok(Row {
                title: tab.cell(r, 1).into(),
                description: tab.cell(r, 2).into(),
                prices: catalog::prices(tab.cell(r, 3))?,
                quantity: quantity
                    .parse::<f64>()
                    .ok()
                    .filter(|q| q.fract() == 0.0 && (0.0..=1e6).contains(q))
                    .map(|q| q as i64)
                    .ok_or_else(|| anyhow::anyhow!("Stock must be a whole number"))?,
                access: Access::parse(tab.cell(r, 5))?,
                from,
                until,
                questions: ask::parse(tab.cell(r, 8))?,
                images: catalog::images(tab.cell(r, 9))?,
                delivery: Zeroizing::new(tab.cell(r, 10).into()),
                sku,
            })
        })()
        .map_err(|e: anyhow::Error| anyhow::anyhow!("Catalog row {}: {e}", r + 1))?;
        products.push(row);
    }
    Ok(products)
}
/// A Content row: what it shows, when, and to whom.
pub struct ContentRow {
    /// Unix seconds, when it becomes visible. None: already.
    pub date: Option<i64>,
    /// The SKUs and orders (`ord_…`) whose holder sees it. None listed: everyone.
    pub requires: Vec<String>,
    pub title: String,
    pub text: String,
    /// Media references as stored (see [`crate::media::Reference`]).
    pub media: Vec<String>,
    /// Its row in the tab, for errors.
    pub row: usize,
}
/// The Content tab's rows. An error names the row to fix. SKUs are checked against the
/// Catalog by the caller.
pub fn content(tab: &Tab) -> anyhow::Result<Vec<ContentRow>> {
    let mut items = Vec::new();
    for r in 1..tab.rows.len() {
        if (0..CONTENT.len()).all(|c| tab.cell(r, c).is_empty()) {
            continue;
        }
        let row = (|| {
            let mut requires: Vec<String> = Vec::new();
            for entry in tab
                .cell(r, 1)
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
            {
                anyhow::ensure!(
                    catalog::valid_sku(entry),
                    "Requires lists SKUs and orders, like pro-plan or ord_…"
                );
                if !requires.iter().any(|known| known == entry) {
                    requires.push(entry.into());
                }
            }
            anyhow::ensure!(
                requires.len() <= REQUIRES_MAX,
                "Requires lists more than {REQUIRES_MAX} SKUs and orders"
            );
            let (title, text) = (tab.cell(r, 2), tab.cell(r, 3));
            anyhow::ensure!(
                title.chars().count() <= TITLE_MAX,
                "Title is longer than {TITLE_MAX} characters"
            );
            anyhow::ensure!(
                text.chars().count() <= TEXT_MAX,
                "Text is longer than {TEXT_MAX} characters"
            );
            let media = crate::media::parse(tab.cell(r, 4), crate::media::CONTENT_MAX)
                .map_err(|e| anyhow::anyhow!("Media: {e}"))?;
            anyhow::ensure!(
                !(title.is_empty() && text.is_empty() && media.is_empty()),
                "add a Title, Text or Media"
            );
            Ok(ContentRow {
                date: date(tab.cell(r, 0)).map_err(|_| anyhow::anyhow!("Date must be a date"))?,
                requires,
                title: title.into(),
                text: text.into(),
                media: media.iter().map(ToString::to_string).collect(),
                row: r + 1,
            })
        })()
        .map_err(|e: anyhow::Error| anyhow::anyhow!("Content row {}: {e}", r + 1))?;
        items.push(row);
    }
    Ok(items)
}
/// The Branding tab over the current presentation: keys it leaves out keep their value.
pub fn branding(tab: &Tab, mut metadata: Metadata) -> anyhow::Result<Metadata> {
    for r in 1..tab.rows.len() {
        let value = tab.cell(r, 1).to_string();
        match tab.cell(r, 0).to_ascii_lowercase().as_str() {
            "" => {}
            "title" => metadata.title = value,
            "description" => metadata.description = value,
            "website" => metadata.website = Some(value).filter(|w| !w.is_empty()),
            "style" => {
                let (theme, css) = catalog::split_style(&value);
                metadata.theme = theme.into();
                metadata.style = css;
            }
            other => anyhow::bail!("Branding row {}: unknown setting {other}", r + 1),
        }
    }
    catalog::validate_metadata(&metadata)
        .map_err(|_| anyhow::anyhow!("Branding: Title is required; Website must be HTTPS"))?;
    Ok(metadata)
}
/// The Payments tab: its URL and KEY when both are filled in, the row of its STATUS, and
/// where events go.
pub struct Payments {
    pub server: Option<(String, Zeroizing<String>)>,
    pub status_row: Option<usize>,
    pub events: Events,
}
/// The Payments tab's EVENTS and EVENTS SECRET rows: each one's row (when the tab has it)
/// and value (empty when not filled in).
#[derive(Default)]
pub struct Events {
    pub url: String,
    pub url_row: Option<usize>,
    pub secret: Zeroizing<String>,
    pub secret_row: Option<usize>,
}
pub fn payments(tab: &Tab) -> anyhow::Result<Payments> {
    let mut url = String::new();
    let mut key = Zeroizing::new(String::new());
    let mut status_row = None;
    let mut events = Events::default();
    for r in 1..tab.rows.len() {
        match tab.cell(r, 0).to_ascii_lowercase().as_str() {
            "url" => url = tab.cell(r, 1).into(),
            "key" => key = Zeroizing::new(tab.cell(r, 1).into()),
            "status" => status_row = Some(r),
            "events" => (events.url, events.url_row) = (tab.cell(r, 1).into(), Some(r)),
            "events secret" => {
                (events.secret, events.secret_row) =
                    (Zeroizing::new(tab.cell(r, 1).into()), Some(r))
            }
            "" => {}
            other => anyhow::ensure!(
                PAYMENTS_KEYS.contains(&other),
                "Payments row {}: unknown setting {other}",
                r + 1
            ),
        }
    }
    Ok(Payments {
        server: (!url.is_empty() && !key.is_empty()).then_some((url, key)),
        status_row,
        events,
    })
}

/// An Access row that grants: `key` holds `sku` from `starts_at` until `ends_at` (None:
/// for good). Times are Unix seconds.
#[derive(Debug, PartialEq)]
pub struct Grant {
    pub key: Zeroizing<String>,
    pub sku: String,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub order: String,
}
/// The Access tab's grants. A revoked row grants nothing. An empty From is the start of
/// time, an empty Until is for good. An error names the row to fix.
pub fn access(tab: &Tab) -> anyhow::Result<Vec<Grant>> {
    anyhow::ensure!(
        tab.rows.len() <= ACCESS_ROWS,
        "Access has more than {} rows. Delete rows whose access has ended",
        ACCESS_ROWS - 1
    );
    let mut grants = Vec::new();
    for r in 1..tab.rows.len() {
        if (0..ACCESS.len()).all(|c| tab.cell(r, c).is_empty()) {
            continue;
        }
        let row = (|| {
            let key = tab.cell(r, 0);
            anyhow::ensure!(
                access::valid_key(key),
                "Key must be 16 to 128 letters, digits, - . _ or ~"
            );
            let sku = tab.cell(r, 1);
            anyhow::ensure!(
                catalog::valid_sku(sku),
                "SKU must be letters, digits, - . _ or ~"
            );
            let starts_at = date(tab.cell(r, 3))
                .map_err(|_| anyhow::anyhow!("From must be a date"))?
                .unwrap_or(0);
            let ends_at =
                date(tab.cell(r, 4)).map_err(|_| anyhow::anyhow!("Until must be a date"))?;
            anyhow::ensure!(
                ends_at.is_none_or(|end| end > starts_at),
                "Until must be after From"
            );
            let revoked = match tab.cell(r, 5).to_ascii_lowercase().as_str() {
                "" | "false" => false,
                "true" => true,
                _ => anyhow::bail!("Revoked must be ticked or not"),
            };
            Ok((!revoked).then(|| Grant {
                key: Zeroizing::new(key.into()),
                sku: sku.into(),
                starts_at,
                ends_at,
                order: tab.cell(r, 6).into(),
            }))
        })()
        .map_err(|e: anyhow::Error| anyhow::anyhow!("Access row {}: {e}", r + 1))?;
        grants.extend(row);
    }
    Ok(grants)
}
/// A Codes row: one code of a product's pool.
pub struct CodeRow {
    pub code: String,
    pub sku: String,
    /// The tab's Order cell: empty for a free code.
    pub order: String,
    /// Its row in the tab, for errors and for the order codes go out in.
    pub row: usize,
}
/// The Codes tab's rows. A code is unique in the tab. An error names the row to fix. SKUs
/// are checked against the Catalog by the caller.
pub fn codes(tab: &Tab) -> anyhow::Result<Vec<CodeRow>> {
    anyhow::ensure!(
        tab.rows.len() <= CODES_ROWS,
        "Codes has more than {} rows. Delete the rows of codes already delivered",
        CODES_ROWS - 1
    );
    let mut rows: Vec<CodeRow> = Vec::new();
    let mut seen = std::collections::HashMap::new();
    for r in 1..tab.rows.len() {
        if (0..CODES.len()).all(|c| tab.cell(r, c).is_empty()) {
            continue;
        }
        let row = (|| {
            let (code, sku, order) = (tab.cell(r, 0), tab.cell(r, 1), tab.cell(r, 2));
            anyhow::ensure!(!code.is_empty(), "add the Code");
            anyhow::ensure!(
                code.chars().count() <= crate::commerce::codes::MAX_LEN,
                "Code is longer than {} characters",
                crate::commerce::codes::MAX_LEN
            );
            anyhow::ensure!(
                catalog::valid_sku(sku),
                "SKU must be letters, digits, - . _ or ~"
            );
            anyhow::ensure!(
                order.chars().count() <= ORDER_MAX,
                "Order is longer than {ORDER_MAX} characters"
            );
            if let Some(first) = seen.insert(code, r + 1) {
                anyhow::bail!("this code is already in row {first}");
            }
            Ok(CodeRow {
                code: code.into(),
                sku: sku.into(),
                order: order.into(),
                row: r + 1,
            })
        })()
        .map_err(|e: anyhow::Error| anyhow::anyhow!("Codes row {}: {e}", r + 1))?;
        rows.push(row);
    }
    Ok(rows)
}
/// A date cell as Unix seconds, read as UTC. Google gives a date as its serial number
/// (days since 1899-12-30). Text in ISO 8601 (`2026-12-31`, `2026-12-31 18:00`,
/// `2026-12-31T18:00:00Z`) is read too. Empty is None.
pub fn date(cell: &str) -> anyhow::Result<Option<i64>> {
    if cell.is_empty() {
        return Ok(None);
    }
    if let Ok(days) = cell.parse::<f64>() {
        // Years 1900 to 9999.
        anyhow::ensure!((1.0..=2_958_465.0).contains(&days), "not a date");
        return Ok(Some(((days - 25569.0) * 86400.0).round() as i64));
    }
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(cell) {
        return Ok(Some(t.timestamp()));
    }
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(cell, format) {
            return Ok(Some(t.and_utc().timestamp()));
        }
    }
    let day = chrono::NaiveDate::parse_from_str(cell, "%Y-%m-%d")?;
    Ok(Some(
        day.and_hms_opt(0, 0, 0)
            .ok_or_else(|| anyhow::anyhow!("not a date"))?
            .and_utc()
            .timestamp(),
    ))
}
