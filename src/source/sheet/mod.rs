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
mod read;
mod template;
pub use read::*;
pub use template::*;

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
