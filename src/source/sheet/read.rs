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
    /// Its index in the tab.
    pub at: usize,
    pub symbol: String,
    pub asset: String,
    /// The rate the tab shows.
    pub rate: Option<f64>,
    /// When CoinGecko priced that rate (Unix seconds), when Stor wrote it.
    pub updated: Option<i64>,
    /// The CoinGecko ID its rate follows. Empty: the rate is the merchant's.
    pub coin: String,
}
/// The Tokens tab's rows. A rate that isn't a positive number leaves the token out of
/// dollar prices only.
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
        let coin = table.get(r, "CoinGecko");
        anyhow::ensure!(
            coin.is_empty() || crate::rates::valid_coin(coin),
            "CoinGecko must be the token's ID there, like ethereum"
        );
        Ok(Some(TokenRow {
            at: r,
            symbol: symbol.into(),
            asset: asset.into(),
            rate: table
                .get(r, "USD rate")
                .parse::<f64>()
                .ok()
                .filter(|v| crate::rates::valid_rate(*v)),
            updated: date(table.get(r, "Rate time")).ok().flatten(),
            coin: coin.into(),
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

/// A cell that says one thing, or a thing for each of several names: `50 USD`, or `VIP: 50
/// USD` and `Standard: 20 USD` on lines of their own. Lines of one name are one entry.
fn named(cell: &str, column: &str) -> anyhow::Result<Vec<(String, String)>> {
    let lines: Vec<&str> = cell
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !lines.iter().any(|l| l.contains(':')) {
        return Ok(vec![(String::new(), lines.join("\n"))]);
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in lines {
        // A name may hold a colon (`10:00: 25 USD`), what follows it never does.
        let (name, value) = line
            .rsplit_once(':')
            .map(|(name, value)| (name.trim(), value.trim()))
            .filter(|(name, value)| !name.is_empty() && !value.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("{column}: write every line as a name and its value, like VIP: 20")
            })?;
        match entries.iter_mut().find(|(n, _)| same(n, name)) {
            Some((_, value_so_far)) => {
                value_so_far.push('\n');
                value_so_far.push_str(value);
            }
            None => entries.push((short(name, "a name", catalog::NAME_MAX)?, value.into())),
        }
    }
    Ok(entries)
}
/// Whether two names are one, whatever their case.
pub(super) fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
/// What each of `offers` has in a cell written like [`named`]: its own line's, or what the
/// cell says for all of them.
fn each_of<T: Copy>(
    cell: &str,
    column: &str,
    offers: &[(String, Vec<Price>)],
    read: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<Vec<T>> {
    let entries = named(cell, column)?;
    if let Some((_, value)) = entries.iter().find(|(name, _)| name.is_empty()) {
        let value = read(value)?;
        return Ok(vec![value; offers.len().max(1)]);
    }
    if let Some((unknown, _)) = entries
        .iter()
        .find(|(name, _)| !offers.iter().any(|(offer, _)| same(offer, name)))
    {
        anyhow::bail!("{column}: {unknown} is not a name in Price");
    }
    offers
        .iter()
        .map(|(offer, _)| {
            read(
                entries
                    .iter()
                    .find(|(name, _)| same(name, offer))
                    .map_or("", |(_, value)| value),
            )
        })
        .collect()
}
/// `Name: value` lines, the facts of a product.
fn details(cell: &str) -> anyhow::Result<Vec<Detail>> {
    const MOST: usize = 20;
    let details = cell
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let (name, value) = line
                .split_once(':')
                .map(|(name, value)| (name.trim(), value.trim()))
                .filter(|(name, value)| !name.is_empty() && !value.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Details: write every line as a name and its value, like Where: Main hall"
                    )
                })?;
            Ok(Detail {
                name: short(name, "a name in Details", catalog::NAME_MAX)?,
                value: short(value, "a line of Details", 300)?,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    anyhow::ensure!(details.len() <= MOST, "Details has more than {MOST} lines");
    Ok(details)
}
/// Several words or phrases in a cell, with commas or on lines of their own, each once.
fn tags(cell: &str) -> anyhow::Result<Vec<String>> {
    let mut tags: Vec<String> = Vec::new();
    for tag in cell
        .split([',', '\n'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if !tags.iter().any(|known| same(known, tag)) {
            tags.push(short(tag, "a tag", catalog::TAG_MAX)?);
        }
    }
    anyhow::ensure!(
        tags.len() <= catalog::TAGS_MAX,
        "Tags has more than {} words",
        catalog::TAGS_MAX
    );
    Ok(tags)
}
/// A Slug cell, or what stands for it when it is empty.
fn slug(cell: &str, otherwise: &str) -> anyhow::Result<String> {
    let slug = if cell.is_empty() { otherwise } else { cell };
    // A post without an ID gets one, and its slug with it.
    anyhow::ensure!(
        slug.is_empty() || pages::valid_end(slug),
        "Slug must be 1 to 64 letters, digits, - . _ or ~"
    );
    Ok(slug.into())
}
/// The sections a cell names, at most `most`.
fn in_sections(cell: &str, most: usize) -> anyhow::Result<Vec<String>> {
    let mut named: Vec<String> = Vec::new();
    for slug in cell
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
    {
        if !named.contains(&slug) {
            named.push(slug);
        }
    }
    anyhow::ensure!(
        named.len() <= most,
        "Section names more than {most}. Write names from the Sections tab, with commas between them"
    );
    Ok(named)
}
/// A cell that picks between one address for a product and one for each order: whether it
/// is one for each order. None when empty.
fn own_addresses(cell: &str) -> anyhow::Result<Option<bool>> {
    match cell.to_ascii_lowercase().as_str() {
        "" => Ok(None),
        "product" => Ok(Some(false)),
        "order" => Ok(Some(true)),
        _ => anyhow::bail!("Address must be product or order"),
    }
}

/// One way a product is sold, as written: a line of its Price.
#[derive(Clone, Debug)]
pub struct Offer {
    /// Empty for a product sold one way.
    pub name: String,
    pub prices: Vec<Price>,
    /// Stock, or Seats with a period. None: no limit.
    pub quantity: Option<i64>,
    pub access: Option<Access>,
}
/// A product as written in the Products tab, before its prices are resolved.
pub struct Row {
    /// Its index in the tab.
    pub at: usize,
    pub sku: String,
    /// Show is ticked. A hidden product is not checked: only its SKU and kind are read.
    pub shown: bool,
    pub kind: Kind,
    /// The sections it names, then (see [`sections::place`]) the ones it is in.
    pub sections: Vec<String>,
    /// What its address ends with.
    pub slug: String,
    pub tags: Vec<String>,
    pub title: String,
    pub description: String,
    /// None only when the prices are all in the map's cells.
    pub offers: Vec<Offer>,
    /// What a place priced in its own cell grants.
    pub access: Option<Access>,
    /// The title of the tab that draws its places.
    pub map: Option<String>,
    /// When it can be booked, when it is sold by time.
    pub hours: Option<Hours>,
    /// What a campaign is to raise.
    pub goal: Option<Price>,
    pub held_at: Option<i64>,
    pub details: Vec<Detail>,
    /// Paid to an address for each order, or the product's. None: as the store says.
    pub own_addresses: Option<bool>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub questions: Vec<Question>,
    pub images: Vec<String>,
    pub delivery: Zeroizing<String>,
    pub files: Vec<String>,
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
            let access = named(cell("Duration"), "Duration")
                .ok()
                .and_then(|entries| Access::parse(&entries[0].1).ok())
                .flatten();
            return Ok(Some(Row {
                at: r,
                sku,
                shown,
                kind: Kind::parse(cell("Type"), access).unwrap_or(Kind::Goods),
                sections: Vec::new(),
                slug: String::new(),
                tags: Vec::new(),
                title: cell("Title").into(),
                description: String::new(),
                offers: Vec::new(),
                access,
                map: None,
                hours: None,
                goal: None,
                held_at: None,
                details: Vec::new(),
                own_addresses: None,
                from: None,
                until: None,
                questions: Vec::new(),
                images: Vec::new(),
                delivery: Zeroizing::default(),
                files: Vec::new(),
            }));
        }
        anyhow::ensure!(!cell("Title").is_empty(), "add a Title");
        let map = Some(cell("Map")).filter(|m| !m.is_empty());
        let prices: Vec<(String, Vec<Price>)> = if map.is_some() && cell("Price").is_empty() {
            Vec::new()
        } else {
            named(cell("Price"), "Price")?
                .into_iter()
                .map(|(name, prices)| Ok((name, catalog::prices(&prices)?)))
                .collect::<anyhow::Result<_>>()?
        };
        anyhow::ensure!(
            prices.len() <= catalog::OPTIONS_MAX,
            "Price has more than {} names",
            catalog::OPTIONS_MAX
        );
        let hours = Some(cell("Hours"))
            .filter(|h| !h.is_empty())
            .map(Hours::parse)
            .transpose()?;
        anyhow::ensure!(
            hours.is_none()
                || (map.is_none()
                    && cell("Duration").is_empty()
                    && prices.len() == 1
                    && prices[0].0.is_empty()),
            "with Hours, write one Price, for each time, and leave Map and Duration empty"
        );
        let several =
            map.is_some() || hours.is_some() || prices.iter().any(|(name, _)| !name.is_empty());
        anyhow::ensure!(
            !several || sku.len() <= catalog::PARENT_SKU_MAX,
            "the SKU of a product with several prices, a Map or Hours has at most {} characters",
            catalog::PARENT_SKU_MAX
        );
        let access = each_of(cell("Duration"), "Duration", &prices, Access::parse)?;
        let stock = each_of(cell("Stock"), "Stock", &prices, |n| count(n, "Stock"))?;
        let seats = each_of(cell("Seats"), "Seats", &prices, |n| count(n, "Seats"))?;
        anyhow::ensure!(
            map.is_none() || (cell("Stock").is_empty() && cell("Seats").is_empty()),
            "each place of a Map is sold to one buyer. Leave Stock and Seats empty"
        );
        let mut quantities = Vec::with_capacity(access.len());
        for ((access, stock), seats) in access.iter().zip(&stock).zip(&seats) {
            let ends = access.is_some_and(|a| a.is_period());
            anyhow::ensure!(
                !(ends && stock.is_some()),
                "with a Duration that ends, write how many may hold it at once in Seats and leave Stock empty"
            );
            anyhow::ensure!(
                ends || seats.is_none(),
                "Seats is only for a Duration that ends, like 1 month. Write how many you sell in Stock"
            );
            quantities.push(if ends { *seats } else { *stock });
        }
        let kinds = access
            .iter()
            .map(|access| Kind::parse(cell("Type"), *access))
            .collect::<anyhow::Result<Vec<_>>>()?;
        anyhow::ensure!(
            kinds[0] != Kind::Booking || hours.is_some() || map.is_some(),
            "a booking needs Hours, like Mon-Fri: 10:00-18:00, or a Map"
        );
        let goal = goal(cell("Goal"), kinds[0], &prices)?;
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
            kind: kinds[0],
            sections: in_sections(cell("Section"), sections::PER_PRODUCT_MAX)?,
            slug: slug(cell("Slug"), &sku)?,
            tags: tags(cell("Tags"))?,
            title: short(cell("Title"), "Title", catalog::TITLE_MAX)?,
            description: short(cell("Description"), "Description", catalog::DESCRIPTION_MAX)?,
            access: access[0],
            offers: prices
                .into_iter()
                .zip(access.iter().zip(quantities))
                .map(|((name, prices), (access, quantity))| Offer {
                    name,
                    prices,
                    quantity,
                    access: *access,
                })
                .collect(),
            map: map.map(str::to_string),
            hours,
            goal,
            held_at: day(cell("Date"), "Date")?,
            details: details(cell("Details"))?,
            own_addresses: own_addresses(cell("Address"))?,
            from,
            until,
            questions: ask::parse(cell("Ask"))?,
            images: catalog::images(cell("Images")).map_err(|e| anyhow::anyhow!("Images: {e}"))?,
            delivery: Zeroizing::new(delivery.into()),
            files: references(cell("Files"), "Files", catalog::FILES_MAX)?,
            sku,
        }))
    }))
}

/// A Goal cell. A campaign has one, in the unit that all of its prices begin with: that is
/// what lets Stor add them up. Nothing else does.
fn goal(cell: &str, kind: Kind, prices: &[(String, Vec<Price>)]) -> anyhow::Result<Option<Price>> {
    if kind != Kind::Campaign {
        anyhow::ensure!(cell.is_empty(), "Goal is only for a campaign");
        return Ok(None);
    }
    anyhow::ensure!(!cell.is_empty(), "a campaign needs a Goal, like 5000 USD");
    let goal = catalog::prices(cell)
        .map_err(|e| anyhow::anyhow!("Goal: {e}"))?
        .remove(0);
    anyhow::ensure!(
        !prices.is_empty()
            && prices
                .iter()
                .all(|(_, prices)| prices[0].unit.eq_ignore_ascii_case(&goal.unit)),
        "Goal is in {}, so every price of the campaign must begin with one in {} too",
        goal.unit,
        goal.unit
    );
    Ok(Some(goal))
}
/// The media a cell names, as stored.
fn references(cell: &str, name: &str, most: usize) -> anyhow::Result<Vec<String>> {
    Ok(crate::media::parse(cell, most)
        .map_err(|e| anyhow::anyhow!("{name}: {e}"))?
        .iter()
        .map(ToString::to_string)
        .collect())
}

/// A row of the Sections tab, by its index there.
pub struct SectionRow {
    pub at: usize,
    pub section: Section,
}
/// The Sections tab's rows, the hidden ones too.
pub fn sections(tab: &Tab) -> Result<Reading<SectionRow>, Problem> {
    let table = tab.table(&SECTIONS)?;
    let mut seen = std::collections::HashMap::new();
    let mut read = each(&table, |r| {
        let cell = |name: &str| table.get(r, name);
        let slug = cell("Section").to_ascii_lowercase();
        anyhow::ensure!(
            sections::valid_slug(&slug),
            "Section must be a short name for its address, like photos or e-books: lowercase letters, digits and hyphens"
        );
        if let Some(first) = seen.insert(slug.clone(), r + 1) {
            anyhow::bail!("Section {slug} is already in row {first}");
        }
        let view = View::parse(cell("View"))?;
        let icon = match cell("Icon") {
            "" => view.icon(),
            name => ICONS
                .iter()
                .find(|icon| icon.eq_ignore_ascii_case(name))
                .ok_or_else(|| anyhow::anyhow!("Icon must be one of {}", ICONS.join(", ")))?,
        };
        anyhow::ensure!(!cell("Title").is_empty(), "add a Title");
        Ok(Some(SectionRow {
            at: r,
            section: Section {
                title: short(cell("Title"), "Title", sections::TITLE_MAX)?,
                description: short(
                    cell("Description"),
                    "Description",
                    sections::DESCRIPTION_MAX,
                )?,
                view,
                icon: icon.into(),
                shown: check(cell("Show"), "Show")?,
                slug,
            },
        }))
    });
    if let Some(row) = read.rows.get(sections::SECTIONS_MAX) {
        read.wrong.push(SECTIONS.wrong_at(
            row.at,
            format!("a store has at most {} sections", sections::SECTIONS_MAX),
        ));
    }
    Ok(read)
}

/// A Posts row that has a Publish date.
pub struct PostRow {
    /// Its index in the tab.
    pub at: usize,
    /// Empty: Stor makes one.
    pub id: String,
    /// Unix seconds, when it appears.
    pub publish: i64,
    /// The section it names, then (see [`sections::place`]) the one it is in.
    pub sections: Vec<String>,
    /// What its address ends with. Empty: the ID Stor makes.
    pub slug: String,
    pub chapter: String,
    pub title: String,
    pub teaser: String,
    /// Media everyone sees.
    pub preview: Vec<String>,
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
        let media = references(cell("Media"), "Media", crate::media::POST_MAX)?;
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
            sections: in_sections(cell("Section"), 1)?,
            slug: slug(cell("Slug"), id)?,
            chapter: short(cell("Chapter"), "Chapter", TITLE_MAX)?,
            title: short(title, "Title", TITLE_MAX)?,
            teaser: short(cell("Teaser"), "Teaser", TEASER_MAX)?,
            preview: references(cell("Preview"), "Preview", crate::media::PREVIEW_MAX)?,
            body: short(body, "Body", BODY_MAX)?,
            requires,
            prices,
            media,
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
            "home" => metadata.home = value.trim_start_matches('/').to_ascii_lowercase(),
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
    /// Products are paid to an address for each order, unless they say otherwise.
    pub own_addresses: bool,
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
    let mut own = None;
    let column = find(&tab.rows, "Value").unwrap_or_default();
    for (name, value, row) in settings(tab, &PAYMENTS)? {
        match name.as_str() {
            "url" => url = value.into(),
            "key" => key = Zeroizing::new(value.into()),
            "address" => {
                own = own_addresses(value).map_err(|e| PAYMENTS.wrong_at(row, e))?;
            }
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
        own_addresses: own.unwrap_or(false),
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
