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
    quantity: Option<f64>,
    description: &'static str,
    /// Picsum seeds.
    photos: &'static [&'static str],
    delivery: &'static str,
    ask: &'static str,
}
/// One product of each Type, to show what a store looks like and how each is filled in.
const SAMPLES: [Sample; 9] = [
    Sample {
        sku: "membership",
        title: "Membership",
        kind: "subscription",
        price: "10 USD",
        duration: "1 month",
        quantity: None,
        description: "Every members-only post, the archive, and a monthly live session.\n\n- New posts every week\n- The whole archive\n- Renew when you like, nothing is charged by itself",
        photos: &["community-1"],
        delivery: "Welcome! The members' posts are open now.",
        ask: "",
    },
    Sample {
        sku: "app-license",
        title: "Desktop app",
        kind: "license",
        price: "45 USD",
        duration: "lifetime",
        quantity: None,
        description: "A lifetime license for two computers. Works offline.",
        photos: &["app-1", "app-2"],
        delivery: "Download: https://example.com/app (sample)\nYour access key is the license: paste it into the app.",
        ask: "",
    },
    Sample {
        sku: "starter-guide",
        title: "Crypto payments starter guide",
        kind: "download",
        price: "12 USD",
        duration: "",
        quantity: None,
        description: "A 60-page guide to wallets, networks, fees and confirmations. PDF and EPUB.",
        photos: &["guide-1", "guide-2", "guide-3"],
        delivery: "Download: https://example.com/guide (sample)",
        ask: "",
    },
    Sample {
        sku: "sticker-pack",
        title: "Sticker pack",
        kind: "goods",
        price: "3 TOKEN",
        duration: "",
        quantity: Some(200.0),
        description: "Twelve vinyl stickers, posted anywhere.",
        photos: &["stickers-1", "stickers-2"],
        delivery: "Thank you! Your stickers are posted within two days.",
        ask: "Name and postal address\nNote for us (optional)",
    },
    Sample {
        sku: "consulting-hour",
        title: "One-hour call",
        kind: "service",
        price: "150 USD",
        duration: "",
        quantity: Some(10.0),
        description: "A video call about payments, wallets or your product.",
        photos: &["call-1"],
        delivery: "Pick a time: https://example.com/book (sample)",
        ask: "What would you like to talk about?",
    },
    Sample {
        sku: "meetup-ticket",
        title: "Meetup ticket",
        kind: "ticket",
        price: "20 USD",
        duration: "",
        quantity: Some(80.0),
        description: "Entry to the monthly meetup, drinks included.",
        photos: &["meetup-1", "meetup-2"],
        delivery: "Show this order at the door (sample).",
        ask: "Name on the ticket",
    },
    Sample {
        sku: "sponsor-slot",
        title: "Sponsor slot",
        kind: "slot",
        price: "50 USD",
        duration: "1 month",
        quantity: Some(1.0),
        description: "Your logo and link at the top of our website for a month. One sponsor at a time: renew before it ends to keep the place.",
        photos: &["sponsor-1"],
        delivery: "Send your logo to sponsors@example.com (sample)",
        ask: "Link to your site",
    },
    Sample {
        sku: "early-poster",
        title: "Poster, first edition",
        kind: "goods",
        price: "25 USD",
        duration: "",
        quantity: Some(0.0),
        description: "Sold out: its Stock is 0. Add to it to sell more.",
        photos: &["poster-1"],
        delivery: "Thank you! Your poster is on its way (sample).",
        ask: "Name and postal address",
    },
    Sample {
        sku: "support",
        title: "Support the project",
        kind: "donation",
        price: "5 USD\n5 TOKEN",
        duration: "",
        quantity: None,
        description: "A thank-you that keeps the work going.",
        photos: &[],
        delivery: "Thank you for your support!",
        ask: "",
    },
];
fn photo(seed: &str, size: &str) -> String {
    format!("https://picsum.photos/seed/payroof-{seed}/{size}.jpg")
}
/// A new Products tab with the samples. `symbol` is a token the payment server offers, for
/// the ones priced in a token. Without one (a store made before its payment server is
/// known), those are priced in dollars only, which every token with a USD rate can pay.
pub fn products_template(symbol: Option<&str>) -> Vec<Vec<Cell>> {
    let mut rows = vec![header(&PRODUCTS)];
    for s in &SAMPLES {
        let ends = Access::parse(s.duration)
            .ok()
            .flatten()
            .is_some_and(|a| a.is_period());
        let images: Vec<String> = s.photos.iter().map(|p| photo(p, "800/600")).collect();
        let quantity = s.quantity.map_or(Cell::Empty, Cell::Number);
        rows.push(row_of(
            &PRODUCTS,
            &[
                ("SKU", text(s.sku)),
                ("Show", Cell::Check(true)),
                ("Title", text(s.title)),
                ("Type", text(s.kind)),
                ("Price", text(sample_price(s.price, symbol))),
                ("Duration", text(s.duration)),
                (if ends { "Seats" } else { "Stock" }, quantity),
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
/// The cell the Tokens tab's rate formulas read, with its column: CoinGecko's prices for
/// every ID in the CoinGecko column. `first` is the tab's first row as read: the cell is
/// where its answer (or its error) shows, since columns move, and in a new tab right of
/// Stor's own.
pub fn rates_source(first: &[String]) -> (usize, Vec<Vec<Cell>>) {
    let column = first
        .iter()
        .position(|cell| cell.starts_with('{') || cell.starts_with('#'))
        .unwrap_or(RATES_COLUMN);
    let ids = first
        .iter()
        .position(|name| name.trim().eq_ignore_ascii_case("CoinGecko"))
        .unwrap_or_else(|| TOKENS.place("CoinGecko"));
    let ids = letter(ids);
    (
        column,
        vec![vec![Cell::Formula(format!(
            "=IMPORTDATA(\"https://api.coingecko.com/api/v3/simple/price?vs_currencies=usd&include_last_updated_at=true&ids=\"&TEXTJOIN(\",\",TRUE,UNIQUE({ids}2:{ids})))"
        ))]],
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
/// What each tab is for, as the Store tab explains it.
const GUIDE: [(&str, &str, &str); 9] = [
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
            "The front page. shop: a grid of products. plans: a few side by side. feed: your posts. auto picks by what you have.",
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
pub const SAMPLE_TABLES: [&str; 8] = [
    "Store", "Products", "Posts", "Payments", "Orders", "Access", "Tokens", "Codes",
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
    for row in render(rows) {
        out.write_record(&row)?;
    }
    Ok(String::from_utf8(out.into_inner()?)?)
}
