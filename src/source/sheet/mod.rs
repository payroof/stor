//! What Stor expects in a source's tabs. A tab's role is told by the column names in its
//! first row, never by its title, and a column by its name, never by its place: a merchant
//! may move columns and add their own. The roles below are the one description of the
//! tabs: what Stor reads, writes, formats and explains (each name's note) comes from them.
use crate::commerce::{
    access::{self, Access},
    ask::{self, Question},
    catalog::{self, Detail, Kind, Metadata, Price},
    hours::Hours,
    pages,
    posts::{Display, MEMBERS},
    sections::{self, ICONS, Section, View},
};
use zeroize::Zeroizing;

/// Who fills a column in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The merchant. The column must be there.
    You,
    /// Stor writes it and the merchant may change it. The column must be there.
    Both,
    /// Only Stor. Without the column, Stor leaves it out.
    Stor,
}
/// What a column's cells take, which is how the sheet helps to fill them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Text,
    /// Text of any length, shown on one line.
    Long,
    Number,
    Date,
    Check,
    /// One of these words, picked from a list.
    List(&'static [&'static str]),
    /// These are offered, anything else may be typed.
    Suggest(&'static [&'static str]),
}
#[derive(Debug)]
pub struct Column {
    pub name: &'static str,
    pub by: By,
    pub input: Input,
    /// Pixels.
    pub width: u32,
    /// What the merchant reads when pointing at the name.
    pub note: &'static str,
}
#[derive(Debug)]
pub struct Role {
    /// The tab's title when Stor makes it, and its name in messages.
    pub title: &'static str,
    /// The column names that tell this tab from the others.
    signature: &'static [&'static str],
    pub columns: &'static [Column],
}
const fn column(
    name: &'static str,
    by: By,
    input: Input,
    width: u32,
    note: &'static str,
) -> Column {
    Column {
        name,
        by,
        input,
        width,
        note,
    }
}
impl Role {
    pub fn names(&self) -> Vec<&'static str> {
        self.columns.iter().map(|c| c.name).collect()
    }
    /// The place of a column in the tab as Stor makes it.
    pub fn place(&self, name: &str) -> usize {
        self.columns
            .iter()
            .position(|c| c.name == name)
            .expect("a column of the role")
    }
}

/// One product per row.
pub static PRODUCTS: Role = Role {
    title: "Products",
    signature: &["SKU", "Price", "Delivery"],
    columns: &[
        column(
            "SKU",
            By::You,
            Input::Text,
            130,
            "The product's own short name: letters, digits, - . _ ~. Orders, access and codes know it by this. Don't change it once sold.",
        ),
        column(
            "Show",
            By::You,
            Input::Check,
            55,
            "Ticked: in the store. Unticked: hidden, and not checked for mistakes.",
        ),
        column("Title", By::You, Input::Text, 220, "What buyers read."),
        column(
            "Type",
            By::You,
            Input::List(&Kind::NAMES),
            110,
            "What you sell. It decides how its page looks and what its button says. Empty: subscription when Duration is a period, software when it is lifetime, else goods.",
        ),
        column(
            "Section",
            By::You,
            Input::Text,
            110,
            "Which page of the store it is on: a name from the Sections tab, or several with commas. The first is part of its address. Empty: the first section that shows its Type.",
        ),
        column(
            "Slug",
            By::You,
            Input::Text,
            120,
            "What its address ends with: /section/slug. Letters, digits, - . _ ~. Empty: its SKU. Change it when you like, old links go on working.",
        ),
        column(
            "Price",
            By::You,
            Input::Long,
            150,
            "An amount and a unit: 25 USD, 25 USDC or 0.01 ETH. To sell it in several ways, a line for each: VIP: 50 USD. With a Map, these are the names its cells use.",
        ),
        column(
            "Duration",
            By::You,
            Input::Suggest(&["1 day", "1 week", "1 month", "1 year", "lifetime"]),
            110,
            "How long the buyer's access lasts: 1 month, 30 days, 1 year or lifetime. It may differ by price: a line for each, Yearly: 1 year. Empty: it gives no access, only the Delivery.",
        ),
        column(
            "Stock",
            By::You,
            Input::Long,
            80,
            "How many you sell in all. Add to it to restock. Empty: no limit. With several prices, how many of each, or a line for each: VIP: 20. For a Duration that ends, use Seats.",
        ),
        column(
            "Seats",
            By::You,
            Input::Long,
            80,
            "Only for a Duration that ends: how many buyers may hold it at the same time (1 for an ad slot). Empty: no limit. With several prices, like Stock.",
        ),
        column(
            "Map",
            By::You,
            Input::Text,
            110,
            "The name of a tab that draws the places to choose from: seats in a hall, ads on a page, desks in a room. Each cell there that says a price, or a name from Price, is one place, and one like Lower | 101 | 14 rows of 20 is a block of seats: that is how a stadium fits in a small table. Several products may use one map.",
        ),
        column(
            "Hours",
            By::You,
            Input::Long,
            170,
            "When it can be booked, for buyers to pick a time in a calendar. A line for each: Mon-Fri: 10:00-18:00. For stays, the hours of arrival and of leaving, and the night as the length: Daily: 15:00-11:00, Length: 1 night. Then, if you like: Length: 1 hour, Zone: Europe/Berlin, Ahead: 30 days, Notice: 2 hours, Closed: 2026-12-31. One buyer has each time, or as many as Stock says.",
        ),
        column(
            "Date",
            By::You,
            Input::Date,
            130,
            "When it takes place, by the clock there. Tickets are listed by it. It doesn't end the sale: Until does.",
        ),
        column(
            "Goal",
            By::You,
            Input::Text,
            90,
            "Only for a campaign: what it is to raise, in the unit of its prices, like 5000 USD. Stor counts what is paid. Until ends it.",
        ),
        column(
            "Sold",
            By::Stor,
            Input::Number,
            70,
            "Written by Stor: units sold, or for a Duration that ends, the buyers who hold it now.",
        ),
        column(
            "Left",
            By::Stor,
            Input::Number,
            70,
            "Written by Stor: how many can be bought now, less what is in checkout and limited by free Codes. Empty: no limit.",
        ),
        column(
            "Status",
            By::Stor,
            Input::Text,
            200,
            "Written by Stor: whether the product is on sale, or what to fix in this row.",
        ),
        column(
            "Details",
            By::You,
            Input::Long,
            220,
            "Facts in short, one per line: Where: Main hall, or Platforms: macOS, Windows. The first ones show in the list too.",
        ),
        column(
            "Tags",
            By::You,
            Input::Text,
            140,
            "Words buyers narrow a section down by, with commas: Nature, Wide. At most 10.",
        ),
        column(
            "Description",
            By::You,
            Input::Long,
            280,
            "Text for the product's page, its first lines in the list too. Markdown works: **bold**, lists, headings, links, images.",
        ),
        column(
            "Images",
            By::You,
            Input::Long,
            180,
            "What everyone sees: up to 5 links or Google Drive files, each on its own line. The first image is the cover. A video or audio sample plays on the product's page.",
        ),
        column(
            "Delivery",
            By::You,
            Input::Long,
            220,
            "What the buyer gets once the payment confirms: a link, a code, instructions. Kept encrypted, never shown before.",
        ),
        column(
            "Files",
            By::You,
            Input::Long,
            200,
            "Files the buyer downloads once the payment confirms: up to 30 Google Drive files of any kind (shared with Stor's account), or links, each on its own line. Replace one with a new version, and those who bought it get that.",
        ),
        column(
            "Ask",
            By::You,
            Input::Long,
            160,
            "Questions for the buyer, one per line, at most 5. End a line in (optional) to let it be skipped.",
        ),
        column(
            "From",
            By::You,
            Input::Date,
            130,
            "On sale from this date (UTC). Empty: already.",
        ),
        column(
            "Until",
            By::You,
            Input::Date,
            130,
            "On sale until this date (UTC). Empty: no end.",
        ),
        column(
            "Address",
            By::You,
            Input::List(&["product", "order"]),
            90,
            "Where it is paid to. product: one address of its own, so many small payments are collected at once. order: a new address for each order. Empty: as ADDRESS in Payments says.",
        ),
    ],
};
/// One post per row.
pub static POSTS: Role = Role {
    title: "Posts",
    signature: &["ID", "Publish", "Body"],
    columns: &[
        column(
            "ID",
            By::Both,
            Input::Text,
            140,
            "The post's own short name: letters, digits, - . _ ~. Leave it empty and Stor fills it in. Don't change it once published.",
        ),
        column(
            "Publish",
            By::You,
            Input::Date,
            130,
            "When the post appears (UTC). A later date schedules it. Empty: a draft nobody sees.",
        ),
        column(
            "Section",
            By::You,
            Input::Text,
            110,
            "Which page of the store it is on: a name from the Sections tab whose View is feed, gallery, library, media or course. Empty: the first of them.",
        ),
        column(
            "Slug",
            By::You,
            Input::Text,
            120,
            "What its address ends with: /section/slug. Letters, digits, - . _ ~. Empty: its ID. Change it when you like, old links go on working.",
        ),
        column(
            "Chapter",
            By::You,
            Input::Text,
            130,
            "Only for a course: the part this lesson belongs to. Lessons follow the order of the rows.",
        ),
        column("Title", By::You, Input::Text, 220, "Optional headline."),
        column(
            "Access",
            By::You,
            Input::Suggest(&["free", "members"]),
            110,
            "Who may read it. Empty or free: everyone. members: whoever holds any subscription. Or the SKUs whose holders may, e.g. pro, course.",
        ),
        column(
            "Price",
            By::You,
            Input::Text,
            90,
            "Optional: buys this one post for good, e.g. 3 USD. With Access as well, either one opens it.",
        ),
        column(
            "Teaser",
            By::You,
            Input::Long,
            200,
            "Shown to everyone above a locked post. Never put paid content here.",
        ),
        column(
            "Preview",
            By::You,
            Input::Long,
            180,
            "Shown to everyone, whether the post is locked or not: a cover image, and if you like an audio sample or a trailer. A locked post shows the cover blurred. Up to 3 links or Google Drive files.",
        ),
        column(
            "Body",
            By::You,
            Input::Long,
            360,
            "The post, long or short. Markdown works: headings, lists, quotes, tables, code, links, images. ![](2) places the 2nd file of Media there.",
        ),
        column(
            "Media",
            By::You,
            Input::Long,
            220,
            "Up to 30 links or Google Drive files, each on its own line: images, video and audio are shown and played, any other file is downloaded.",
        ),
        column(
            "Layout",
            By::You,
            Input::List(&Display::NAMES),
            90,
            "How several images are shown: auto, grid, slider, masonry or stack.",
        ),
        column(
            "Status",
            By::Stor,
            Input::Text,
            200,
            "Written by Stor: whether the post is live, or what to fix in this row.",
        ),
    ],
};
/// The pages of the store, one per row.
pub static SECTIONS: Role = Role {
    title: "Sections",
    signature: &["Section", "View"],
    columns: &[
        column(
            "Section",
            By::You,
            Input::Text,
            130,
            "The page's address (/photos) and the name products and posts use for it: lowercase letters, digits and hyphens.",
        ),
        column(
            "Show",
            By::You,
            Input::Check,
            55,
            "Ticked: visitors can switch to it. Unticked: it is not listed, nor is what is only in it.",
        ),
        column("Title", By::You, Input::Text, 180, "What visitors read."),
        column(
            "View",
            By::You,
            Input::List(&View::NAMES),
            110,
            "How it looks. Products: grid, list, shelf (covers), gallery (pictures), showcase (one by one), plans (compared), agenda (by date), places, support, campaigns. Posts: feed, gallery, library (files), media (audio and video), course (chapters).",
        ),
        column(
            "Icon",
            By::You,
            Input::List(&ICONS),
            90,
            "Shown beside its title. Empty: the one of its View.",
        ),
        column(
            "Description",
            By::You,
            Input::Long,
            360,
            "A line under its title.",
        ),
        column(
            "Status",
            By::Stor,
            Input::Text,
            200,
            "Written by Stor: what is in it, or what to fix in this row.",
        ),
    ],
};
/// A pool of per-unit deliveries: a row whose Order is empty is a free code of the SKU,
/// and Stor writes the order into it when the code is delivered.
pub static CODES: Role = Role {
    title: "Codes",
    signature: &["Code", "SKU", "Order"],
    columns: &[
        column(
            "Code",
            By::You,
            Input::Text,
            300,
            "What one buyer receives: a license key, a voucher, a link. Each unit sold gets its own.",
        ),
        column(
            "SKU",
            By::You,
            Input::Text,
            160,
            "The product it belongs to.",
        ),
        column(
            "Order",
            By::Both,
            Input::Text,
            260,
            "Written by Stor when the code is delivered. Empty: the code is free.",
        ),
    ],
};
/// Who holds access: one row per grant. Stor appends what paid orders grant; the
/// merchant ticks Revoked, changes dates, deletes rows or adds them by hand.
pub static ACCESS: Role = Role {
    title: "Access",
    signature: &["Key", "SKU", "Revoked"],
    columns: &[
        column(
            "Key",
            By::Both,
            Input::Text,
            290,
            "The buyer's access key. Whoever has it has the access.",
        ),
        column(
            "SKU",
            By::Both,
            Input::Text,
            140,
            "The product (or the ID of the post) it opens.",
        ),
        column(
            "Product",
            By::Stor,
            Input::Text,
            220,
            "Its title when sold.",
        ),
        column("From", By::Both, Input::Date, 130, "UTC. Empty: already."),
        column(
            "Until",
            By::Both,
            Input::Date,
            130,
            "UTC. Change it to extend or shorten the access. Empty: for good.",
        ),
        column(
            "Revoked",
            By::Both,
            Input::Check,
            75,
            "Tick it to take the access away.",
        ),
        column(
            "Order",
            By::Stor,
            Input::Text,
            260,
            "The order that paid for it.",
        ),
    ],
};
/// The sales: one row per product line of each order that was paid or needs the merchant.
pub static ORDERS: Role = Role {
    title: "Orders",
    signature: &["Order", "SKU", "Transaction"],
    columns: &[
        column(
            "Date",
            By::Stor,
            Input::Date,
            130,
            "When it was ordered (UTC).",
        ),
        column("Order", By::Stor, Input::Text, 260, "The order's ID."),
        column("SKU", By::Stor, Input::Text, 130, "What was bought."),
        column(
            "Product",
            By::Stor,
            Input::Text,
            220,
            "Its title when sold.",
        ),
        column(
            "Quantity",
            By::Stor,
            Input::Number,
            75,
            "Units, or periods.",
        ),
        column("Amount", By::Stor, Input::Number, 90, "In the token."),
        column("Token", By::Stor, Input::Text, 75, "What it was paid in."),
        column("Network", By::Stor, Input::Text, 100, "Where it was paid."),
        column(
            "Status",
            By::Stor,
            Input::Text,
            120,
            "delivered: done. late payment, manual review, stray payment, unclaimed payment: it needs you.",
        ),
        column("Transaction", By::Stor, Input::Text, 200, "On the network."),
        column(
            "Answers",
            By::Stor,
            Input::Long,
            240,
            "What the buyer answered to the product's Ask.",
        ),
    ],
};
pub static TOKENS: Role = Role {
    title: "Tokens",
    signature: &["Token", "Asset", "USD rate"],
    columns: &[
        column(
            "Token",
            By::Both,
            Input::Text,
            90,
            "The name prices use. Delete a row to stop accepting the token.",
        ),
        column("Network", By::Stor, Input::Text, 110, "For you to read."),
        column(
            "Asset",
            By::Both,
            Input::Text,
            400,
            "The exact token. It must be one your payment server offers.",
        ),
        column(
            "CoinGecko",
            By::Both,
            Input::Text,
            160,
            "The token's CoinGecko ID: Stor keeps its USD rate up to date by it. Empty it to set the rate yourself.",
        ),
        column(
            "USD rate",
            By::Both,
            Input::Number,
            90,
            "Dollars per token. Written by Stor when CoinGecko is filled in, else yours.",
        ),
        column(
            "Rate time",
            By::Stor,
            Input::Date,
            130,
            "Written by Stor: when CoinGecko priced it (UTC).",
        ),
    ],
};
/// `Setting | Value | Notes`: the Store and Payments tabs, told apart by their settings.
const SETTINGS: [Column; 3] = [
    column("Setting", By::You, Input::Text, 140, "Don't rename these."),
    column("Value", By::You, Input::Text, 420, "Yours to fill in."),
    column("Notes", By::Stor, Input::Text, 460, "What it does."),
];
pub static STORE: Role = Role {
    title: "Store",
    signature: &["Setting", "Value"],
    columns: &SETTINGS,
};
pub static PAYMENTS: Role = Role {
    title: "Payments",
    signature: &["Setting", "Value"],
    columns: &SETTINGS,
};
const STORE_KEYS: [&str; 6] = ["status", "title", "description", "website", "home", "style"];
const PAYMENTS_KEYS: [&str; 5] = ["url", "key", "address", "events", "events secret"];

/// Most SKUs and orders one post's Access may list.
pub const REQUIRES_MAX: usize = 20;
/// Longest Title, Teaser and Body of a post, in characters. A cell holds 50,000.
pub const TITLE_MAX: usize = 200;
pub const TEASER_MAX: usize = 2_000;
pub const BODY_MAX: usize = 45_000;
/// Most rows Stor reads from the Access tab, header included: it grows with every sale,
/// so past [`ROWS`] it is read on in pages of [`PAGE`].
pub const ACCESS_ROWS: usize = 50_001;
pub const PAGE: usize = 5_000;
/// Most rows Stor reads from the Codes tab, header included. Like Access, it grows (a
/// row per unit sold), so past [`ROWS`] it is read on in pages of [`PAGE`].
pub const CODES_ROWS: usize = 50_001;
/// Longest Order cell Stor keeps, in characters.
const ORDER_MAX: usize = 200;
/// Most rows Stor reads from one tab: a header and 1000 products or posts.
pub const ROWS: usize = 1001;
/// Most columns Stor reads from one tab: a merchant's own may stand between Stor's, and a
/// map is as wide as its hall.
pub const COLUMNS: usize = 104;

/// One tab of a source: its stable ID, its title and its first rows as text.
#[derive(Clone, Debug)]
pub struct Tab {
    pub id: i64,
    pub title: String,
    pub rows: Vec<Vec<String>>,
    /// The cells that were merged into one.
    pub merges: Vec<Area>,
}
/// A rectangle of a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub row: usize,
    pub column: usize,
    pub height: usize,
    pub width: usize,
}
impl Tab {
    /// Rows as a tab, to be read by their names.
    pub fn of(id: i64, rows: Vec<Vec<String>>) -> Self {
        Self {
            id,
            title: String::new(),
            rows,
            merges: Vec::new(),
        }
    }
    fn cell(&self, row: usize, column: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.get(column))
            .map_or("", |c| c.trim())
    }
    fn is_empty(&self) -> bool {
        self.rows.iter().flatten().all(|c| c.trim().is_empty())
    }
    /// A header and nothing below it. Unticked checkboxes are nothing.
    fn is_bare(&self) -> bool {
        self.rows
            .iter()
            .skip(1)
            .flatten()
            .all(|c| matches!(c.trim().to_ascii_lowercase().as_str(), "" | "false"))
    }
    pub fn plays(&self, role: &Role) -> bool {
        role.signature
            .iter()
            .all(|name| find(&self.rows, name).is_some())
    }
    /// The lowercase settings of a `Setting | Value` tab.
    fn keys(&self) -> Vec<String> {
        let Some(at) = find(&self.rows, "Setting") else {
            return Vec::new();
        };
        (1..self.rows.len())
            .map(|r| self.cell(r, at).to_ascii_lowercase())
            .filter(|k| !k.is_empty())
            .collect()
    }
    /// The tab read as `role`. A column that must be there and isn't, or is there twice, is
    /// an error: read as empty cells, a missing Access would open every paid post.
    pub fn table(&self, role: &'static Role) -> Result<Table<'_>, Problem> {
        let mut at = Vec::with_capacity(role.columns.len());
        for column in role.columns {
            let mut found = self
                .rows
                .first()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, name)| name.trim().eq_ignore_ascii_case(column.name))
                .map(|(i, _)| i);
            let first = found.next();
            if column.by != By::Stor && first.is_none() {
                return Err(role.wrong(format!(
                    "no {} column. Put its name back in row 1",
                    column.name
                )));
            }
            if found.next().is_some() {
                return Err(role.wrong(format!("two columns are named {}. Keep one", column.name)));
            }
            at.push(first);
        }
        Ok(Table {
            rows: &self.rows,
            role,
            at,
        })
    }
}
/// The column of `rows` named `name` in the first row.
pub fn find(rows: &[Vec<String>], name: &str) -> Option<usize> {
    rows.first()?
        .iter()
        .position(|cell| cell.trim().eq_ignore_ascii_case(name))
}

/// A tab's rows, their cells by column name.
pub struct Table<'a> {
    rows: &'a [Vec<String>],
    role: &'static Role,
    at: Vec<Option<usize>>,
}
impl Table<'_> {
    /// Where a column stands in the tab, if it is there.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.at[self.role.place(name)]
    }
    pub fn get(&self, row: usize, name: &str) -> &str {
        self.column(name)
            .and_then(|c| self.rows.get(row)?.get(c))
            .map_or("", |cell| cell.trim())
    }
    /// The rows (from 1, the first below the header) with anything the merchant wrote.
    /// What Stor wrote beside it doesn't count, nor an unticked checkbox.
    pub fn filled(&self) -> impl Iterator<Item = usize> + '_ {
        (1..self.rows.len()).filter(|r| {
            self.role.columns.iter().any(|c| {
                let cell = self.get(*r, c.name);
                c.by != By::Stor
                    && !cell.is_empty()
                    && !(c.input == Input::Check && cell.eq_ignore_ascii_case("false"))
            })
        })
    }
}

/// What is wrong in a source, and where: `Products row 7: Stock must be a whole number`.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub tab: &'static str,
    /// The row as the sheet numbers it.
    pub row: Option<usize>,
    pub text: String,
}
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.row {
            Some(row) => write!(f, "{} row {row}: {}", self.tab, self.text),
            None => write!(f, "{}: {}", self.tab, self.text),
        }
    }
}
impl std::error::Error for Problem {}
impl Role {
    pub fn wrong(&self, text: impl std::fmt::Display) -> Problem {
        Problem {
            tab: self.title,
            row: None,
            text: text.to_string(),
        }
    }
    /// A problem in a row, by its index in the tab.
    pub fn wrong_at(&self, index: usize, text: impl std::fmt::Display) -> Problem {
        Problem {
            tab: self.title,
            row: Some(index + 1),
            text: text.to_string(),
        }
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
    /// Nothing: what was there is cleared.
    Empty,
}
pub fn text(s: impl Into<String>) -> Cell {
    Cell::Text(s.into())
}
fn header(role: &Role) -> Vec<Cell> {
    role.columns
        .iter()
        .map(|c| Cell::Header(c.name.into()))
        .collect()
}
/// A row in the order of `role`'s columns, put in the order of the tab's own (its first row).
/// The merchant's columns get nothing, and a column the tab lacks is left out.
pub fn arrange(first: &[String], role: &Role, row: Vec<Cell>) -> Vec<Cell> {
    let mut out = Vec::new();
    for (column, cell) in role.columns.iter().zip(row) {
        if let Some(at) = first
            .iter()
            .position(|name| name.trim().eq_ignore_ascii_case(column.name))
        {
            if out.len() <= at {
                out.resize(at + 1, Cell::Empty);
            }
            out[at] = cell;
        }
    }
    out
}

/// Which tab plays which role, by index into the tabs. Tabs with no content are spare.
#[derive(Debug, Default)]
pub struct Layout {
    pub store: Option<usize>,
    pub products: Option<usize>,
    pub posts: Option<usize>,
    pub sections: Option<usize>,
    pub orders: Option<usize>,
    pub access: Option<usize>,
    pub codes: Option<usize>,
    pub payments: Option<usize>,
    pub tokens: Option<usize>,
    pub empty: Vec<usize>,
}
pub fn classify(tabs: &[Tab]) -> anyhow::Result<Layout> {
    let mut layout = Layout::default();
    for (index, tab) in tabs.iter().enumerate() {
        let (slot, role) = if tab.is_empty() {
            layout.empty.push(index);
            continue;
        } else if tab.plays(&PRODUCTS) {
            (&mut layout.products, &PRODUCTS)
        } else if tab.plays(&POSTS) {
            (&mut layout.posts, &POSTS)
        } else if tab.plays(&SECTIONS) {
            (&mut layout.sections, &SECTIONS)
        } else if tab.plays(&ORDERS) {
            (&mut layout.orders, &ORDERS)
        } else if tab.plays(&ACCESS) {
            (&mut layout.access, &ACCESS)
        } else if tab.plays(&CODES) {
            (&mut layout.codes, &CODES)
        } else if tab.plays(&TOKENS) {
            (&mut layout.tokens, &TOKENS)
        } else if tab.plays(&STORE) {
            let keys = tab.keys();
            if keys.iter().any(|k| PAYMENTS_KEYS.contains(&k.as_str())) {
                (&mut layout.payments, &PAYMENTS)
            } else if keys.iter().any(|k| STORE_KEYS.contains(&k.as_str())) {
                (&mut layout.store, &STORE)
            } else {
                continue;
            }
        } else {
            continue;
        };
        anyhow::ensure!(
            slot.is_none(),
            "two tabs look like {}. Keep one",
            role.title
        );
        *slot = Some(index);
    }
    Ok(layout)
}
/// Whether the role's tab is missing or has only its header.
pub fn wants_content(tabs: &[Tab], role: Option<usize>) -> bool {
    role.is_none_or(|i| tabs[i].is_bare())
}

mod map;
mod read;
mod template;
#[cfg(test)]
mod tests;
pub use map::*;
pub use read::*;
pub use template::*;
