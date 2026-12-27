//! Reading a source's tabs: what each role's rows mean.
use super::*;

/// Every row of a tab that reads, and what is wrong with the others.
pub struct Reading<T> {
    pub rows: Vec<T>,
    pub wrong: Vec<Problem>,
}
/// Reads each filled row of `table` with `read`, which is given the row's index.
fn each<T>(
    table: &Table<'_>,
    mut read: impl FnMut(usize) -> anyhow::Result<Option<T>>,
) -> Reading<T> {
    let mut out = Reading {
        rows: Vec::new(),
        wrong: Vec::new(),
    };
    for r in table.filled() {
        match read(r) {
            Ok(row) => out.rows.extend(row),
            Err(error) => out.wrong.push(table.role.wrong_at(r, error)),
        }
    }
    out
}
impl<T> Reading<T> {
    /// The rows, when none is wrong.
    fn whole(self) -> Result<Vec<T>, Problem> {
        match self.wrong.into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(self.rows),
        }
    }
}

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
pub fn tokens(tab: &Tab) -> Result<Vec<TokenRow>, Problem> {
    let table = tab.table(&TOKENS)?;
    let mut assets: Vec<String> = Vec::new();
    each(&table, |r| {
        let (symbol, asset) = (table.get(r, "Token"), table.get(r, "Asset"));
        if symbol.is_empty() && asset.is_empty() {
            return Ok(None);
        }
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
            !assets.iter().any(|known| known == asset),
            "{asset} is listed twice"
        );
        assets.push(asset.into());
        Ok(Some(TokenRow {
            symbol: symbol.into(),
            asset: asset.into(),
            rate: table
                .get(r, "USD rate")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0 && *v < 1e12),
            updated: table
                .get(r, "Rate time")
                .parse::<f64>()
                .ok()
                .filter(|t| *t > 0.0 && *t < 1e11)
                .map(|t| t as i64),
            fetched: !table.get(r, "CoinGecko").is_empty(),
        }))
    })
    .whole()
}
/// Whether the Tokens tab lists no token yet.
pub fn tokens_empty(tab: &Tab) -> bool {
    tab.table(&TOKENS).is_ok_and(|table| {
        table
            .filled()
            .all(|r| table.get(r, "Token").is_empty() && table.get(r, "Asset").is_empty())
    })
}

/// A checkbox: ticked, or not (which is also what an empty cell is).
fn check(cell: &str, name: &str) -> anyhow::Result<bool> {
    match cell.to_ascii_lowercase().as_str() {
        "" | "false" => Ok(false),
        "true" => Ok(true),
        _ => anyhow::bail!("{name} must be ticked or not"),
    }
}
/// A count of units, or None when the cell is empty: no limit.
fn count(cell: &str, name: &str) -> anyhow::Result<Option<i64>> {
    if cell.is_empty() {
        return Ok(None);
    }
    cell.parse::<f64>()
        .ok()
        .filter(|q| q.fract() == 0.0 && (0.0..=catalog::QUANTITY_MAX as f64).contains(q))
        .map(|q| Some(q as i64))
        .ok_or_else(|| {
            anyhow::anyhow!("{name} must be a whole number, or empty when there is no limit")
        })
}
fn day(cell: &str, name: &str) -> anyhow::Result<Option<i64>> {
    date(cell).map_err(|_| anyhow::anyhow!("{name} must be a date, like 2026-12-31"))
}
fn short(cell: &str, name: &str, most: usize) -> anyhow::Result<String> {
    anyhow::ensure!(
        cell.chars().count() <= most,
        "{name} is longer than {most} characters"
    );
    Ok(cell.into())
}
fn sku(cell: &str) -> anyhow::Result<String> {
    anyhow::ensure!(
        catalog::valid_sku(cell),
        "SKU must be 1 to 64 letters, digits, - . _ or ~"
    );
    Ok(cell.into())
}

/// A product as written in the Products tab, before its prices are resolved.
pub struct Row {
    /// Its index in the tab.
    pub at: usize,
    pub sku: String,
    /// Show is ticked. A hidden product is not checked: only its SKU and kind are read.
    pub shown: bool,
    pub kind: Kind,
    pub title: String,
    pub description: String,
    pub prices: Vec<Price>,
    /// Stock, or Seats with a period. None: no limit.
    pub quantity: Option<i64>,
    pub access: Option<Access>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub questions: Vec<Question>,
    pub images: Vec<String>,
    pub delivery: Zeroizing<String>,
}
/// The Products tab's rows, the hidden ones too.
pub fn products(tab: &Tab) -> Result<Reading<Row>, Problem> {
    let table = tab.table(&PRODUCTS)?;
    let mut seen = std::collections::HashMap::new();
    Ok(each(&table, |r| {
        let cell = |name: &str| table.get(r, name);
        let shown = check(cell("Show"), "Show")?;
        if !shown && !catalog::valid_sku(cell("SKU")) {
            return Ok(None);
        }
        let sku = sku(cell("SKU"))?;
        anyhow::ensure!(
            !catalog::reserved_sku(&sku),
            "{sku} can't be a SKU: it means something else in a post's Access"
        );
        if let Some(first) = seen.insert(sku.clone(), r + 1) {
            anyhow::bail!("SKU {sku} is already in row {first}");
        }
        if !shown {
            let access = Access::parse(cell("Duration")).unwrap_or_default();
            return Ok(Some(Row {
                at: r,
                sku,
                shown,
                kind: Kind::parse(cell("Type"), access).unwrap_or(Kind::Goods),
                title: cell("Title").into(),
                description: String::new(),
                prices: Vec::new(),
                quantity: None,
                access,
                from: None,
                until: None,
                questions: Vec::new(),
                images: Vec::new(),
                delivery: Zeroizing::default(),
            }));
        }
        anyhow::ensure!(!cell("Title").is_empty(), "add a Title");
        let access = Access::parse(cell("Duration"))?;
        let (stock, seats) = (
            count(cell("Stock"), "Stock")?,
            count(cell("Seats"), "Seats")?,
        );
        let ends = access.is_some_and(|a| a.is_period());
        anyhow::ensure!(
            !(ends && stock.is_some()),
            "with a Duration that ends, write how many may hold it at once in Seats and leave Stock empty"
        );
        anyhow::ensure!(
            ends || seats.is_none(),
            "Seats is only for a Duration that ends, like 1 month. Write how many you sell in Stock"
        );
        let (from, until) = (day(cell("From"), "From")?, day(cell("Until"), "Until")?);
        anyhow::ensure!(
            from.zip(until).is_none_or(|(from, until)| until > from),
            "Until must be after From"
        );
        let delivery = cell("Delivery");
        anyhow::ensure!(
            delivery.len() <= catalog::DELIVERY_MAX,
            "Delivery is too long"
        );
        Ok(Some(Row {
            at: r,
            shown,
            kind: Kind::parse(cell("Type"), access)?,
            title: short(cell("Title"), "Title", catalog::TITLE_MAX)?,
            description: short(cell("Description"), "Description", catalog::DESCRIPTION_MAX)?,
            prices: catalog::prices(cell("Price"))?,
            quantity: if ends { seats } else { stock },
            access,
            from,
            until,
            questions: ask::parse(cell("Ask"))?,
            images: catalog::images(cell("Images")).map_err(|e| anyhow::anyhow!("Images: {e}"))?,
            delivery: Zeroizing::new(delivery.into()),
            sku,
        }))
    }))
}

/// A Posts row that has a Publish date.
pub struct PostRow {
    /// Its index in the tab.
    pub at: usize,
    /// Empty: Stor makes one.
    pub id: String,
    /// Unix seconds, when it appears.
    pub publish: i64,
    pub title: String,
    pub teaser: String,
    pub body: String,
    /// What opens it besides its own price: SKUs, orders and `members`. With none and no
    /// price, it is for everyone.
    pub requires: Vec<String>,
    /// Empty: it isn't sold by itself.
    pub prices: Vec<Price>,
    pub media: Vec<String>,
    pub layout: Display,
}
/// The Posts tab's rows. Those without a Publish date are drafts: they are not checked and
/// not returned. What Access names is checked against the Products by the caller.
pub fn posts(tab: &Tab) -> Result<Reading<PostRow>, Problem> {
    let table = tab.table(&POSTS)?;
    let mut seen = std::collections::HashMap::new();
    Ok(each(&table, |r| {
        let cell = |name: &str| table.get(r, name);
        let Some(publish) = day(cell("Publish"), "Publish")? else {
            return Ok(None);
        };
        let id = cell("ID");
        if !id.is_empty() {
            anyhow::ensure!(
                catalog::valid_sku(id) && !catalog::reserved_sku(id),
                "ID must be 1 to 64 letters, digits, - . _ or ~, and not a word Access uses. Empty, Stor fills it in"
            );
            if let Some(first) = seen.insert(id.to_string(), r + 1) {
                anyhow::bail!("ID {id} is already in row {first}");
            }
        }
        let entries: Vec<&str> = cell("Access")
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        let free = entries.iter().any(|e| e.eq_ignore_ascii_case("free"));
        anyhow::ensure!(
            !free || entries.len() == 1,
            "Access is either free or a list of what opens the post"
        );
        let mut requires: Vec<String> = Vec::new();
        for entry in entries.into_iter().filter(|_| !free) {
            anyhow::ensure!(
                catalog::valid_sku(entry),
                "Access takes free, members, or SKUs like pro-plan"
            );
            let entry = if entry.eq_ignore_ascii_case(MEMBERS) {
                MEMBERS
            } else {
                entry
            };
            if !requires.iter().any(|known| known == entry) {
                requires.push(entry.into());
            }
        }
        anyhow::ensure!(
            requires.len() <= REQUIRES_MAX,
            "Access lists more than {REQUIRES_MAX} SKUs and orders"
        );
        let prices = match cell("Price") {
            "" => Vec::new(),
            price => catalog::prices(price)?,
        };
        anyhow::ensure!(
            !free || prices.is_empty(),
            "a post with a Price is not free. Empty one of the two"
        );
        let media = crate::media::parse(cell("Media"), crate::media::POST_MAX)
            .map_err(|e| anyhow::anyhow!("Media: {e}"))?;
        let (title, body) = (cell("Title"), cell("Body"));
        anyhow::ensure!(
            !(title.is_empty() && body.is_empty() && media.is_empty()),
            "add a Title, Body or Media"
        );
        anyhow::ensure!(
            prices.is_empty() || !title.is_empty(),
            "a post with a Price needs a Title"
        );
        Ok(Some(PostRow {
            at: r,
            id: id.into(),
            publish,
            title: short(title, "Title", TITLE_MAX)?,
            teaser: short(cell("Teaser"), "Teaser", TEASER_MAX)?,
            body: short(body, "Body", BODY_MAX)?,
            requires,
            prices,
            media: media.iter().map(ToString::to_string).collect(),
            layout: Display::parse(cell("Layout"))?,
        }))
    }))
}

/// The settings of a `Setting | Value` tab: each one's lowercase name, value and row.
fn settings<'a>(
    tab: &'a Tab,
    role: &'static Role,
) -> Result<Vec<(String, &'a str, usize)>, Problem> {
    let table = tab.table(role)?;
    let (name, value) = (
        table.column("Setting").unwrap_or_default(),
        table.column("Value").unwrap_or_default(),
    );
    Ok((1..tab.rows.len())
        .map(|r| {
            (
                tab.cell(r, name).to_ascii_lowercase(),
                tab.cell(r, value),
                r,
            )
        })
        .filter(|(name, _, _)| !name.is_empty())
        .collect())
}
/// Where a cell is in a tab: its row and column.
pub type Place = (usize, usize);
/// The Store tab's STATUS cell, when it has one.
pub fn status_place(tab: &Tab) -> Option<Place> {
    let (name, value) = (find(&tab.rows, "Setting")?, find(&tab.rows, "Value")?);
    (1..tab.rows.len())
        .find(|r| tab.cell(*r, name).eq_ignore_ascii_case("status"))
        .map(|row| (row, value))
}
/// The Store tab over the current presentation: settings it leaves out keep their value.
pub fn store(tab: &Tab, mut metadata: Metadata) -> Result<Metadata, Problem> {
    for (name, value, row) in settings(tab, &STORE)? {
        match name.as_str() {
            "status" => {}
            "title" => metadata.title = value.into(),
            "description" => metadata.description = value.into(),
            "website" => metadata.website = Some(value.to_string()).filter(|w| !w.is_empty()),
            "layout" => metadata
                .lay_out(value)
                .map_err(|e| STORE.wrong_at(row, e))?,
            "style" => {
                let (theme, css) = catalog::split_style(value);
                metadata.theme = theme.into();
                metadata.style = css;
            }
            other => return Err(STORE.wrong_at(row, format!("unknown setting {other}"))),
        }
    }
    catalog::validate_metadata(&metadata)
        .map_err(|_| STORE.wrong("Title is required, and Website must be an https:// link"))?;
    Ok(metadata)
}
/// The Payments tab: its URL and KEY when both are filled in, and where events go.
pub struct Payments {
    pub server: Option<(String, Zeroizing<String>)>,
    pub events: Events,
}
/// The Payments tab's EVENTS and EVENTS SECRET: each one's cell (when the tab has it) and
/// value (empty when not filled in).
#[derive(Default)]
pub struct Events {
    pub url: String,
    pub url_at: Option<Place>,
    pub secret: Zeroizing<String>,
    pub secret_at: Option<Place>,
}
pub fn payments(tab: &Tab) -> Result<Payments, Problem> {
    let mut url = String::new();
    let mut key = Zeroizing::new(String::new());
    let mut events = Events::default();
    let column = find(&tab.rows, "Value").unwrap_or_default();
    for (name, value, row) in settings(tab, &PAYMENTS)? {
        match name.as_str() {
            "url" => url = value.into(),
            "key" => key = Zeroizing::new(value.into()),
            "events" => (events.url, events.url_at) = (value.into(), Some((row, column))),
            "events secret" => {
                (events.secret, events.secret_at) =
                    (Zeroizing::new(value.into()), Some((row, column)))
            }
            other => return Err(PAYMENTS.wrong_at(row, format!("unknown setting {other}"))),
        }
    }
    Ok(Payments {
        server: (!url.is_empty() && !key.is_empty()).then_some((url, key)),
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
pub fn access(tab: &Tab) -> Result<Vec<Grant>, Problem> {
    if tab.rows.len() > ACCESS_ROWS {
        return Err(ACCESS.wrong(format!(
            "more than {} rows. Delete rows whose access has ended",
            ACCESS_ROWS - 1
        )));
    }
    let table = tab.table(&ACCESS)?;
    each(&table, |r| {
        let cell = |name: &str| table.get(r, name);
        let key = cell("Key");
        anyhow::ensure!(
            access::valid_key(key),
            "Key must be 16 to 128 letters, digits, - . _ or ~"
        );
        let sku = sku(cell("SKU"))?;
        let starts_at = day(cell("From"), "From")?.unwrap_or(0);
        let ends_at = day(cell("Until"), "Until")?;
        anyhow::ensure!(
            ends_at.is_none_or(|end| end > starts_at),
            "Until must be after From"
        );
        let revoked = check(cell("Revoked"), "Revoked")?;
        Ok((!revoked).then(|| Grant {
            key: Zeroizing::new(key.into()),
            sku,
            starts_at,
            ends_at,
            order: cell("Order").into(),
        }))
    })
    .whole()
}
/// A Codes row: one code of a product's pool.
pub struct CodeRow {
    pub code: String,
    pub sku: String,
    /// The tab's Order cell: empty for a free code.
    pub order: String,
    /// Its index in the tab, for errors and for the order codes go out in.
    pub at: usize,
}
/// The Codes tab's rows. A code is unique in the tab. An error names the row to fix. SKUs
/// are checked against the Products by the caller.
pub fn codes(tab: &Tab) -> Result<Vec<CodeRow>, Problem> {
    if tab.rows.len() > CODES_ROWS {
        return Err(CODES.wrong(format!(
            "more than {} rows. Delete the rows of codes already delivered",
            CODES_ROWS - 1
        )));
    }
    let table = tab.table(&CODES)?;
    let mut seen = std::collections::HashMap::new();
    each(&table, |r| {
        let cell = |name: &str| table.get(r, name);
        let code = cell("Code");
        anyhow::ensure!(!code.is_empty(), "add the Code");
        let row = CodeRow {
            code: short(code, "Code", crate::commerce::codes::MAX_LEN)?,
            sku: sku(cell("SKU"))?,
            order: short(cell("Order"), "Order", ORDER_MAX)?,
            at: r,
        };
        if let Some(first) = seen.insert(code.to_string(), r + 1) {
            anyhow::bail!("this code is already in row {first}");
        }
        Ok(Some(row))
    })
    .whole()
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
