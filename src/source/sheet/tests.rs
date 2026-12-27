use super::*;
fn tab(rows: &[Vec<&str>]) -> Tab {
    Tab {
        id: 1,
        title: "Any".into(),
        rows: rows
            .iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect(),
    }
}
/// A tab of `role` with rows given as `(column, cell)` pairs.
fn table(role: &'static Role, rows: &[&[(&str, &str)]]) -> Tab {
    let mut all = vec![role.names()];
    all.extend(rows.iter().map(|cells| {
        role.columns
            .iter()
            .map(|c| {
                cells
                    .iter()
                    .find(|(name, _)| *name == c.name)
                    .map_or("", |(_, cell)| cell)
            })
            .collect()
    }));
    tab(&all)
}
fn wrong(tab: &Tab) -> String {
    products(tab)
        .unwrap()
        .wrong
        .first()
        .map(ToString::to_string)
        .unwrap_or_default()
}
const ID: &str = "1AbCdEfGhIjKlMnOpQrStUvWxYz_-0123";

#[test]
fn roles_and_columns_are_found_by_name_wherever_they_are() {
    let tabs = [
        tab(&[]),
        // Moved, in another case, with a column of the merchant's own between.
        tab(&[
            vec![
                "Delivery",
                "my notes",
                "price",
                "SKU",
                "TITLE",
                "Show",
                "Type",
                "Duration",
                "Stock",
                "Seats",
                "Description",
                "Images",
                "Ask",
                "From",
                "Until",
            ],
            vec!["code", "x", "5 USDC", "a", "A", "TRUE"],
        ]),
        tab(&[vec!["Setting", "Value"], vec!["Title", "Mine"]]),
        tab(&[vec!["Setting", "Value"], vec!["URL", "x"], vec!["KEY", "y"]]),
        tab(&[vec!["anything"]]),
    ];
    let layout = classify(&tabs).unwrap();
    assert_eq!(
        (
            layout.products,
            layout.store,
            layout.payments,
            layout.orders
        ),
        (Some(1), Some(2), Some(3), None)
    );
    assert_eq!(layout.empty, vec![0]);
    assert!(!wants_content(&tabs, layout.products));
    let read = products(&tabs[1]).unwrap();
    assert!(read.wrong.is_empty());
    assert_eq!(
        (read.rows[0].sku.as_str(), read.rows[0].delivery.as_str()),
        ("a", "code")
    );
    let twice = [tabs[1].clone(), tabs[1].clone()];
    assert!(
        classify(&twice)
            .unwrap_err()
            .to_string()
            .contains("two tabs look like Products")
    );
}
#[test]
fn a_missing_column_is_an_error_never_an_empty_one() {
    // Without Access, every paid post would read as free.
    let mut posts_tab = table(
        &POSTS,
        &[&[("Publish", "2026-01-01"), ("Body", "x"), ("Access", "pro")]],
    );
    posts_tab.rows[0][POSTS.place("Access")] = "Acess".into();
    let error = posts(&posts_tab).err().unwrap().to_string();
    assert_eq!(error, "Posts: no Access column. Put its name back in row 1");
    // What only Stor writes may go.
    let mut products_tab = table(&PRODUCTS, &[]);
    products_tab.rows[0][PRODUCTS.place("Left")] = String::new();
    assert!(products(&products_tab).is_ok());
    products_tab.rows[0].push("stock".into());
    assert!(
        products(&products_tab)
            .err()
            .unwrap()
            .to_string()
            .contains("two columns are named Stock")
    );
}
#[test]
fn a_product_row_reads_whole() {
    let read = products(&table(
        &PRODUCTS,
        &[
            &[
                ("SKU", "a-1"),
                ("Show", "true"),
                ("Title", "A"),
                ("Price", "5 USDC, 0.01 ETH"),
                ("Duration", "1 month"),
                ("Seats", "3"),
                ("From", "2026-01-01"),
                ("Until", "46054.5"),
                ("Ask", "Name\nNote (optional)"),
                ("Images", "https://x.example/a.png"),
                ("Delivery", "code"),
            ],
            // Unticked checkboxes are nothing.
            &[("Show", "FALSE")],
            &[
                ("SKU", "b"),
                ("Show", "TRUE"),
                ("Title", "B"),
                ("Price", "5 USD"),
            ],
        ],
    ))
    .unwrap();
    assert!(read.wrong.is_empty(), "{:?}", read.wrong);
    let [a, b] = read.rows.as_slice() else {
        panic!("two products")
    };
    assert_eq!((a.quantity, a.prices.len(), a.at), (Some(3), 2, 1));
    assert_eq!(a.kind, Kind::Subscription);
    assert_eq!(a.images, ["https://x.example/a.png"]);
    assert_eq!(
        (a.from, a.until),
        (Some(1_767_225_600), Some(1_769_947_200))
    );
    assert_eq!(
        a.questions.iter().map(|q| q.required).collect::<Vec<_>>(),
        [true, false]
    );
    // Empty means no limit, and no access.
    assert_eq!((b.quantity, b.access, b.kind), (None, None, Kind::Goods));
}
#[test]
fn a_hidden_product_is_not_checked() {
    let read = products(&table(
        &PRODUCTS,
        &[&[
            ("SKU", "later"),
            ("Price", "??"),
            ("Type", "subscription"),
            ("Duration", "1 month"),
        ]],
    ))
    .unwrap();
    assert!(read.wrong.is_empty());
    assert!(!read.rows[0].shown && read.rows[0].kind == Kind::Subscription);
}
#[test]
fn every_wrong_product_names_its_row() {
    let good = [
        ("SKU", "a"),
        ("Show", "TRUE"),
        ("Title", "A"),
        ("Price", "5 USDC"),
    ];
    let with = |name: &'static str, cell: &'static str| {
        let mut cells: Vec<(&str, &str)> = good.iter().copied().filter(|c| c.0 != name).collect();
        cells.push((name, cell));
        wrong(&table(&PRODUCTS, &[&cells]))
    };
    for (column, cell, expected) in [
        ("SKU", "a b", "SKU must be"),
        ("SKU", "members", "can't be a SKU"),
        ("SKU", "ord_1", "can't be a SKU"),
        ("Show", "yes", "Show must be ticked or not"),
        ("Title", "", "add a Title"),
        ("Type", "thing", "Type must be one of goods, download"),
        ("Type", "slot", "a slot needs a Duration that ends"),
        ("Price", "", "add a price"),
        ("Price", "5", "amount and unit"),
        (
            "Duration",
            "monthly",
            "write Duration as lifetime or a period",
        ),
        ("Stock", "many", "Stock must be a whole number"),
        ("Stock", "1.5", "Stock must be a whole number"),
        ("Seats", "3", "Seats is only for a Duration that ends"),
        ("From", "soon", "From must be a date"),
        ("Images", "ftp://x", "Images: "),
    ] {
        let error = with(column, cell);
        assert!(
            error.starts_with("Products row 2: ") && error.contains(expected),
            "{column} {cell:?}: {error}"
        );
    }
    let both = table(
        &PRODUCTS,
        &[&[
            ("SKU", "a"),
            ("Show", "TRUE"),
            ("Title", "A"),
            ("Price", "5 USDC"),
            ("Duration", "1 month"),
            ("Stock", "3"),
        ]],
    );
    assert!(wrong(&both).contains("in Seats and leave Stock empty"));
    // Every wrong row is found, not only the first.
    let many = table(
        &PRODUCTS,
        &[&good, &good, &[("Show", "TRUE"), ("SKU", "b")]],
    );
    let read = products(&many).unwrap();
    assert_eq!(read.rows.len(), 1);
    assert_eq!(
        read.wrong
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [
            "Products row 3: SKU a is already in row 2",
            "Products row 4: add a Title"
        ]
    );
}
#[test]
fn a_post_is_free_or_opened_by_what_it_lists_and_its_price() {
    let drive = format!("https://drive.google.com/file/d/{ID}/view");
    let media = format!("{drive}\nhttps://a.example/b.mp4");
    let read = posts(&table(
        &POSTS,
        &[
            &[
                ("ID", "news"),
                ("Publish", "2026-01-01"),
                ("Body", "Hi"),
                ("Access", "Free"),
            ],
            &[
                ("Publish", "46054"),
                ("Title", "Deep dive"),
                ("Access", "Members, pro pro"),
                ("Price", "3 USD"),
                ("Media", &media),
                ("Layout", "Slider"),
            ],
            // A draft is not checked.
            &[("Title", "Later"), ("Price", "?")],
        ],
    ))
    .unwrap();
    assert!(read.wrong.is_empty(), "{:?}", read.wrong);
    let [news, dive] = read.rows.as_slice() else {
        panic!("two posts")
    };
    assert!(news.requires.is_empty() && news.prices.is_empty());
    assert_eq!((dive.id.as_str(), dive.at), ("", 2));
    assert_eq!(dive.requires, ["members", "pro"]);
    assert_eq!(dive.prices.len(), 1);
    assert_eq!(dive.layout, Display::Slider);
    assert_eq!(
        dive.media,
        [format!("drive:{ID}"), "https://a.example/b.mp4".into()]
    );
}
#[test]
fn every_wrong_post_names_its_row() {
    let good = [("ID", "a"), ("Publish", "2026-01-01"), ("Title", "A")];
    for (column, cell, expected) in [
        ("ID", "a b", "ID must be"),
        ("ID", "free", "ID must be"),
        ("Publish", "soon", "Publish must be a date"),
        ("Title", "", "add a Title, Body or Media"),
        ("Access", "free, pro", "either free or a list"),
        ("Access", "pro/plan", "Access takes"),
        ("Price", "3", "amount and unit"),
        ("Media", "ftp://x", "Media: "),
        ("Layout", "carousel", "Layout must be one of auto, grid"),
    ] {
        let mut cells: Vec<(&str, &str)> = good.iter().copied().filter(|c| c.0 != column).collect();
        cells.push((column, cell));
        let read = posts(&table(&POSTS, &[&cells])).unwrap();
        let error = read.wrong[0].to_string();
        assert!(
            error.starts_with("Posts row 2: ") && error.contains(expected),
            "{column} {cell:?}: {error}"
        );
    }
    let paid = table(
        &POSTS,
        &[&[
            ("Publish", "2026-01-01"),
            ("Title", "A"),
            ("Access", "free"),
            ("Price", "3 USD"),
        ]],
    );
    assert!(posts(&paid).unwrap().wrong[0].text.contains("is not free"));
}
#[test]
fn the_store_tab_sets_the_presentation() {
    let rows = |layout: &'static str| {
        tab(&[
            vec!["Setting", "Value", "Notes"],
            vec!["STATUS", "Live"],
            vec!["Title", "Shop"],
            vec!["Website", ""],
            vec!["Layout", layout],
            vec!["Style", "Dark .store { --store-accent: red; }"],
        ])
    };
    let read = store(&rows("Feed"), Metadata::new("x")).unwrap();
    assert_eq!(
        (read.title.as_str(), read.theme.as_str(), read.website),
        ("Shop", "dark", None)
    );
    assert_eq!(read.style, ".store { --store-accent: red; }");
    assert_eq!(read.layout, catalog::Front::Feed);
    assert_eq!(
        store(&rows("wide"), Metadata::new("x"))
            .unwrap_err()
            .to_string(),
        "Store row 5: Layout must be one of auto, shop, plans, feed"
    );
    assert_eq!(status_place(&rows("")), Some((1, 1)));
    let odd = tab(&[vec!["Setting", "Value"], vec!["Titel", "x"]]);
    assert!(store(&odd, Metadata::new("x")).is_err());
    // What Stor writes back reads as the same.
    let again = Tab {
        id: 1,
        title: String::new(),
        rows: render(&store_template(
            &store(&rows("Feed"), Metadata::new("x")).unwrap(),
        )),
    };
    let twice = store(&again, Metadata::new("y")).unwrap();
    assert_eq!((twice.title, twice.theme), ("Shop".into(), "dark".into()));
}
#[test]
fn payments_are_read_with_the_cells_of_events() {
    let read = payments(&tab(&[
        vec!["Setting", "mine", "Value"],
        vec!["URL", "", "https://api.example"],
        vec!["KEY", "", "k"],
        vec!["EVENTS", "", "https://x.example"],
    ]))
    .unwrap();
    assert_eq!(read.server.unwrap().0, "https://api.example");
    assert_eq!(
        (read.events.url_at, read.events.secret_at),
        (Some((3, 2)), None)
    );
    let bad = tab(&[
        vec!["Setting", "Value"],
        vec!["URL", "x"],
        vec!["What", "y"],
    ]);
    assert!(payments(&bad).is_err());
}
#[test]
fn tokens_keep_a_missing_rate_out_of_dollar_prices_only() {
    let read = tokens(&table(
        &TOKENS,
        &[
            &[
                ("Token", "USDC"),
                (
                    "Asset",
                    "eip155:1/erc20:0x0000000000000000000000000000000000000001",
                ),
                ("USD rate", "1"),
            ],
            &[
                ("Token", "ETH"),
                ("Asset", "eip155:1/slip44:60"),
                ("CoinGecko", "ethereum"),
                ("USD rate", "#N/A"),
                ("Rate time", "1760000000"),
            ],
        ],
    ))
    .unwrap();
    assert_eq!(
        (read[0].rate, read[0].fetched, read[0].updated),
        (Some(1.0), false, None)
    );
    assert_eq!(
        (read[1].rate, read[1].fetched, read[1].updated),
        (None, true, Some(1_760_000_000))
    );
    let twice = table(
        &TOKENS,
        &[
            &[("Token", "ETH"), ("Asset", "eip155:1/slip44:60")],
            &[("Token", "ETH"), ("Asset", "eip155:1/slip44:60")],
        ],
    );
    assert!(
        tokens(&twice)
            .err()
            .unwrap()
            .to_string()
            .starts_with("Tokens row 3: ")
    );
    assert!(tokens_empty(&table(&TOKENS, &[])));
}
#[test]
fn rates_are_fetched_where_the_answer_shows() {
    let first = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    assert_eq!(rates_source(&[]).0, RATES_COLUMN);
    let (column, cells) = rates_source(&first(&[
        "Token",
        "CoinGecko",
        "",
        "{\"ethereum\":{\"usd\":1",
    ]));
    assert_eq!(column, 3);
    assert!(matches!(&cells[0][0], Cell::Formula(f) if f.contains("UNIQUE(B2:B)")));
}
#[test]
fn access_rows_grant_unless_revoked() {
    let key = "key_abcdefghijklmnop";
    let grants = access(&table(
        &ACCESS,
        &[
            &[
                ("Key", key),
                ("SKU", "pro"),
                ("From", "2026-01-01"),
                ("Until", "2026-02-01"),
                ("Revoked", "FALSE"),
                ("Order", "ord_1"),
            ],
            &[("Key", key), ("SKU", "pro"), ("Revoked", "TRUE")],
            &[("Key", key), ("SKU", "gift")],
        ],
    ))
    .unwrap();
    assert_eq!(grants.len(), 2);
    assert_eq!(
        (grants[0].starts_at, grants[0].ends_at),
        (1_767_225_600, Some(1_769_904_000))
    );
    assert_eq!((grants[1].starts_at, grants[1].ends_at), (0, None));
    for (cells, expected) in [
        (vec![("Key", "short"), ("SKU", "a")], "Key must be"),
        (vec![("Key", key), ("SKU", "")], "SKU must be"),
        (
            vec![("Key", key), ("SKU", "a"), ("Until", "never")],
            "Until must be a date",
        ),
        (
            vec![("Key", key), ("SKU", "a"), ("Revoked", "maybe")],
            "ticked or not",
        ),
    ] {
        let error = access(&table(&ACCESS, &[&cells])).unwrap_err().to_string();
        assert!(
            error.starts_with("Access row 2: ") && error.contains(expected),
            "{error}"
        );
    }
}
#[test]
fn codes_are_unique_and_keep_their_order() {
    let read = codes(&table(
        &CODES,
        &[
            &[("Code", "K-1"), ("SKU", "app")],
            &[("Code", "K-2"), ("SKU", "app"), ("Order", "ord_1")],
        ],
    ))
    .unwrap();
    assert_eq!(
        (read[0].order.as_str(), read[1].order.as_str(), read[1].at),
        ("", "ord_1", 2)
    );
    let twice = table(
        &CODES,
        &[
            &[("Code", "K"), ("SKU", "a")],
            &[("Code", "K"), ("SKU", "a")],
        ],
    );
    assert_eq!(
        codes(&twice).err().unwrap().to_string(),
        "Codes row 3: this code is already in row 2"
    );
}
#[test]
fn dates_are_serial_numbers_or_iso_text() {
    assert_eq!(date("").unwrap(), None);
    assert_eq!(date("46023").unwrap(), Some(1_767_225_600));
    for cell in ["2026-01-01", "2026-01-01 00:00", "2026-01-01T00:00:00Z"] {
        assert_eq!(date(cell).unwrap(), Some(1_767_225_600), "{cell}");
    }
    assert!(date("tomorrow").is_err() && date("0").is_err());
}
#[test]
fn rows_are_arranged_by_the_tabs_own_header() {
    let first: Vec<String> = ["Mine", "sku", "Key"].map(String::from).to_vec();
    let row = row_values();
    assert_eq!(
        arrange(&first, &ACCESS, row),
        [Cell::Empty, text("pro"), text("key_abcdefghijklmnop")]
    );
}
fn row_values() -> Vec<Cell> {
    access_row(
        &Grant {
            key: Zeroizing::new("key_abcdefghijklmnop".into()),
            sku: "pro".into(),
            starts_at: 0,
            ends_at: None,
            order: String::new(),
        },
        "Pro",
    )
}
/// What Stor writes in a new source is read back without a word to fix, whatever tokens
/// the payment server has.
#[test]
fn the_templates_read_back() {
    let read = |rows: &[Vec<Cell>]| Tab {
        id: 1,
        title: String::new(),
        rows: render(rows),
    };
    for symbol in [None, Some("USDC")] {
        let tab = read(&products_template(symbol));
        let products = products(&tab).unwrap();
        assert!(products.wrong.is_empty(), "{:?}", products.wrong);
        // One product of each Type at least.
        for name in Kind::NAMES {
            assert!(
                products.rows.iter().any(|p| p.kind.name() == name),
                "{name}"
            );
        }
        if symbol.is_none() {
            assert!(
                products
                    .rows
                    .iter()
                    .flat_map(|p| &p.prices)
                    .all(|p| p.unit == "USD")
            );
        }
    }
    for members in [true, false] {
        let posts = posts(&read(&posts_template(1_767_225_600, members))).unwrap();
        assert!(posts.wrong.is_empty(), "{:?}", posts.wrong);
        assert_eq!(posts.rows.len(), if members { 4 } else { 3 });
        assert_eq!(posts.rows.iter().any(|p| p.requires == [MEMBERS]), members);
    }
    // Each tab a merchant can download plays its role.
    let tabs: Vec<Tab> = SAMPLE_TABLES
        .iter()
        .map(|name| read(&sample_table(name).unwrap()))
        .collect();
    let layout = classify(&tabs).unwrap();
    for found in [
        layout.store,
        layout.products,
        layout.posts,
        layout.payments,
        layout.orders,
        layout.access,
        layout.tokens,
        layout.codes,
    ] {
        assert!(found.is_some(), "{layout:?}");
    }
    assert!(
        csv(&products_template(None))
            .unwrap()
            .starts_with("SKU,Show,Title")
    );
}
#[test]
fn columns_have_letters() {
    assert_eq!(
        [0, 25, 26, 51, 52].map(letter),
        ["A", "Z", "AA", "AZ", "BA"]
    );
}
