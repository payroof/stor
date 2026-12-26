//! What Stor writes: the starting content of a new source's tabs, and the rows it appends.
use super::*;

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
                "Where payments are made: the address of your Payroof server. Payroof Wallet → Project → Stores → Connect store gives it.",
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
                "Optional. An HTTPS address of your own that Stor tells when an order is paid, paid late, needs your review or got a payment to refund (signed JSON).",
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
