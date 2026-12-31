use super::*;
fn tab(rows: &[Vec<&str>]) -> Tab {
    Tab::of(
        1,
        rows.iter()
            .map(|r| r.iter().map(|c| c.to_string()).collect())
            .collect(),
    )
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
                "Map",
                "Date",
                "Details",
                "Description",
                "Images",
                "Ask",
                "From",
                "Until",
                "Address",
                "Section",
                "Hours",
                "Goal",
                "Tags",
                "Files",
                "Slug",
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
    let ([plain], [other]) = (a.offers.as_slice(), b.offers.as_slice()) else {
        panic!("sold one way each")
    };
    assert_eq!(
        (
            plain.name.as_str(),
            plain.quantity,
            plain.prices.len(),
            a.at
        ),
        ("", Some(3), 2, 1)
    );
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
    assert_eq!(
        (other.quantity, other.access, b.kind),
        (None, None, Kind::Goods)
    );
    assert!(b.own_addresses.is_none() && b.map.is_none() && b.details.is_empty());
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
        ("Type", "thing", "Type must be one of goods, software"),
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
    let rows = |home: &'static str| {
        tab(&[
            vec!["Setting", "Value", "Notes"],
            vec!["STATUS", "Live"],
            vec!["Title", "Shop"],
            vec!["Website", ""],
            vec!["Home", home],
            vec!["Style", "Dark .store { --store-accent: red; }"],
        ])
    };
    let read = store(&rows("/Blog"), Metadata::new("x")).unwrap();
    assert_eq!(
        (read.title.as_str(), read.theme.as_str(), read.website),
        ("Shop", "dark", None)
    );
    assert_eq!(read.style, ".store { --store-accent: red; }");
    assert_eq!(read.home, "blog");
    assert_eq!(status_place(&rows("")), Some((1, 1)));
    let odd = tab(&[vec!["Setting", "Value"], vec!["Titel", "x"]]);
    assert!(store(&odd, Metadata::new("x")).is_err());
    // What Stor writes back reads as the same.
    let again = Tab::of(
        1,
        render(&store_template(
            &store(&rows("/Blog"), Metadata::new("x")).unwrap(),
        )),
    );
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
                ("Rate time", "46023"),
            ],
        ],
    ))
    .unwrap();
    assert_eq!(
        (read[0].rate, read[0].coin.as_str(), read[0].updated),
        (Some(1.0), "", None)
    );
    assert_eq!(
        (read[1].rate, read[1].coin.as_str(), read[1].updated),
        (None, "ethereum", Some(1_767_225_600))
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
/// The samples' pictures and recordings are files of the documentation site.
#[test]
fn every_sample_file_is_published() {
    let published = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/public/demo");
    let base = concat!(env!("CARGO_PKG_HOMEPAGE"), "demo/");
    let mut found = 0;
    for rows in [
        products_template(None, true),
        posts_template(crate::time::now(), true, true),
    ] {
        for cell in render(&rows).into_iter().flatten() {
            for name in cell.lines().filter_map(|line| line.strip_prefix(base)) {
                assert!(published.join(name).is_file(), "{name}");
                found += 1;
            }
        }
    }
    assert!(found > 50);
}
#[test]
fn sections_have_an_address_a_view_and_an_icon() {
    let read = |cells: &[(&str, &str)]| sections(&table(&SECTIONS, &[cells])).unwrap();
    let good = read(&[
        ("Section", "Photos"),
        ("Show", "TRUE"),
        ("Title", "Our photos"),
        ("View", "gallery"),
    ]);
    let section = &good.rows[0].section;
    assert_eq!(
        (
            section.slug.as_str(),
            section.view,
            section.icon.as_str(),
            section.shown
        ),
        ("photos", View::Gallery, "image", true)
    );
    for (cells, expected) in [
        (
            vec![("Section", "a b"), ("Title", "A"), ("View", "grid")],
            "Section must be",
        ),
        (
            vec![("Section", "a"), ("Title", "A")],
            "View must be one of grid",
        ),
        (vec![("Section", "a"), ("View", "grid")], "add a Title"),
        (
            vec![
                ("Section", "a"),
                ("Title", "A"),
                ("View", "grid"),
                ("Icon", "x"),
            ],
            "Icon must be one of",
        ),
    ] {
        let error = read(&cells).wrong[0].to_string();
        assert!(
            error.starts_with("Sections row 2: ") && error.contains(expected),
            "{error}"
        );
    }
    let twice = table(
        &SECTIONS,
        &[
            &[("Section", "a"), ("Title", "A"), ("View", "grid")],
            &[("Section", "A"), ("Title", "B"), ("View", "list")],
        ],
    );
    assert_eq!(
        sections(&twice).unwrap().wrong[0].to_string(),
        "Sections row 3: Section a is already in row 2"
    );
}
#[test]
fn a_product_says_its_sections_tags_files_hours_and_goal() {
    let read = |cells: &[(&str, &str)]| {
        let mut all = vec![("SKU", "a"), ("Show", "TRUE"), ("Title", "A")];
        all.extend(cells);
        products(&table(&PRODUCTS, &[&all])).unwrap()
    };
    let booking = read(&[
        ("Type", "booking"),
        ("Section", "Rooms, blog rooms"),
        ("Tags", "Nature, Wide,\nnature"),
        ("Price", "20 USD"),
        ("Stock", "2"),
        ("Hours", "Daily: 10:00-12:00"),
        ("Files", "https://x.example/a.zip"),
    ]);
    let row = &booking.rows[0];
    assert_eq!(row.sections, ["rooms", "blog"]);
    assert_eq!(row.tags, ["Nature", "Wide"]);
    assert_eq!(row.slug, "a");
    let named = read(&[("Price", "5 USD"), ("Slug", "The-one")]);
    assert_eq!(named.rows[0].slug, "The-one");
    assert_eq!(row.files, ["https://x.example/a.zip"]);
    assert!(row.hours.is_some() && row.offers[0].quantity == Some(2));
    let campaign = read(&[
        ("Type", "campaign"),
        ("Price", "Small: 5 USD\nBig: 50 usd"),
        ("Goal", "500 USD"),
    ]);
    assert_eq!(campaign.rows[0].goal.as_ref().unwrap().amount, "500");
    for (cells, expected) in [
        (
            vec![("Type", "booking"), ("Price", "5 USD")],
            "a booking needs Hours",
        ),
        (
            vec![
                ("Price", "A: 5 USD\nB: 6 USD"),
                ("Hours", "Daily: 10:00-12:00"),
            ],
            "with Hours, write one Price",
        ),
        (
            vec![("Price", "5 USD"), ("Goal", "5 USD")],
            "Goal is only for a campaign",
        ),
        (
            vec![("Type", "campaign"), ("Price", "5 USD")],
            "needs a Goal",
        ),
        (
            vec![
                ("Type", "campaign"),
                ("Price", "5 USDC"),
                ("Goal", "50 USD"),
            ],
            "every price of the campaign must begin with one in USD",
        ),
        (vec![("Price", "5 USD"), ("Files", "nothing")], "Files: "),
        (vec![("Price", "5 USD"), ("Slug", "a/b")], "Slug must be"),
        (vec![("Price", "5 USD"), ("Slug", "..")], "Slug must be"),
        (
            vec![("Price", "5 USD"), ("Section", "a b c d e f")],
            "Section names more than 5",
        ),
    ] {
        let error = read(&cells).wrong[0].to_string();
        assert!(error.contains(expected), "{error}");
    }
}
/// The first of these products, read right, and what each of its offers is.
fn offers(cells: &[(&str, &str)]) -> Vec<(String, String, Option<i64>, Option<String>)> {
    let mut all = vec![("SKU", "a"), ("Show", "TRUE"), ("Title", "A")];
    all.extend(cells);
    let read = products(&table(&PRODUCTS, &[&all])).unwrap();
    assert!(read.wrong.is_empty(), "{:?}", read.wrong);
    read.rows[0]
        .offers
        .iter()
        .map(|o| {
            let prices: Vec<String> = o.prices.iter().map(Price::label).collect();
            (
                o.name.clone(),
                prices.join(" "),
                o.quantity,
                o.access.map(|a| a.to_string()),
            )
        })
        .collect()
}
#[test]
fn a_product_is_sold_in_as_many_ways_as_its_price_names() {
    let of = |name: &str, price: &str, quantity, access: Option<&str>| {
        (
            name.to_string(),
            price.to_string(),
            quantity,
            access.map(str::to_string),
        )
    };
    assert_eq!(
        offers(&[
            ("Price", "VIP: 50 USD, 0.02 ETH\nStandard: 20 USD"),
            ("Stock", "vip: 10")
        ]),
        [
            of("VIP", "$50 0.02 ETH", Some(10), None),
            of("Standard", "$20", None, None)
        ]
    );
    // One number is each one's, and a period may differ.
    assert_eq!(
        offers(&[
            ("Price", "Monthly: 10 USD\nYearly: 100 USD"),
            ("Duration", "Monthly: 1 month\nYearly: 1 year"),
            ("Seats", "5"),
            ("Type", "subscription"),
        ]),
        [
            of("Monthly", "$10", Some(5), Some("1 month")),
            of("Yearly", "$100", Some(5), Some("1 year"))
        ]
    );
    // A name may hold a colon.
    assert_eq!(offers(&[("Price", "10:00: 5 USD")])[0].0, "10:00");
    for (cells, expected) in [
        (
            vec![("Price", "VIP: 50 USD\n20 USD")],
            "write every line as a name",
        ),
        (
            vec![("Price", "VIP: 50 USD"), ("Stock", "Gold: 5")],
            "Gold is not a name in Price",
        ),
        (
            vec![
                ("Price", "A: 5 USD\nB: 6 USD"),
                ("Duration", "A: 1 month"),
                ("Type", "slot"),
            ],
            "a slot needs a Duration",
        ),
        (
            vec![("Price", "5 USD"), ("Map", "Hall"), ("Stock", "5")],
            "Leave Stock and Seats empty",
        ),
        (
            vec![("Price", "5 USD"), ("Details", "no colon")],
            "Details: write every line",
        ),
        (
            vec![("Price", "5 USD"), ("Address", "mine")],
            "Address must be product or order",
        ),
    ] {
        let mut all = vec![("SKU", "a"), ("Show", "TRUE"), ("Title", "A")];
        all.extend(cells);
        let error = wrong(&table(&PRODUCTS, &[&all]));
        assert!(error.contains(expected), "{error}");
    }
}
fn offer(name: &str, price: &str) -> Offer {
    Offer {
        name: name.into(),
        prices: catalog::prices(price).unwrap(),
        quantity: None,
        access: None,
    }
}
fn names(map: &Map) -> Vec<&str> {
    map.places.iter().map(|p| p.name.as_str()).collect()
}
#[test]
fn a_map_names_its_places_by_where_they_stand() {
    let tiers = [offer("VIP", "50 USD"), offer("Standard", "20 USD")];
    // Rows of seats: the row's letter and the seat's number, the aisle a gap.
    let hall = tab(&[
        vec![],
        vec!["", "", "STAGE"],
        vec!["", "A", "VIP", "vip", "", "VIP | Sofa | by the window"],
        vec!["", "B", "Standard", "25 USDC", "", "Standard"],
    ]);
    let read = map(&hall, &tiers, &["USD", "USDC"]).unwrap();
    assert_eq!(names(&read), ["A1", "A2", "Sofa", "B1", "B2", "B3"]);
    // A box before the seats takes no number of theirs.
    let boxed = tab(&[vec!["VIP | Box 1", "A", "VIP", "VIP"]]);
    let read_boxed = map(&boxed, &tiers, &["USD"]).unwrap();
    assert_eq!(names(&read_boxed), ["Box 1", "A1", "A2"]);
    assert_eq!(read.places[2].note, "by the window");
    assert_eq!(
        read.places[4].deal,
        Deal::Own(catalog::prices("25 USDC").unwrap())
    );
    // The empty margins are not drawn.
    assert_eq!((read.height, read.width), (3, 5));
    assert_eq!(read.labels[0].text, "STAGE");
    // A week: the hour and the day. An hour is no price, whatever it looks like.
    let week = tab(&[
        vec!["", "Mon", "Tue"],
        vec!["10 am", "*", ""],
        vec!["11 am", "*", "*"],
    ]);
    let read = map(&week, &[offer("", "5 USD")], &["USD"]).unwrap();
    assert_eq!(names(&read), ["10 am Mon", "11 am Mon", "11 am Tue"]);
    // A page: merged cells are one place, called what they say.
    let page = Tab {
        merges: vec![Area {
            row: 1,
            column: 0,
            height: 2,
            width: 4,
        }],
        ..tab(&[vec!["Menu"], vec!["Hero | 90 USD"], vec![], vec!["30 USD"]])
    };
    let read = map(&page, &[], &["USD"]).unwrap();
    assert_eq!(names(&read), ["Hero", "4-1"]);
    assert_eq!((read.places[0].area.width, read.width), (4, 4));
}
#[test]
fn a_map_that_sells_nothing_or_one_place_twice_says_so() {
    let tiers = [offer("VIP", "50 USD")];
    let error = |rows: &[Vec<&str>]| map(&tab(rows), &tiers, &["USD"]).unwrap_err().to_string();
    assert!(error(&[vec!["STAGE"]]).contains("a name from Price like VIP"));
    assert_eq!(
        error(&[vec!["VIP | Box", "VIP | box"]]),
        "cells A1 and B1 are both called box. Write a name beside the price: box left | 25 USD"
    );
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
/// the payment server has, and shows a store of every kind.
#[test]
fn the_templates_read_back() {
    let read = |rows: &[Vec<Cell>]| Tab::of(1, render(rows));
    let listed = sections(&read(&sections_template())).unwrap();
    assert!(listed.wrong.is_empty(), "{:?}", listed.wrong);
    let listed: Vec<Section> = listed.rows.into_iter().map(|r| r.section).collect();
    for name in View::NAMES {
        let view = View::parse(name).unwrap();
        assert!(listed.iter().any(|s| s.view == view && s.shown), "{name}");
    }
    let mut filled = std::collections::BTreeSet::new();
    for symbol in [None, Some("USDC")] {
        let tab = read(&products_template(symbol, true));
        let products = products(&tab).unwrap();
        assert!(products.wrong.is_empty(), "{:?}", products.wrong);
        // One product of each Type at least, all in sections that are there.
        for name in Kind::NAMES {
            assert!(
                products.rows.iter().any(|p| p.kind.name() == name),
                "{name}"
            );
        }
        for product in &products.rows {
            assert!(!product.sections.is_empty(), "{}", product.sku);
            filled.extend(sections::place(&product.sections, product.kind, &listed, true).unwrap());
            if let Some(hours) = &product.hours {
                assert!(!hours.times(crate::time::now()).unwrap().is_empty());
            }
        }
        // Every map a sample names is drawn, and each of its places reads.
        for product in products.rows.iter().filter(|p| p.map.is_some()) {
            let sample = SAMPLE_MAPS
                .iter()
                .find(|m| Some(m.title) == product.map.as_deref())
                .unwrap();
            let drawn = Tab {
                merges: sample.merges(),
                ..read(&sample.cells())
            };
            let read = map(&drawn, &product.offers, &["USD"]).unwrap();
            let found = read.places.len() + read.stands.len();
            assert_eq!(found, sample.places().len(), "{}", sample.title);
        }
        if symbol.is_none() {
            assert!(
                products
                    .rows
                    .iter()
                    .flat_map(|p| &p.offers)
                    .flat_map(|o| &o.prices)
                    .all(|p| p.unit == "USD")
            );
        }
    }
    let now = 1_767_225_600;
    let all = posts(&read(&posts_template(now, true, true))).unwrap();
    assert!(all.wrong.is_empty(), "{:?}", all.wrong);
    for post in &all.rows {
        filled.extend(sections::place(&post.sections, Kind::Post, &listed, true).unwrap());
    }
    // No sample section is empty.
    assert_eq!(filled.len(), listed.len());
    // Beside a merchant's own products and sections, only what names neither.
    for members in [true, false] {
        let posts = posts(&read(&posts_template(now, members, false))).unwrap();
        assert!(posts.wrong.is_empty(), "{:?}", posts.wrong);
        assert_eq!(posts.rows.len(), if members { 4 } else { 3 });
        assert_eq!(posts.rows.iter().any(|p| p.requires == [MEMBERS]), members);
        assert!(posts.rows.iter().all(|p| p.sections.is_empty()));
    }
    let alone = read(&products_template(None, false));
    assert!(
        products(&alone)
            .unwrap()
            .rows
            .iter()
            .all(|p| p.sections.is_empty())
    );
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
        layout.sections,
        layout.payments,
        layout.orders,
        layout.access,
        layout.tokens,
        layout.codes,
    ] {
        assert!(found.is_some(), "{layout:?}");
    }
    assert!(
        csv(&products_template(None, true))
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
