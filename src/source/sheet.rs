//! What Stor expects in a source's tabs, whatever the tabs are named: their roles are
//! told by their content. Also the starting content Stor writes into a new source.
use crate::commerce::{
    access::{self, Access},
    ask::{self, Question},
    catalog::{self, Metadata, Price},
};
use zeroize::Zeroizing;

/// One product per row. `From` and `Until` are the sale window and `Ask` the questions put
/// to the buyer. The Stats formulas read SKU, Stock and Access (columns A, E and F), so
/// new columns go after them.
pub const CATALOG: [&str; 11] = [
    "SKU",
    "Title",
    "Description",
    "Price",
    "Stock",
    "Access",
    "From",
    "Until",
    "Ask",
    "Images",
    "Delivery",
];
/// What holding something unlocks: one row per item. Date is when it appears, Requires
/// the SKUs and orders whose holder sees it (empty: everyone).
pub const CONTENT: [&str; 5] = ["Date", "Requires", "Title", "Text", "Media"];
/// Most SKUs and orders one Content row may require.
pub const REQUIRES_MAX: usize = 20;
/// Longest Title and Text of a Content row, in characters.
pub const TITLE_MAX: usize = 200;
pub const TEXT_MAX: usize = 20_000;
/// Who holds access: one row per grant. Stor appends what paid orders grant; the
/// merchant ticks Revoked, changes dates, deletes rows or adds them by hand.
pub const ACCESS: [&str; 7] = ["Key", "SKU", "Product", "From", "Until", "Revoked", "Order"];
/// Most rows Stor reads from the Access tab, header included: it grows with every sale,
/// so past [`ROWS`] it is read on in pages of [`PAGE`].
pub const ACCESS_ROWS: usize = 50_001;
pub const PAGE: usize = 5_000;
pub const HISTORY: [&str; 11] = [
    "Date",
    "Order",
    "SKU",
    "Product",
    "Quantity",
    "Amount",
    "Token",
    "Network",
    "Status",
    "Transaction",
    "Answers",
];
/// A pool of per-unit deliveries: a row whose Order is empty is a free code of the SKU,
/// and Stor writes the order into it when the code is delivered.
pub const CODES: [&str; 3] = ["Code", "SKU", "Order"];
/// Most rows Stor reads from the Codes tab, header included. Like Access, it grows (a
/// row per unit sold), so past [`ROWS`] it is read on in pages of [`PAGE`].
pub const CODES_ROWS: usize = 50_001;
/// Longest Order cell Stor keeps, in characters.
const ORDER_MAX: usize = 200;
pub const TOKENS: [&str; 6] = [
    "Token",
    "Network",
    "Asset",
    "CoinGecko",
    "USD rate",
    "Rate time",
];
/// Where the Tokens tab fetches its rates, right of what Stor reads (column N).
const RATES_COLUMN: usize = 13;
/// The header of the Branding and Payments tabs: `Setting | Value`, then free notes.
const SETTING: [&str; 2] = ["Setting", "Value"];
const BRANDING_KEYS: [&str; 4] = ["title", "description", "website", "style"];
const PAYMENTS_KEYS: [&str; 5] = ["url", "key", "status", "events", "events secret"];
/// Most rows Stor reads from one tab: a header and 1000 products.
pub const ROWS: usize = 1001;
/// Most columns Stor reads from one tab.
pub const COLUMNS: usize = 12;

/// One tab of a source: its stable ID, its title and its first rows as text.
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: i64,
    pub title: String,
    pub rows: Vec<Vec<String>>,
}
impl Tab {
    fn cell(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.get(column))
            .map_or("", |c| c.trim())
    }
    fn is_empty(&self) -> bool {
        self.rows.iter().flatten().all(|c| c.trim().is_empty())
    }
    /// A header and nothing below it.
    fn is_bare(&self) -> bool {
        self.rows
            .iter()
            .skip(1)
            .flatten()
            .all(|c| c.trim().is_empty())
    }
    fn header_is(&self, header: &[&str]) -> bool {
        let first: Vec<&str> = (0..header.len()).map(|c| self.cell(0, c)).collect();
        first
            .iter()
            .zip(header)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
    /// The lowercase keys of a `Setting | Value` tab.
    fn keys(&self) -> Vec<String> {
        (1..self.rows.len())
            .map(|r| self.cell(r, 0).to_ascii_lowercase())
            .filter(|k| !k.is_empty())
            .collect()
    }
}

/// A value Stor writes into a source.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Header(String),
    Text(String),
    Number(f64),
    /// Unix seconds, shown as a date and time.
    Date(i64),
    Formula(String),
    /// A checkbox, ticked or not.
    Check(bool),
}
pub fn text(s: impl Into<String>) -> Cell {
    Cell::Text(s.into())
}
fn header(columns: &[&str]) -> Vec<Cell> {
    columns.iter().map(|c| Cell::Header((*c).into())).collect()
}

/// Which tab plays which role, by index into the tabs. Tabs with no content are spare.
#[derive(Debug, Default)]
pub struct Layout {
    pub catalog: Option<usize>,
    pub tokens: Option<usize>,
    pub branding: Option<usize>,
    pub payments: Option<usize>,
    pub history: Option<usize>,
    pub access: Option<usize>,
    pub content: Option<usize>,
    pub codes: Option<usize>,
    pub empty: Vec<usize>,
}
pub fn classify(tabs: &[Tab]) -> anyhow::Result<Layout> {
    let mut layout = Layout::default();
    let take = |slot: &mut Option<usize>, index: usize, name: &str| -> anyhow::Result<()> {
        anyhow::ensure!(slot.is_none(), "two tabs look like {name}. Keep one");
        *slot = Some(index);
        Ok(())
    };
    for (index, tab) in tabs.iter().enumerate() {
        if tab.is_empty() {
            layout.empty.push(index);
        } else if tab.header_is(&CATALOG) {
            take(&mut layout.catalog, index, "the Catalog")?;
        } else if tab.header_is(&TOKENS) {
            take(&mut layout.tokens, index, "Tokens")?;
        } else if tab.header_is(&HISTORY) {
            take(&mut layout.history, index, "the History")?;
        } else if tab.header_is(&ACCESS) {
            take(&mut layout.access, index, "Access")?;
        } else if tab.header_is(&CONTENT) {
            take(&mut layout.content, index, "Content")?;
        } else if tab.header_is(&CODES) {
            take(&mut layout.codes, index, "Codes")?;
        } else if tab.header_is(&SETTING) {
            let keys = tab.keys();
            if keys.iter().any(|k| k == "url" || k == "key") {
                take(&mut layout.payments, index, "Payments")?;
            } else if keys.iter().any(|k| BRANDING_KEYS.contains(&k.as_str())) {
                take(&mut layout.branding, index, "Branding")?;
            }
        }
    }
    Ok(layout)
}
/// Whether the role's tab is missing or has only its header.
pub fn wants_content(tabs: &[Tab], role: Option<usize>) -> bool {
    role.is_none_or(|i| tabs[i].is_bare())
}

/// A Tokens row: the name prices use, the exact asset, and its USD rate if it has one.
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
/// An Access row as Stor writes it: Revoked is an unticked checkbox, an access for good
/// has no Until, and a grant from the start of time no From.
pub fn access_row(grant: &Grant, product: &str) -> Vec<Cell> {
    let when = |t: Option<i64>| t.map_or_else(|| text(""), Cell::Date);
    vec![
        text(grant.key.as_str()),
        text(&grant.sku),
        text(product),
        when(Some(grant.starts_at).filter(|t| *t > 0)),
        when(grant.ends_at),
        Cell::Check(false),
        text(&grant.order),
    ]
}
pub fn access_template() -> Vec<Vec<Cell>> {
    vec![header(&ACCESS)]
}
/// A new Content tab: a note for everyone and, when the Catalog has a product with an
/// access period (`period_sku`), one for the buyers who hold it.
pub fn content_template(period_sku: Option<&str>) -> Vec<Vec<Cell>> {
    let mut rows = vec![
        header(&CONTENT),
        vec![
            text(""),
            text(""),
            text("Welcome"),
            text(
                "A row with an empty Requires is for everyone: announcements, free samples, news. Date schedules a row for later.",
            ),
            text(""),
        ],
    ];
    if let Some(sku) = period_sku {
        rows.push(vec![
            text(""),
            text(sku),
            text("For members"),
            text(format!(
                "Only whoever holds {sku} sees this, for as long as their access lasts. Requires may list several SKUs or orders (ord_…). Media takes Google Drive files shared with Stor, and links."
            )),
            text("https://picsum.photos/seed/payroof-content-1/800/600"),
        ]);
    }
    rows
}
/// The SKU of the first product of a Catalog (its rows as text) that grants access for
/// a period, if the Catalog reads.
pub fn period_sku(rows: &[Vec<String>]) -> Option<String> {
    let tab = Tab {
        id: 0,
        title: String::new(),
        rows: rows.to_vec(),
    };
    catalog(&tab)
        .ok()?
        .into_iter()
        .find(|p| p.access.is_some_and(|a| a.is_period()))
        .map(|p| p.sku)
}

/// A sample product: SKU, title, description, price, stock, access, photos (picsum
/// seeds) and delivery. None has a sale window, which would hide it in time.
type Sample = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    f64,
    &'static str,
    &'static [&'static str],
    &'static str,
);
/// A new Catalog: sample products priced in dollars, to show what a store looks like.
/// `symbol` is a token the payment server offers, for the few priced in a token. Without
/// one (a store made before its payment server is known), those are priced in dollars
/// only, which every token with a USD rate can pay.
pub fn catalog_template(symbol: Option<&str>) -> Vec<Vec<Cell>> {
    let products: [Sample; 33] = [
        (
            "starter-guide",
            "Crypto payments starter guide",
            "A 60-page guide to wallets, networks, fees and confirmations.\nPDF and EPUB, updated twice a year.",
            "12 USD",
            500.0,
            "",
            &["guide-1", "guide-2", "guide-3"],
            "Download: https://example.com/d/starter-guide (sample)",
        ),
        (
            "ui-kit",
            "Minimal UI kit",
            "120 components for Figma and Sketch: buttons, forms, cards, navigation.\nLight and dark themes included.",
            "49 USD",
            200.0,
            "",
            &["uikit-1", "uikit-2"],
            "Figma link: https://example.com/d/ui-kit (sample)",
        ),
        (
            "icon-pack",
            "Line icon pack",
            "1,400 icons in SVG, PNG and an icon font. 24 px grid, 1.5 px stroke.",
            "19 USD",
            1000.0,
            "",
            &["icons-1"],
            "Download: https://example.com/d/icons (sample)",
        ),
        (
            "photo-presets",
            "Film photo presets",
            "18 Lightroom presets inspired by classic film stock.\nWorks on desktop and mobile.",
            "15 USD",
            800.0,
            "",
            &["presets-1", "presets-2", "presets-3"],
            "Download: https://example.com/d/presets (sample)",
        ),
        (
            "font-family",
            "Grotesk font family",
            "Eight weights with italics, variable font included. Desktop and web license.",
            "39 USD",
            300.0,
            "",
            &["font-1", "font-2"],
            "Download: https://example.com/d/grotesk (sample)",
        ),
        (
            "notion-planner",
            "Notion life planner",
            "Goals, habits, reading list and weekly reviews in one Notion workspace.",
            "9 USD",
            1000.0,
            "",
            &["planner-1"],
            "Template link: https://example.com/d/planner (sample)",
        ),
        (
            "resume-kit",
            "Resume template kit",
            "Six resume layouts for Word, Pages and Google Docs, with cover letters.",
            "14 USD",
            600.0,
            "",
            &["resume-1", "resume-2"],
            "Download: https://example.com/d/resume (sample)",
        ),
        (
            "course-solidity",
            "Solidity from zero",
            "Video course, 9 hours across 42 lessons, with exercises and a final project.\nLifetime access.",
            "79 USD",
            150.0,
            "lifetime",
            &["solidity-1", "solidity-2", "solidity-3"],
            "Course access code: SAMPLE-SOL-0001",
        ),
        (
            "course-photo",
            "Mobile photography course",
            "Shoot and edit better photos with your phone: 3 hours, 20 lessons.",
            "29 USD",
            300.0,
            "lifetime",
            &["mobilephoto-1"],
            "Course access code: SAMPLE-PHO-0001",
        ),
        (
            "ebook-trading",
            "Market structure handbook",
            "An introduction to order books, liquidity and price discovery. 140 pages.",
            "18 USD",
            400.0,
            "",
            &["handbook-1", "handbook-2"],
            "Download: https://example.com/d/handbook (sample)",
        ),
        (
            "music-loops",
            "Lo-fi loop pack",
            "250 royalty-free loops: drums, keys, bass and textures at 70–90 BPM.",
            "24 USD",
            500.0,
            "",
            &["loops-1", "loops-2"],
            "Download: https://example.com/d/loops (sample)",
        ),
        (
            "sound-effects",
            "Interface sound effects",
            "120 short sounds for apps and games, WAV and OGG.",
            "11 USD",
            700.0,
            "",
            &["sfx-1"],
            "Download: https://example.com/d/sfx (sample)",
        ),
        (
            "stock-photos",
            "City at night photo set",
            "40 high-resolution photos, 6000 × 4000 px, commercial license.",
            "35 USD",
            250.0,
            "",
            &["city-1", "city-2", "city-3"],
            "Download: https://example.com/d/city (sample)",
        ),
        (
            "wallpapers",
            "Abstract wallpapers",
            "30 wallpapers for desktop and phone, up to 6K.",
            "5 USD",
            2000.0,
            "",
            &["wallpaper-1", "wallpaper-2"],
            "Download: https://example.com/d/wallpapers (sample)",
        ),
        (
            "mockups",
            "Device mockups",
            "Photoreal phone, laptop and tablet mockups as layered PSD files.",
            "22 USD",
            400.0,
            "",
            &["mockup-1"],
            "Download: https://example.com/d/mockups (sample)",
        ),
        (
            "plugin-pro",
            "Pro plugin license",
            "One-year license for one site, with updates and email support.",
            "59 USD",
            100.0,
            "1 year",
            &["plugin-1"],
            "License key: SAMPLE-PLG-0000-0000",
        ),
        (
            "app-license",
            "Desktop app lifetime license",
            "Lifetime license for two computers. Works offline.",
            "45 USD",
            300.0,
            "lifetime",
            &["app-1", "app-2"],
            "License key: SAMPLE-APP-0000-0000",
        ),
        (
            "api-credits",
            "API credits, 100,000 calls",
            "Prepaid credits for the sample API. They never expire.",
            "30 USD",
            1000.0,
            "",
            &["api-1"],
            "Credit code: SAMPLE-API-100K",
        ),
        (
            "membership-month",
            "Community membership, 1 month",
            "Access to the private forum, monthly live sessions and the archive.",
            "10 USD",
            500.0,
            "1 month",
            &["community-1"],
            "Invite link: https://example.com/join (sample)",
        ),
        (
            "membership-year",
            "Community membership, 1 year",
            "Twelve months for the price of ten.",
            "100 USD",
            200.0,
            "1 year",
            &["community-2"],
            "Invite link: https://example.com/join-year (sample)",
        ),
        (
            "consulting-hour",
            "One-hour consulting call",
            "A video call about payments, wallets or your product.\nBook a time after paying.",
            "150 USD",
            10.0,
            "",
            &["call-1"],
            "Booking link: https://example.com/book (sample)",
        ),
        (
            "code-review",
            "Smart contract review",
            "A written review of one contract up to 500 lines, delivered within 5 days.",
            "400 USD",
            3.0,
            "",
            &["review-1", "review-2"],
            "Send your contract to review@example.com with this code: SAMPLE-REV-01",
        ),
        (
            "gift-card-25",
            "Gift card, $25",
            "A store gift card worth $25. Code by email after payment.",
            "25 USD",
            100.0,
            "",
            &["gift-1"],
            "Gift card code: SAMPLE-GIFT-0025",
        ),
        (
            "gift-card-100",
            "Gift card, $100",
            "A store gift card worth $100.",
            "100 USD",
            50.0,
            "",
            &["gift-2"],
            "Gift card code: SAMPLE-GIFT-0100",
        ),
        (
            "ticket-meetup",
            "Meetup ticket",
            "Entry to the monthly meetup, drinks included. Show the code at the door.",
            "20 USD",
            80.0,
            "",
            &["meetup-1", "meetup-2"],
            "Ticket: SAMPLE-MEET-0001",
        ),
        (
            "ticket-workshop",
            "Workshop ticket",
            "A full-day hands-on workshop, lunch included.",
            "120 USD",
            25.0,
            "",
            &["workshop-1"],
            "Ticket: SAMPLE-WORK-0001",
        ),
        (
            "recipe-book",
            "Plant-based recipe book",
            "85 recipes with photos and shopping lists. PDF.",
            "16 USD",
            600.0,
            "",
            &["recipes-1", "recipes-2", "recipes-3"],
            "Download: https://example.com/d/recipes (sample)",
        ),
        (
            "workout-plan",
            "12-week workout plan",
            "A progressive home plan with video demos for every exercise.",
            "27 USD",
            500.0,
            "",
            &["workout-1"],
            "Plan link: https://example.com/d/workout (sample)",
        ),
        (
            "language-pack",
            "Spanish phrase pack",
            "1,000 phrases with audio by native speakers, for Anki and Quizlet.",
            "13 USD",
            700.0,
            "",
            &["spanish-1"],
            "Download: https://example.com/d/spanish (sample)",
        ),
        (
            "game-skin",
            "Game skin bundle",
            "Five character skins and an emote for the sample game.",
            "8 USD",
            0.0,
            "",
            &["skins-1", "skins-2"],
            "Redeem code: SAMPLE-SKIN-0001",
        ),
        (
            "token-sticker",
            "Sticker pack, paid in token",
            "Twelve digital stickers, priced in a token instead of dollars.",
            "3 TOKEN",
            1000.0,
            "",
            &["stickers-1"],
            "Download: https://example.com/d/stickers (sample)",
        ),
        (
            "donation",
            "Support the project",
            "Pay what you like, as several fixed amounts in a token or in dollars.",
            "5 USD\n10 TOKEN",
            10000.0,
            "",
            &["support-1"],
            "Thank you for your support!",
        ),
        (
            "sponsor-slot",
            "Sponsor slot, top of the README",
            "Your logo and link at the top of the project's README and website for a month.\nOne sponsor at a time: renew before it ends to keep the slot.",
            "50 USD",
            1.0,
            "1 month",
            &["sponsor-1"],
            "Send your logo and link to sponsors@example.com with your access key (sample)",
        ),
    ];
    let mut rows = vec![header(&CATALOG)];
    for (sku, title, description, price, stock, access, photos, delivery) in products {
        let images: Vec<String> = photos
            .iter()
            .map(|seed| format!("https://picsum.photos/seed/payroof-{seed}/800/600"))
            .collect();
        rows.push(vec![
            text(sku),
            text(title),
            text(description),
            text(sample_price(price, symbol)),
            Cell::Number(stock),
            text(access),
            text(""),
            text(""),
            text(sample_ask(sku)),
            text(images.join("\n")),
            text(delivery),
        ]);
    }
    rows
}
/// What a sample product asks its buyer: the two that need to know something. A line
/// ending in `(optional)` may be left unanswered.
fn sample_ask(sku: &str) -> &'static str {
    match sku {
        "ticket-meetup" => "Name on the ticket",
        "code-review" => "Link to the contract or repository\nAnything we should know? (optional)",
        _ => "",
    }
}
/// A sample price with `TOKEN` as the server's token. Without one, its dollar lines
/// (or the token's amount in dollars, when it has none).
fn sample_price(price: &str, symbol: Option<&str>) -> String {
    if let Some(symbol) = symbol {
        return price.replace("TOKEN", symbol);
    }
    let dollars: Vec<&str> = price.lines().filter(|l| !l.contains("TOKEN")).collect();
    if dollars.is_empty() {
        price.replace("TOKEN", "USD")
    } else {
        dollars.join("\n")
    }
}
/// A new Tokens tab: every token the payment server offers, one row per network. Dollar
/// stablecoins start at a rate of 1. Other tokens with a known CoinGecko ID get formulas
/// for their rate and for when CoinGecko priced it, both read from the cell in column N
/// (Stor rewrites that cell before rates age, which makes Google fetch them again).
/// Any rate can be typed over. A typed rate has no time.
pub fn tokens_template(assets: &[serde_json::Value]) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&TOKENS)];
    for asset in assets {
        let symbol = asset["symbol"].as_str().unwrap_or_default();
        let gecko = coingecko(symbol);
        let row = rows.len() + 1;
        let fixed = ["USDC", "USDT", "DAI"].contains(&symbol.to_ascii_uppercase().as_str());
        // CoinGecko's answer, `{"ethereum":{"usd":4012.5,"last_updated_at":1760000000}}`,
        // lands in row 1 from column N split at its commas. Joined again, a pattern finds
        // this row's ID and reads its price or its time.
        let read = |value: &str| {
            Cell::Formula(format!(
                "=IFERROR(VALUE(SUBSTITUTE(REGEXEXTRACT(\",\"&TEXTJOIN(\",\",TRUE,$N$1:$AZ$3),\"\\W\"&D{row}&\"\\W+{value}\"),\".\",MID(1/2,2,1))),\"\")"
            ))
        };
        let (rate, time) = if fixed {
            (Cell::Number(1.0), text(""))
        } else if gecko.is_empty() {
            (text(""), text(""))
        } else {
            (
                read("usd\\W+([0-9.eE+-]+)"),
                read("usd\\W+[0-9.eE+-]+\\W+last_updated_at\\W+([0-9]+)"),
            )
        };
        rows.push(vec![
            text(symbol),
            text(asset["network"].as_str().unwrap_or_default()),
            text(asset["id"].as_str().unwrap_or_default()),
            text(gecko),
            rate,
            time,
        ]);
    }
    rows
}
/// The cell the Tokens tab's rate formulas read: CoinGecko's prices for every ID in
/// column D.
pub fn rates_source() -> (usize, Vec<Vec<Cell>>) {
    (
        RATES_COLUMN,
        vec![vec![Cell::Formula(
            "=IMPORTDATA(\"https://api.coingecko.com/api/v3/simple/price?vs_currencies=usd&include_last_updated_at=true&ids=\"&TEXTJOIN(\",\",TRUE,UNIQUE(D2:D)))".into(),
        )]],
    )
}
/// CoinGecko's ID of common tokens. Others are left for the merchant.
fn coingecko(symbol: &str) -> &'static str {
    match symbol.to_ascii_uppercase().as_str() {
        "ETH" => "ethereum",
        "WETH" => "weth",
        "USDC" => "usd-coin",
        "USDT" => "tether",
        "DAI" => "dai",
        "POL" | "MATIC" => "polygon-ecosystem-token",
        "BNB" => "binancecoin",
        "WBTC" => "wrapped-bitcoin",
        "ARB" => "arbitrum",
        "OP" => "optimism",
        "EURC" => "euro-coin",
        _ => "",
    }
}
/// A new Branding tab: every setting with a sample value and what it does.
pub fn branding_template(store: &str) -> Vec<Vec<Cell>> {
    vec![
        header(&["Setting", "Value", "Notes"]),
        vec![
            text("Title"),
            text(store),
            text("The store's name. Required."),
        ],
        vec![
            text("Description"),
            text("Digital goods, delivered the moment your payment confirms."),
            text("Shown under the name."),
        ],
        vec![
            text("Website"),
            text(""),
            text("Optional HTTPS link to your site."),
        ],
        vec![
            text("Style"),
            text("auto"),
            text(
                "The theme, then optional CSS after it. light or dark fixes the theme for everyone. auto follows each visitor's system and lets them switch. E.g. dark .store { --store-accent: #c2410c; }",
            ),
        ],
    ]
}
/// A new Payments tab: the payment server's URL and KEY (from the Wallet), and the line
/// where Stor reports how the store is doing.
pub fn payments_template(url: &str, key: &str) -> Vec<Vec<Cell>> {
    vec![
        header(&["Setting", "Value", "Notes"]),
        vec![
            text("URL"),
            text(url),
            text(
                "Where payments are made: your Payroof server and project. Payroof Wallet → Project → Stores → Connect store gives it.",
            ),
        ],
        vec![
            text("KEY"),
            text(key),
            text(
                "Lets Stor create a payment address for each order. It can't move funds. From the same place as URL.",
            ),
        ],
        vec![text("STATUS"), text("Starting…"), text("Written by Stor.")],
        vec![
            text("EVENTS"),
            text(""),
            text(
                "Optional. An HTTPS address of your own that Stor tells when an order is paid, paid late or needs your review (signed JSON).",
            ),
        ],
        vec![text("EVENTS SECRET"), text(""), text(EVENTS_SECRET_NOTE)],
    ]
}
/// What the EVENTS SECRET row says of itself.
pub const EVENTS_SECRET_NOTE: &str = "Signs the events (HMAC-SHA256). Stor fills it in when EVENTS is set; clear it to get a new one.";
pub fn history_template() -> Vec<Vec<Cell>> {
    vec![header(&HISTORY)]
}
/// A Codes tab: its header. Stor never makes one by itself: it is the merchant's.
pub fn codes_template() -> Vec<Vec<Cell>> {
    vec![header(&CODES)]
}
/// The tabs a merchant may make by hand instead, as Stor would fill them: named by
/// file, since an imported CSV becomes a tab of that name. Tokens has its header only.
/// Stor lists the payment server's tokens in it. Payments' URL and KEY are left empty.
pub const SAMPLE_TABLES: [&str; 8] = [
    "Catalog", "Tokens", "Branding", "Payments", "Access", "Content", "Codes", "History",
];
pub fn sample_table(name: &str) -> Option<Vec<Vec<Cell>>> {
    Some(match name {
        "Catalog" => catalog_template(None),
        "Tokens" => vec![header(&TOKENS)],
        "Branding" => branding_template("My store"),
        "Payments" => payments_template("", ""),
        "Access" => access_template(),
        "Content" => content_template(period_sku(&render(&catalog_template(None))).as_deref()),
        "Codes" => codes_template(),
        "History" => history_template(),
        _ => return None,
    })
}
/// Cells as the text a source reads back.
pub fn render(rows: &[Vec<Cell>]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|cell| match cell {
                    Cell::Header(s) | Cell::Text(s) | Cell::Formula(s) => s.clone(),
                    Cell::Number(n) => n.to_string(),
                    Cell::Date(t) => t.to_string(),
                    Cell::Check(b) => b.to_string(),
                })
                .collect()
        })
        .collect()
}
/// Rows as CSV, which Google Sheets imports with formulas as formulas.
pub fn csv(rows: &[Vec<Cell>]) -> anyhow::Result<String> {
    let mut out = csv::Writer::from_writer(Vec::new());
    for row in render(rows) {
        out.write_record(&row)?;
    }
    Ok(String::from_utf8(out.into_inner()?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_without_a_known_token_are_priced_in_dollars_only() {
        assert_eq!(sample_price("3 TOKEN", Some("ETH")), "3 ETH");
        assert_eq!(
            sample_price("5 USD\n10 TOKEN", Some("DAI")),
            "5 USD\n10 DAI"
        );
        assert_eq!(sample_price("3 TOKEN", None), "3 USD");
        assert_eq!(sample_price("5 USD\n10 TOKEN", None), "5 USD");
        // Every price of the sample catalog then names dollars, which any token with
        // a USD rate pays, whatever the payment server offers.
        for row in &catalog_template(None)[1..] {
            let Cell::Text(price) = &row[3] else {
                panic!("price cell")
            };
            assert!(price.lines().all(|l| l.ends_with(" USD")), "{price:?}");
        }
    }
    fn tab(id: i64, title: &str, rows: &[&[&str]]) -> Tab {
        Tab {
            id,
            title: title.into(),
            rows: rows
                .iter()
                .map(|r| r.iter().map(|c| c.to_string()).collect())
                .collect(),
        }
    }
    #[test]
    fn roles_come_from_content_not_names() {
        let tabs = [
            tab(1, "Sheet1", &[]),
            tab(
                2,
                "Shop",
                &[&[
                    "sku",
                    "TITLE",
                    "Description",
                    "Price",
                    "Stock",
                    "access",
                    "from",
                    "Until",
                    "ASK",
                    "Images",
                    "Delivery",
                ]],
            ),
            tab(3, "Look", &[&["Setting", "Value"], &["Title", "Mine"]]),
            tab(
                4,
                "Money",
                &[&["Setting", "Value"], &["URL", "x"], &["KEY", "y"]],
            ),
            tab(5, "Notes", &[&["anything"]]),
        ];
        let layout = classify(&tabs).unwrap();
        assert_eq!(
            (
                layout.catalog,
                layout.branding,
                layout.payments,
                layout.history
            ),
            (Some(1), Some(2), Some(3), None)
        );
        assert_eq!(layout.empty, vec![0]);
        assert!(wants_content(&tabs, layout.catalog));
        assert!(!wants_content(&tabs, layout.branding));
        let twice = [tabs[1].clone(), tabs[1].clone()];
        assert!(classify(&twice).is_err());
    }
    #[test]
    fn rows_parse_with_their_row_named_in_errors() {
        let good = tab(
            1,
            "C",
            &[
                &CATALOG,
                &[
                    "a-1",
                    "A",
                    "",
                    "5 USDC, 0.01 ETH",
                    "3",
                    "1 month",
                    "2026-01-01",
                    "46054.5",
                    "Name\nNote (optional)",
                    "https://x.example/a.png",
                    "code",
                ],
                &["", "", "", "", "", "", "", "", "", "", ""],
            ],
        );
        let rows = catalog(&good).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].quantity, rows[0].prices.len()), (3, 2));
        assert_eq!(
            rows[0].access.map(|a| a.to_string()).as_deref(),
            Some("1 month")
        );
        assert_eq!(rows[0].images, ["https://x.example/a.png"]);
        assert_eq!(rows[0].delivery.as_str(), "code");
        // The window as dates, and the questions with their optional one.
        assert_eq!(
            (rows[0].from, rows[0].until),
            (Some(1_767_225_600), Some(1_769_947_200))
        );
        assert_eq!(
            rows[0]
                .questions
                .iter()
                .map(|q| q.required)
                .collect::<Vec<_>>(),
            [true, false]
        );
        let open = tab(
            1,
            "C",
            &[
                &CATALOG,
                &["a", "A", "", "5 USDC", "1", "", "", "", "", "", ""],
            ],
        );
        let open = catalog(&open).unwrap();
        assert_eq!(
            (open[0].from, open[0].until, open[0].questions.len()),
            (None, None, 0)
        );
        let wrong = |row: [&str; 11]| {
            catalog(&tab(1, "C", &[&CATALOG, &row]))
                .err()
                .unwrap()
                .to_string()
        };
        let access = wrong(["a", "A", "", "5 USDC", "1", "forever", "", "", "", "", ""]);
        assert!(
            access.starts_with("Catalog row 2: write Access"),
            "{access}"
        );
        let bad = wrong(["a", "A", "", "5", "1", "", "", "", "", "", ""]);
        assert!(bad.starts_with("Catalog row 2:"), "{bad}");
        assert!(
            catalog(&tab(
                1,
                "C",
                &[
                    &CATALOG,
                    &["a", "A", "", "5 USDC", "1.5", "", "", "", "", "", ""]
                ]
            ))
            .is_err()
        );
        for (from, until, ask, error) in [
            ("soon", "", "", "Catalog row 2: From must be a date"),
            ("", "31/12/2026", "", "Catalog row 2: Until must be a date"),
            (
                "2026-02-01",
                "2026-01-01",
                "",
                "Catalog row 2: Until must be after From",
            ),
            (
                "2026-02-01",
                "2026-02-01",
                "",
                "Catalog row 2: Until must be after From",
            ),
            (
                "",
                "",
                "a\nb\nc\nd\ne\nf",
                "Catalog row 2: Ask has more than 5 questions",
            ),
        ] {
            let message = wrong(["a", "A", "", "5 USDC", "1", "", from, until, ask, "", ""]);
            assert_eq!(message, error);
        }
        // Only an Until, or only a From, is a window open on one side.
        let one = tab(
            1,
            "C",
            &[
                &CATALOG,
                &[
                    "a",
                    "A",
                    "",
                    "5 USDC",
                    "1",
                    "",
                    "",
                    "2026-02-01",
                    "",
                    "",
                    "",
                ],
            ],
        );
        assert_eq!(catalog(&one).unwrap()[0].until, Some(1_769_904_000));
    }
    #[test]
    fn codes_rows_are_a_pool_with_their_row_named_in_errors() {
        let t = tab(
            1,
            "K",
            &[
                &CODES,
                &["AAA-1", "key", ""],
                &["", "", ""],
                &["BBB-2", "key", "ord_x"],
                &["https://dl.example/1", "link", ""],
            ],
        );
        let rows = codes(&t).unwrap();
        assert_eq!(
            rows.iter()
                .map(|c| (c.code.as_str(), c.sku.as_str(), c.order.as_str(), c.row))
                .collect::<Vec<_>>(),
            [
                ("AAA-1", "key", "", 2),
                ("BBB-2", "key", "ord_x", 4),
                ("https://dl.example/1", "link", "", 5)
            ]
        );
        let long = "é".repeat(500);
        let too_long = "é".repeat(501);
        for (row, error) in [
            (["", "key", ""], "Codes row 3: add the Code"),
            (["A", "", ""], "Codes row 3: SKU must be"),
            (["A", "a b", ""], "Codes row 3: SKU must be"),
            (
                ["AAA-1", "key", ""],
                "Codes row 3: this code is already in row 2",
            ),
            (
                ["AAA-1", "other", ""],
                "Codes row 3: this code is already in row 2",
            ),
            (
                [too_long.as_str(), "key", ""],
                "Codes row 3: Code is longer than 500 characters",
            ),
        ] {
            let tab = tab(1, "K", &[&CODES, &["AAA-1", "key", ""], &row]);
            let message = codes(&tab).err().unwrap().to_string();
            assert!(message.starts_with(error), "{message}");
        }
        assert!(codes(&tab(1, "K", &[&CODES, &[long.as_str(), "key", ""]])).is_ok());
        // The most rows: a header and 50,000 codes.
        let mut full = tab(1, "K", &[&CODES]);
        full.rows
            .extend((0..CODES_ROWS - 1).map(|n| vec![format!("c{n}"), "key".into()]));
        assert_eq!(codes(&full).unwrap().len(), 50_000);
        full.rows.push(vec!["one more".into(), "key".into()]);
        let message = codes(&full).err().unwrap().to_string();
        assert!(
            message.starts_with("Codes has more than 50000 rows"),
            "{message}"
        );
    }
    #[test]
    fn tokens_rows_name_exact_assets() {
        let t = tab(
            1,
            "T",
            &[
                &TOKENS,
                &[
                    "USDC",
                    "Base",
                    "eip155:8453/erc20:0x833589fcd6edb6e08f4c7c32d4f71b54bda02913",
                    "usd-coin",
                    "0.9998",
                ],
                &["ETH", "Base", "eip155:8453/slip44:60", "ethereum", "#N/A"],
            ],
        );
        let rows = tokens(&t).unwrap();
        assert_eq!((rows[0].rate, rows[1].rate), (Some(0.9998), None));
        assert_eq!(rows[0].updated, None);
        let timed = tab(
            1,
            "T",
            &[
                &TOKENS,
                &[
                    "ETH",
                    "Base",
                    "eip155:8453/slip44:60",
                    "ethereum",
                    "4012.5",
                    "1760000000",
                ],
            ],
        );
        assert_eq!(tokens(&timed).unwrap()[0].updated, Some(1_760_000_000));
        for bad in [
            ["USD", "x", "eip155:1/slip44:60", "", ""],
            ["ETH", "x", "ethereum", "", ""],
            ["ETH", "x", "eip155:1/erc20:0xABC", "", ""],
        ] {
            assert!(tokens(&tab(1, "T", &[&TOKENS, &bad])).is_err(), "{bad:?}");
        }
        let twice = tab(
            1,
            "T",
            &[
                &TOKENS,
                &["A", "", "eip155:1/slip44:60", "", ""],
                &["B", "", "eip155:1/slip44:60", "", ""],
            ],
        );
        assert!(
            tokens(&twice)
                .err()
                .unwrap()
                .to_string()
                .starts_with("Tokens row 3:")
        );
    }
    #[test]
    fn access_rows_grant_until_revoked_with_their_row_named_in_errors() {
        let key = "6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b";
        let t = tab(
            1,
            "A",
            &[
                &ACCESS,
                // As Stor appends it: serial dates and an unticked box.
                &[key, "slot", "Slot", "46023", "46054.5", "false", "ord_1"],
                // Typed by hand: ISO text, no From, no Until (for good).
                &[key, "app", "", "", "", "", ""],
                &[key, "pro", "", "2026-01-01", "2026-02-01 12:30", "", ""],
                // Revoked grants nothing.
                &[key, "old", "", "", "", "true", ""],
                &["", "", "", "", "", "", ""],
            ],
        );
        let grants = access(&t).unwrap();
        assert_eq!(grants.len(), 3);
        assert_eq!(
            (grants[0].starts_at, grants[0].ends_at),
            (1_767_225_600, Some(1_769_947_200))
        );
        assert_eq!(grants[0].order, "ord_1");
        assert_eq!((grants[1].starts_at, grants[1].ends_at), (0, None));
        assert_eq!(
            (grants[2].starts_at, grants[2].ends_at),
            (1_767_225_600, Some(1_769_949_000))
        );
        for (row, error) in [
            (["short", "app", "", "", "", "", ""], "Access row 2: Key"),
            ([key, "a b", "", "", "", "", ""], "Access row 2: SKU"),
            ([key, "app", "", "soon", "", "", ""], "Access row 2: From"),
            (
                [key, "app", "", "", "31/12/2026", "", ""],
                "Access row 2: Until must be a date",
            ),
            (
                [key, "app", "", "2026-02-01", "2026-01-01", "", ""],
                "Access row 2: Until must be after",
            ),
            ([key, "app", "", "", "", "yes", ""], "Access row 2: Revoked"),
        ] {
            let message = access(&tab(1, "A", &[&ACCESS, &row]))
                .err()
                .unwrap()
                .to_string();
            assert!(message.starts_with(error), "{message}");
        }
        // What Stor writes reads back as the same grant.
        let written = access_row(&grants[0], "Slot");
        assert_eq!(written[5], Cell::Check(false));
        assert_eq!(written[3], Cell::Date(1_767_225_600));
        assert_eq!(access_row(&grants[1], "")[3], text(""));
    }
    #[test]
    fn content_rows_read_when_for_whom_and_what_with_their_row_named_in_errors() {
        let id = "1AbCdEfGhIjKlMnOpQrStUvWxYz_-0123";
        let media = format!("https://drive.google.com/file/d/{id}/view, https://a.example/x.png");
        let t = tab(
            1,
            "C",
            &[
                &CONTENT,
                &["", "", "Welcome", "Hi", ""],
                // As Google gives a date, requirements in any separator and a repeat.
                &["46023", "pro, ord_Ab-1\nplan pro", "", "Text", &media],
                &["", "", "", "", ""],
                &["2026-01-01 12:30", "", "", "", "https://a.example/a.mp4"],
            ],
        );
        let rows = content(&t).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            (rows[0].date, rows[0].requires.len(), rows[0].row),
            (None, 0, 2)
        );
        assert_eq!(rows[1].date, Some(1_767_225_600));
        assert_eq!(rows[1].requires, ["pro", "ord_Ab-1", "plan"]);
        assert_eq!(
            rows[1].media,
            [format!("drive:{id}"), "https://a.example/x.png".into()]
        );
        assert_eq!((rows[2].date, rows[2].row), (Some(1_767_270_600), 5));
        for (cells, error) in [
            (["x", "", "T", "", ""], "Content row 2: Date must be a date"),
            (
                ["", "a/b", "T", "", ""],
                "Content row 2: Requires lists SKUs",
            ),
            (["", "", "", "", ""], ""),
            (
                ["2026-01-01", "", "", "", ""],
                "Content row 2: add a Title, Text or Media",
            ),
            (
                ["", "", "T", "", "ftp://a.example/x"],
                "Content row 2: Media:",
            ),
        ] {
            let result = content(&tab(1, "C", &[&CONTENT, &cells]));
            match error {
                "" => assert!(result.unwrap().is_empty()),
                _ => {
                    let message = result.err().unwrap().to_string();
                    assert!(message.starts_with(error), "{message}");
                }
            }
        }
        let too_many = (1..=21)
            .map(|n| format!("s{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        let twenty = (1..=20)
            .map(|n| format!("s{n}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(content(&tab(1, "C", &[&CONTENT, &["", &twenty, "T", "", ""]])).is_ok());
        let message = content(&tab(1, "C", &[&CONTENT, &["", &too_many, "T", "", ""]]))
            .err()
            .unwrap()
            .to_string();
        assert_eq!(
            message,
            "Content row 2: Requires lists more than 20 SKUs and orders"
        );
        // Characters, not bytes, are counted.
        let (title, text) = ("é".repeat(TITLE_MAX), "é".repeat(TEXT_MAX));
        assert!(content(&tab(1, "C", &[&CONTENT, &["", "", &title, &text, ""]])).is_ok());
        let over = "é".repeat(TEXT_MAX + 1);
        assert!(content(&tab(1, "C", &[&CONTENT, &["", "", "T", &over, ""]])).is_err());
        let elf = "é".repeat(TITLE_MAX + 1);
        assert!(content(&tab(1, "C", &[&CONTENT, &["", "", &elf, "", ""]])).is_err());
        let many = (1..=11)
            .map(|n| format!("https://a.example/{n}.png"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(content(&tab(1, "C", &[&CONTENT, &["", "", "T", "", &many]])).is_err());
    }
    #[test]
    fn settings_tabs_read_their_keys() {
        let p = tab(
            1,
            "P",
            &[
                &["Setting", "Value"],
                &["url", "u"],
                &["Key", "k"],
                &["STATUS", "Live"],
            ],
        );
        let parsed = payments(&p).unwrap();
        assert_eq!(parsed.server.as_ref().map(|s| s.0.as_str()), Some("u"));
        assert_eq!(parsed.status_row, Some(3));
        let b = tab(
            1,
            "B",
            &[&["Setting", "Value"], &["Title", "New"], &["Website", ""]],
        );
        let metadata = branding(&b, Metadata::new("old")).unwrap();
        assert_eq!((metadata.title.as_str(), metadata.website), ("New", None));
        assert_eq!(
            (metadata.theme.as_str(), metadata.style.as_str()),
            ("auto", "")
        );
        // Style: a leading light, dark or auto is the theme, and the rest is CSS.
        for (cell, theme, css) in [
            ("dark", "dark", ""),
            ("  Light ", "light", ""),
            ("AUTO", "auto", ""),
            (
                "dark\n:root { --store-accent: red; }",
                "dark",
                ":root { --store-accent: red; }",
            ),
            (
                ".store { --store-accent: red; }",
                "auto",
                ".store { --store-accent: red; }",
            ),
            ("darkness { color: red }", "auto", "darkness { color: red }"),
            ("", "auto", ""),
        ] {
            let b = tab(
                1,
                "B",
                &[&["Setting", "Value"], &["Title", "T"], &["Style", cell]],
            );
            let metadata = branding(&b, Metadata::new("old")).unwrap();
            assert_eq!(
                (metadata.theme.as_str(), metadata.style.as_str()),
                (theme, css)
            );
        }
        let unknown = tab(1, "B", &[&["Setting", "Value"], &["Colour", "red"]]);
        assert!(branding(&unknown, Metadata::new("x")).is_err());
    }
    #[test]
    fn templates_are_what_classify_recognizes() {
        let render = |rows: Vec<Vec<Cell>>| -> Vec<Vec<String>> {
            rows.into_iter()
                .map(|r| {
                    r.into_iter()
                        .map(|c| match c {
                            Cell::Header(s) | Cell::Text(s) | Cell::Formula(s) => s,
                            Cell::Number(n) => n.to_string(),
                            Cell::Date(d) => d.to_string(),
                            Cell::Check(b) => b.to_string(),
                        })
                        .collect()
                })
                .collect()
        };
        let tabs = [
            Tab {
                id: 1,
                title: "Catalog".into(),
                rows: render(catalog_template(Some("USDC"))),
            },
            Tab {
                id: 2,
                title: "Branding".into(),
                rows: render(branding_template("shop")),
            },
            Tab {
                id: 3,
                title: "Payments".into(),
                rows: render(payments_template("", "")),
            },
            Tab {
                id: 4,
                title: "History".into(),
                rows: render(history_template()),
            },
            Tab {
                id: 6,
                title: "Access".into(),
                rows: render(access_template()),
            },
            Tab {
                id: 7,
                title: "Content".into(),
                rows: render(content_template(Some("pro"))),
            },
            Tab {
                id: 8,
                title: "Codes".into(),
                rows: render(codes_template()),
            },
            Tab {
                id: 5,
                title: "Tokens".into(),
                rows: render(tokens_template(&[
                    serde_json::json!({"id":"eip155:1/erc20:0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48","symbol":"USDC","network":"Ethereum"}),
                    serde_json::json!({"id":"eip155:1/slip44:60","symbol":"ETH","network":"Ethereum"}),
                    serde_json::json!({"id":"eip155:31337/erc20:0x5fbdb2315678afecb367f032d93f642f64180aa3","symbol":"TEST","network":"Anvil"}),
                ])),
            },
        ];
        let layout = classify(&tabs).unwrap();
        assert_eq!(
            (
                layout.catalog,
                layout.branding,
                layout.payments,
                layout.history,
                layout.access,
                layout.tokens
            ),
            (Some(0), Some(1), Some(2), Some(3), Some(4), Some(7))
        );
        assert!(access(&tabs[4]).unwrap().is_empty());
        assert_eq!((layout.content, layout.codes), (Some(5), Some(6)));
        assert!(codes(&tabs[6]).unwrap().is_empty());
        let notes = content(&tabs[5]).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[1].requires, ["pro"]);
        assert_eq!(content_template(None).len(), 2);
        let products = catalog(&tabs[0]).unwrap();
        assert!(products.len() >= 30);
        // Some samples sell access for good, some for a period, one a single slot.
        assert!(products.iter().any(|p| p.access == Some(Access::Lifetime)));
        assert!(
            products
                .iter()
                .any(|p| p.access.is_some_and(|a| a.is_period()))
        );
        assert!(
            products
                .iter()
                .any(|p| p.access.is_some() && p.quantity == 1)
        );
        assert!(products.iter().any(|p| p.images.len() == 3));
        assert!(products.iter().any(|p| p.quantity == 0));
        // Stablecoins start at 1, ETH reads CoinGecko, an unknown token waits for a rate.
        let tokens = tokens(&tabs[7]).unwrap();
        assert_eq!(
            tokens.iter().map(|t| t.rate).collect::<Vec<_>>(),
            [Some(1.0), None, None]
        );
        assert_eq!(tabs[7].rows[2][3], "ethereum");
        assert!(tabs[7].rows[2][4].contains("D3"));
        assert!(tabs[7].rows[2][5].contains("last_updated_at"));
        assert_eq!(tabs[7].rows[1][5], "");
        assert!(
            render(vec![rates_source().1[0].clone()])[0][0]
                .contains("include_last_updated_at=true")
        );
        assert_eq!(
            branding(&tabs[1], Metadata::new("x")).unwrap().title,
            "shop"
        );
        assert!(payments(&tabs[2]).unwrap().server.is_none());
    }
}
