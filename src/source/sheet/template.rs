//! What Stor writes: the starting content of a new source's tabs, and the rows it appends.
use super::*;

/// A column's letters, as formulas name it: 0 is A, 26 is AA.
pub fn letter(mut column: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'A' + (column % 26) as u8));
        if column < 26 {
            return out;
        }
        column = column / 26 - 1;
    }
}
/// A row of `role` with the cells named, in the order of its columns.
fn row_of(role: &Role, cells: &[(&str, Cell)]) -> Vec<Cell> {
    role.columns
        .iter()
        .map(|column| {
            cells
                .iter()
                .find(|(name, _)| *name == column.name)
                .map_or(Cell::Empty, |(_, cell)| cell.clone())
        })
        .collect()
}

/// An Access row as Stor writes it: Revoked is an unticked checkbox, an access for good
/// has no Until, and a grant from the start of time no From.
pub fn access_row(grant: &Grant, product: &str) -> Vec<Cell> {
    let when = |t: Option<i64>| t.map_or(Cell::Empty, Cell::Date);
    row_of(
        &ACCESS,
        &[
            ("Key", text(grant.key.as_str())),
            ("SKU", text(&grant.sku)),
            ("Product", text(product)),
            ("From", when(Some(grant.starts_at).filter(|t| *t > 0))),
            ("Until", when(grant.ends_at)),
            ("Revoked", Cell::Check(false)),
            ("Order", text(&grant.order)),
        ],
    )
}
/// A tab of `role` with nothing but its header.
pub fn empty_template(role: &Role) -> Vec<Vec<Cell>> {
    vec![header(role)]
}

struct Sample {
    sku: &'static str,
    title: &'static str,
    kind: &'static str,
    price: &'static str,
    duration: &'static str,
    /// Stock, or Seats with a Duration that ends.
    quantity: &'static str,
    /// The title of one of [`SAMPLE_MAPS`].
    map: &'static str,
    /// Days from now it takes place in, at seven in the evening.
    in_days: Option<i64>,
    details: &'static str,
    description: &'static str,
    /// Picsum seeds.
    photos: &'static [&'static str],
    delivery: &'static str,
    ask: &'static str,
}
const SAMPLE: Sample = Sample {
    sku: "",
    title: "",
    kind: "",
    price: "",
    duration: "",
    quantity: "",
    map: "",
    in_days: None,
    details: "",
    description: "",
    photos: &[],
    delivery: "",
    ask: "",
};
/// Products of each Type, to show what a store looks like and how each is filled in.
const SAMPLES: [Sample; 11] = [
    Sample {
        sku: "membership",
        title: "Membership",
        kind: "subscription",
        price: "Monthly: 10 USD\nYearly: 100 USD",
        duration: "Monthly: 1 month\nYearly: 1 year",
        description: "Every members-only post, the archive, and a monthly live session.\n\n- New posts every week\n- The whole archive\n- Renew when you like, nothing is charged by itself",
        photos: &["community-1"],
        delivery: "Welcome! The members' posts are open now.",
        ..SAMPLE
    },
    Sample {
        sku: "desktop-app",
        title: "Desktop app",
        kind: "software",
        price: "Personal: 45 USD\nTeam: 149 USD",
        duration: "lifetime",
        details: "Platforms: macOS, Windows, Linux\nVersion: 2.4\nUpdates: Free for life",
        description: "Notes that stay on your computer, and are found in a blink.\n\n## Fast\nOpens at once and works offline. A library of a hundred thousand notes is searched as you type.\n\n## Yours\nPlain files in a folder of your own. No account, no cloud, nothing to cancel.\n\n## What you get\n- **Personal**: two computers\n- **Team**: ten computers and priority support",
        photos: &["app-1", "app-2", "app-3"],
        delivery: "Download: https://example.com/app (sample)\nYour access key is the license: paste it into the app.",
        ..SAMPLE
    },
    Sample {
        sku: "starter-guide",
        title: "Crypto payments starter guide",
        kind: "download",
        price: "12 USD",
        details: "Format: PDF, EPUB\nPages: 60\nLanguage: English",
        description: "Wallets, networks, fees and confirmations, explained without jargon.\n\n1. Your first wallet\n2. Choosing a network\n3. Getting paid",
        photos: &["guide-1", "guide-2"],
        delivery: "Download: https://example.com/guide (sample)",
        ..SAMPLE
    },
    Sample {
        sku: "sticker-pack",
        title: "Sticker pack",
        kind: "goods",
        price: "3 TOKEN",
        quantity: "200",
        description: "Twelve vinyl stickers, posted anywhere.",
        photos: &["stickers-1", "stickers-2"],
        delivery: "Thank you! Your stickers are posted within two days.",
        ask: "Name and postal address\nNote for us (optional)",
        ..SAMPLE
    },
    Sample {
        sku: "t-shirt",
        title: "T-shirt",
        kind: "goods",
        price: "S: 25 USD\nM: 25 USD\nL: 25 USD\nXL: 28 USD",
        quantity: "S: 10\nM: 20\nL: 20\nXL: 0",
        details: "Material: Organic cotton\nFit: Regular",
        description: "Heavy cotton, printed by hand. Each size has its own Stock: XL is sold out.",
        photos: &["shirt-1", "shirt-2"],
        delivery: "Thank you! Your T-shirt is on its way (sample).",
        ask: "Name and postal address",
        ..SAMPLE
    },
    Sample {
        sku: "consulting",
        title: "One-hour call",
        kind: "service",
        price: "150 USD",
        map: "Timetable",
        details: "Length: 60 minutes\nWhere: Video call",
        description: "A call about payments, wallets or your product. Pick an hour that suits you.\n\n- Send your questions ahead\n- Notes and a recording the same day",
        photos: &["call-1"],
        delivery: "Join at the hour you picked: https://example.com/call (sample)",
        ask: "What would you like to talk about?",
        ..SAMPLE
    },
    Sample {
        sku: "evening-show",
        title: "An evening show",
        kind: "ticket",
        price: "Standard: 20 USD\nFront: 35 USD\nBox: 90 USD",
        map: "Hall",
        in_days: Some(30),
        details: "Where: Main hall\nDoors: 18:00\nLength: 2 hours",
        description: "Seats are drawn in the Hall tab. Another evening is another row with the same Map and its own prices.",
        photos: &["show-1"],
        delivery: "Show this order at the door (sample).",
        ask: "Name on the tickets",
        ..SAMPLE
    },
    Sample {
        sku: "meetup",
        title: "Community meetup",
        kind: "ticket",
        price: "Entry: 10 USD\nEntry and dinner: 30 USD\nOnline: 5 USD",
        quantity: "Entry: 80\nEntry and dinner: 20",
        in_days: Some(45),
        details: "Where: The old library, and online",
        description: "Talks, questions and time to meet. No seats to choose: a ticket lets you in.",
        photos: &["meetup-1", "meetup-2"],
        delivery: "Show this order at the door. The stream: https://example.com/live (sample)",
        ask: "Name on the ticket",
        ..SAMPLE
    },
    Sample {
        sku: "website-ads",
        title: "Ads on our website",
        kind: "slot",
        price: "Banner: 200 USD\nSidebar: 80 USD\nSponsor: 50 USD",
        duration: "1 month",
        map: "Website",
        details: "Audience: 20,000 readers a month\nFormat: PNG or SVG, no animation",
        description: "The page is drawn in the Website tab, with each place where it is seen. One advertiser holds a place at a time, and renews it before it ends to keep it.",
        photos: &["sponsor-1"],
        delivery: "Send your picture to ads@example.com (sample)",
        ask: "Where should it link to?",
        ..SAMPLE
    },
    Sample {
        sku: "video-mention",
        title: "A mention in a video",
        kind: "slot",
        price: "300 USD",
        duration: "1 week",
        quantity: "1",
        details: "Length: 30 seconds\nAudience: 50,000 views",
        description: "One sponsor a week, in the first minute of the video.",
        photos: &["video-1"],
        delivery: "Send your text to ads@example.com (sample)",
        ask: "What do you advertise?",
        ..SAMPLE
    },
    Sample {
        sku: "support",
        title: "Support the project",
        kind: "donation",
        price: "Coffee: 5 USD\nLunch: 15 USD\nA month of hosting: 50 USD",
        description: "A thank-you that keeps the work going.",
        delivery: "Thank you for your support!",
        ..SAMPLE
    },
];

/// A cell of an example of a map: where it stands (row, column), how many rows and columns
/// it takes, and what it says.
type Drawn = ((usize, usize), (usize, usize), &'static str);
/// An example of a map: rows of seats, a page, a week.
pub struct SampleMap {
    pub title: &'static str,
    drawn: fn() -> Vec<Drawn>,
    /// What the names in its cells are, to tint them.
    names: &'static [&'static str],
}
pub static SAMPLE_MAPS: [SampleMap; 3] = [
    SampleMap {
        title: "Hall",
        drawn: hall,
        names: &["Standard", "Front", "Box"],
    },
    SampleMap {
        title: "Website",
        drawn: website,
        names: &["Banner", "Sidebar", "Sponsor"],
    },
    SampleMap {
        title: "Timetable",
        drawn: timetable,
        names: &["*"],
    },
];
/// Eight rows of ten seats with an aisle, boxes at the sides.
fn hall() -> Vec<Drawn> {
    let mut cells: Vec<Drawn> = vec![((0, 3), (1, 11), "STAGE")];
    for (at, name) in ["A", "B", "C", "D", "E", "F", "G", "H"]
        .into_iter()
        .enumerate()
    {
        let row = at + 2;
        cells.push(((row, 2), (1, 1), name));
        for seat in 0..10 {
            // The aisle is a gap after the fifth seat.
            let column = 3 + seat + usize::from(seat >= 5);
            let tier = if at < 2 { "Front" } else { "Standard" };
            cells.push(((row, column), (1, 1), tier));
        }
    }
    for (row, left, right) in [
        (2, "Box | Box 1 | For four", "Box | Box 2 | For four"),
        (6, "Box | Box 3 | For four", "Box | Box 4 | For four"),
    ] {
        cells.push(((row, 0), (3, 2), left));
        cells.push(((row, 14), (3, 2), right));
    }
    cells
}
/// A page as its readers see it.
fn website() -> Vec<Drawn> {
    vec![
        ((0, 0), (1, 8), "Menu"),
        (
            (1, 0),
            (2, 8),
            "Banner | Top banner | 970 × 250, on every page",
        ),
        ((3, 0), (4, 6), "Article"),
        ((3, 6), (2, 2), "Sidebar | Sidebar, top | 300 × 250"),
        ((5, 6), (2, 2), "Sidebar | Sidebar, bottom | 300 × 250"),
        ((7, 0), (1, 2), "Sponsor | Footer 1 | Logo and link"),
        ((7, 2), (1, 2), "Sponsor | Footer 2 | Logo and link"),
        ((7, 4), (1, 2), "Sponsor | Footer 3 | Logo and link"),
        ((7, 6), (1, 2), "Sponsor | Footer 4 | Logo and link"),
        ((8, 0), (1, 8), "Contacts"),
    ]
}
/// The free hours of a week.
fn timetable() -> Vec<Drawn> {
    let mut cells: Vec<Drawn> = Vec::new();
    for (at, day) in ["Mon", "Tue", "Wed", "Thu", "Fri"].into_iter().enumerate() {
        cells.push(((0, at + 1), (1, 1), day));
    }
    for (at, (hour, free)) in [
        ("10:00", "*** *"),
        ("11:00", "* ***"),
        ("14:00", "**** "),
        ("16:00", " ****"),
    ]
    .into_iter()
    .enumerate()
    {
        cells.push(((at + 1, 0), (1, 1), hour));
        for (day, _) in free.char_indices().filter(|(_, c)| *c == '*') {
            cells.push(((at + 1, day + 1), (1, 1), "*"));
        }
    }
    cells
}
impl SampleMap {
    pub fn cells(&self) -> Vec<Vec<Cell>> {
        let drawn = (self.drawn)();
        let height = drawn
            .iter()
            .map(|((row, _), ..)| row + 1)
            .max()
            .unwrap_or(0);
        let mut rows = vec![Vec::new(); height];
        for ((row, column), _, text) in drawn {
            let line: &mut Vec<Cell> = &mut rows[row];
            if line.len() <= column {
                line.resize(column + 1, Cell::Empty);
            }
            line[column] = super::text(text);
        }
        rows
    }
    fn areas(&self, keep: impl Fn(&Area, &str) -> bool) -> Vec<Area> {
        (self.drawn)()
            .into_iter()
            .map(|((row, column), (height, width), text)| {
                (
                    Area {
                        row,
                        column,
                        height,
                        width,
                    },
                    text,
                )
            })
            .filter(|(area, text)| keep(area, text))
            .map(|(area, _)| area)
            .collect()
    }
    pub fn merges(&self) -> Vec<Area> {
        self.areas(|area, _| area.height * area.width > 1)
    }
    pub fn places(&self) -> Vec<Area> {
        self.areas(|_, text| {
            self.names
                .contains(&text.split('|').next().unwrap_or_default().trim())
        })
    }
}
fn photo(seed: &str, size: &str) -> String {
    format!("https://picsum.photos/seed/payroof-{seed}/{size}.jpg")
}
/// A new Products tab with the samples. `symbol` is a token the payment server offers, for
/// the ones priced in a token. Without one (a store made before its payment server is
/// known), those are priced in dollars only, which every token with a USD rate can pay.
pub fn products_template(symbol: Option<&str>) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&PRODUCTS)];
    for s in &SAMPLES {
        let ends = !matches!(s.duration, "" | "lifetime");
        let images: Vec<String> = s.photos.iter().map(|p| photo(p, "1200/800")).collect();
        let day = crate::time::now() / 86_400;
        rows.push(row_of(
            &PRODUCTS,
            &[
                ("SKU", text(s.sku)),
                ("Show", Cell::Check(true)),
                ("Title", text(s.title)),
                ("Type", text(s.kind)),
                ("Price", text(sample_price(s.price, symbol))),
                ("Duration", text(s.duration)),
                (
                    if ends { "Seats" } else { "Stock" },
                    s.quantity
                        .parse()
                        .map_or_else(|_| text(s.quantity), Cell::Number),
                ),
                ("Map", text(s.map)),
                (
                    "Date",
                    s.in_days.map_or(Cell::Empty, |days| {
                        Cell::Date((day + days) * 86_400 + 19 * 3600)
                    }),
                ),
                ("Details", text(s.details)),
                ("Description", text(s.description)),
                ("Images", text(images.join("\n"))),
                ("Delivery", text(s.delivery)),
                ("Ask", text(s.ask)),
            ],
        ));
    }
    rows
}
/// A sample price with `TOKEN` as the server's token. Without one, its dollar lines
/// (or the token's amount in dollars, when it has none).
pub(super) fn sample_price(price: &str, symbol: Option<&str>) -> String {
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

/// A new Posts tab: one post of each sort, published at `now`. The one for members is there
/// when the store sells a subscription (`members`).
pub fn posts_template(now: i64, members: bool) -> Vec<Vec<Cell>> {
    let photos = |seeds: &[&str]| {
        let sizes = ["1200/800", "800/1000", "1000/1000", "1200/700", "800/1100"];
        seeds
            .iter()
            .zip(sizes.iter().cycle())
            .map(|(seed, size)| photo(seed, size))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let minute = 60;
    let mut rows = vec![
        header(&POSTS),
        row_of(
            &POSTS,
            &[
                ("ID", text("welcome")),
                ("Publish", Cell::Date(now)),
                ("Title", text("Welcome")),
                ("Access", text("free")),
                (
                    "Body",
                    text(
                        "This post is **free**: everyone reads it. A post can be a line or a long article, written in Markdown.\n\n## What works here\n\n- Headings, **bold**, *italic*, ~~struck~~, <mark>marked</mark> and `code`\n- Lists, tables, quotes and [links](https://example.com)\n- Images, video, audio and files, from Google Drive or any link\n\n> Change this row in the sheet and the post follows within a few minutes.\n\n| Access | Price | Who reads it |\n| --- | --- | --- |\n| free | | Everyone |\n| members | | Subscribers |\n| | 3 USD | Whoever buys the post |\n| members | 3 USD | Both |",
                    ),
                ),
            ],
        ),
        row_of(
            &POSTS,
            &[
                ("ID", text("five-photos")),
                ("Publish", Cell::Date(now - minute)),
                ("Title", text("Five photos")),
                ("Access", text("free")),
                (
                    "Body",
                    text("Layout decides how they are shown: *masonry* here."),
                ),
                (
                    "Media",
                    text(photos(&["post-1", "post-2", "post-3", "post-4", "post-5"])),
                ),
                ("Layout", text("masonry")),
            ],
        ),
    ];
    if members {
        rows.push(row_of(
            &POSTS,
            &[
                ("ID", text("behind-the-scenes")),
                ("Publish", Cell::Date(now - 2 * minute)),
                ("Title", text("Behind the scenes")),
                ("Access", text("members")),
                ("Teaser", text("How this month's work was made, step by step.")),
                (
                    "Body",
                    text(
                        "Only members read this, for as long as their subscription lasts.\n\n![](1)\n\nAn image can stand anywhere in the text: `![](1)` is the first file of *Media*. What the text doesn't place is shown below it.",
                    ),
                ),
                ("Media", text(photos(&["scenes-1", "scenes-2", "scenes-3"]))),
                ("Layout", text("slider")),
            ],
        ));
    }
    rows.push(row_of(
        &POSTS,
        &[
            ("ID", text("field-notes")),
            ("Publish", Cell::Date(now - 3 * minute)),
            ("Title", text("Field notes, issue 1")),
            (
                "Access",
                text(if members { "members" } else { "" }),
            ),
            ("Price", text("3 USD")),
            (
                "Teaser",
                text("A long read, sold by itself. Its Price opens this one post for good."),
            ),
            (
                "Body",
                text(
                    "## Issue 1\n\nWhoever buys this post keeps it. With *Access* filled in too, either one opens it.\n\n1. Write the post here\n2. Set its *Price*\n3. Pick a *Publish* date",
                ),
            ),
            ("Media", text(photo("notes-1", "1200/700"))),
        ],
    ));
    rows.push(row_of(
        &POSTS,
        &[
            ("ID", text("draft")),
            ("Title", text("A draft")),
            (
                "Body",
                text("No Publish date, so nobody sees this. Give it one to publish."),
            ),
        ],
    ));
    rows
}
/// A new Tokens tab: every token the payment server offers, one row per network. A dollar
/// stablecoin is worth a dollar, which its merchant may change; Stor fills in the rate of
/// any other whose CoinGecko ID is known, and keeps it up to date.
pub fn tokens_template(assets: &[serde_json::Value]) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&TOKENS)];
    for asset in assets {
        let symbol = asset["symbol"].as_str().unwrap_or_default();
        let dollar = ["USDC", "USDT", "DAI"].contains(&symbol.to_ascii_uppercase().as_str());
        rows.push(row_of(
            &TOKENS,
            &[
                ("Token", text(symbol)),
                (
                    "Network",
                    text(asset["network"].as_str().unwrap_or_default()),
                ),
                ("Asset", text(asset["id"].as_str().unwrap_or_default())),
                ("CoinGecko", text(coingecko(symbol))),
                (
                    "USD rate",
                    if dollar {
                        Cell::Number(1.0)
                    } else {
                        Cell::Empty
                    },
                ),
            ],
        ));
    }
    rows
}
/// CoinGecko's ID of common tokens that aren't dollars. Others are left for the merchant.
fn coingecko(symbol: &str) -> &'static str {
    match symbol.to_ascii_uppercase().as_str() {
        "ETH" => "ethereum",
        "WETH" => "weth",
        "POL" | "MATIC" => "polygon-ecosystem-token",
        "BNB" => "binancecoin",
        "WBTC" => "wrapped-bitcoin",
        "ARB" => "arbitrum",
        "OP" => "optimism",
        "EURC" => "euro-coin",
        _ => "",
    }
}
/// What each tab is for, as the Store tab explains it.
const GUIDE: [(&str, &str, &str); 10] = [
    (
        "Store",
        "You",
        "This page: the store's name, look and front page. STATUS says how it is doing.",
    ),
    (
        "Products",
        "You",
        "What you sell, one row each. Grey columns are Stor's: what is sold, what is left, and what to fix.",
    ),
    (
        "Hall, Website, Timetable",
        "You",
        "Examples of maps: what stands in a grid and is chosen by its place. Copy one and draw your own, name it in a product's Map, and delete those you don't need.",
    ),
    (
        "Posts",
        "You",
        "Your feed: free posts, posts for subscribers, posts sold one by one. Delete the tab if you have none.",
    ),
    (
        "Payments",
        "You",
        "Where the money goes: URL and KEY from Payroof Wallet.",
    ),
    (
        "Codes",
        "You",
        "Optional: a tab you add (Code, SKU, Order) when each buyer must get a code of their own.",
    ),
    (
        "Orders",
        "Stor",
        "Every sale, one row per product. Anything but delivered in Status needs you.",
    ),
    (
        "Access",
        "Stor and you",
        "Who holds what. Tick Revoked to take access away, change Until to extend it, add a row to give it.",
    ),
    ("Stats", "Stor", "Charts of the Orders."),
    (
        "Tokens",
        "Stor and you",
        "The tokens you accept and their dollar rates. Delete a row to stop taking one.",
    ),
];
/// A Store tab: the settings with what each does, and beside them what the other tabs are
/// for.
pub fn store_template(metadata: &Metadata) -> Vec<Vec<Cell>> {
    let style = format!("{} {}", metadata.theme, metadata.style);
    let front = serde_json::to_value(metadata.layout)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let settings = [
        (
            "STATUS",
            "Starting…",
            "Written by Stor: Live, or the first thing to fix. Products and Posts say more in each row.",
        ),
        (
            "Title",
            metadata.title.as_str(),
            "The store's name. Required.",
        ),
        (
            "Description",
            metadata.description.as_str(),
            "Shown under the name.",
        ),
        (
            "Website",
            metadata.website.as_deref().unwrap_or_default(),
            "Optional https:// link to your site.",
        ),
        (
            "Layout",
            front.as_str(),
            "The front page. shop: your products, each type its own way. feed: your posts. auto picks by what you have.",
        ),
        (
            "Style",
            style.trim(),
            "The theme, then optional CSS. light or dark fixes it, auto follows each visitor. E.g. dark .store { --store-accent: #c2410c; }",
        ),
    ];
    let mut rows = vec![header(&STORE)];
    rows.extend(
        settings
            .iter()
            .map(|(name, value, note)| vec![text(*name), text(*value), text(*note)]),
    );
    let mut guide = vec![["Tab", "Who writes", "What it is for"].map(|t| Cell::Header(t.into()))];
    guide.extend(GUIDE.map(|(tab, who, what)| [text(tab), text(who), text(what)]));
    for (at, cells) in guide.into_iter().enumerate() {
        if rows.len() <= at {
            rows.push(Vec::new());
        }
        rows[at].resize(GUIDE_COLUMN, Cell::Empty);
        rows[at].extend(cells);
    }
    rows
}
/// Where the guide stands in the Store tab, one column clear of the settings.
pub const GUIDE_COLUMN: usize = SETTINGS.len() + 1;
/// A new store's presentation, to begin with.
pub fn sample_metadata(store: &str) -> Metadata {
    Metadata {
        description: "Paid in crypto, delivered the moment your payment confirms.".into(),
        ..Metadata::new(store)
    }
}
/// A new Payments tab: the payment server's URL and KEY, from the Wallet.
pub fn payments_template(url: &str, key: &str) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&PAYMENTS)];
    rows.extend(
        [
            (
                "URL",
                url,
                "Where payments are made: the address of your Payroof server. Payroof Wallet → Project → Stores → Connect store gives it.",
            ),
            (
                "KEY",
                key,
                "Lets Stor create a payment address for each order. It can't move funds. From the same place as URL.",
            ),
            (
                "ADDRESS",
                "product",
                "Where buyers pay. product: every product has one address of its own, so many small payments are collected at once and cost one network fee. order: a new address for each order, which keeps buyers apart but costs a fee for each. A product may say otherwise in its Address.",
            ),
            (
                "EVENTS",
                "",
                "Optional. An HTTPS address of your own that Stor tells when an order is paid, paid late, needs your review or got a payment to refund (signed JSON).",
            ),
            ("EVENTS SECRET", "", EVENTS_SECRET_NOTE),
        ]
        .map(|(name, value, note)| vec![text(name), text(value), text(note)]),
    );
    rows
}
/// What the EVENTS SECRET row says of itself.
pub const EVENTS_SECRET_NOTE: &str = "Signs the events (HMAC-SHA256). Stor fills it in when EVENTS is set; clear it to get a new one.";
/// The tabs a merchant may make by hand instead, as Stor would fill them: named by
/// file, since an imported CSV becomes a tab of that name. Tokens has its header only.
/// Stor lists the payment server's tokens in it. Payments' URL and KEY are left empty.
pub const SAMPLE_TABLES: [&str; 11] = [
    "Store",
    "Products",
    "Posts",
    "Payments",
    "Orders",
    "Access",
    "Tokens",
    "Codes",
    "Hall",
    "Website",
    "Timetable",
];
pub fn sample_table(name: &str) -> Option<Vec<Vec<Cell>>> {
    Some(match name {
        "Store" => store_template(&sample_metadata("My store")),
        "Products" => products_template(None),
        "Posts" => posts_template(crate::time::now(), true),
        "Payments" => payments_template("", ""),
        "Orders" => empty_template(&ORDERS),
        "Access" => empty_template(&ACCESS),
        "Tokens" => empty_template(&TOKENS),
        "Codes" => empty_template(&CODES),
        name => SAMPLE_MAPS.iter().find(|m| m.title == name)?.cells(),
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
                    // As a sheet reads a date typed in.
                    Cell::Date(t) => chrono::DateTime::from_timestamp(*t, 0)
                        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default(),
                    Cell::Check(b) => b.to_string(),
                    Cell::Empty => String::new(),
                })
                .collect()
        })
        .collect()
}
/// Rows as CSV, which Google Sheets imports with formulas as formulas.
pub fn csv(rows: &[Vec<Cell>]) -> anyhow::Result<String> {
    let mut out = csv::Writer::from_writer(Vec::new());
    // A record has as many fields as the others: the rows of a map differ in length.
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for mut row in render(rows) {
        row.resize(width, String::new());
        out.write_record(&row)?;
    }
    Ok(String::from_utf8(out.into_inner()?)?)
}
