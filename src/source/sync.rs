//! Taking a source in: what each tab says goes live when it reads well, and what Stor has to
//! say goes back beside it. Each tab stands on its own: one that can't be read keeps its
//! last good reading live, whatever the others say. What is wrong is told twice, first on
//! the Store tab's STATUS and in full on each row's own Status.
use super::{
    Change, Failure, File, Oversold, Plan, Source, access, codes, failure, files, posts,
    sheet::{self, By, Cell, Deal, POSTS, PRODUCTS, Problem, Reading, Role, SECTIONS, Tab},
};
use crate::{
    App,
    commerce::{
        catalog::{self, Choice, Kind, Metadata, Price, Product, Tier, Timed, Token},
        posts::{MEMBERS, ORDER_PREFIX, Post, Summary, make_id},
        seats,
        sections::{self, Section},
    },
    media::{self, Reference},
    payroof::client,
    rates::{self, Rate},
    stores::StoreId,
    time::now,
};
use serde_json::json;
use sqlx::Row;
use std::collections::{BTreeMap, BTreeSet};

/// The oldest rate a dollar price is converted with.
const RATE_AGE: i64 = 2 * 60 * 60;

/// Every tab, the Access and Codes tabs read whole: they grow with every sale, so they are
/// read on in pages past what [`Source::read`] returns, up to [`sheet::ACCESS_ROWS`] and
/// [`sheet::CODES_ROWS`] rows.
async fn read(source: &dyn Source, id: &str) -> anyhow::Result<Vec<Tab>> {
    let mut tabs = source.read(id).await?;
    if let Ok(layout) = sheet::classify(&tabs) {
        for (found, cap) in [
            (layout.access, sheet::ACCESS_ROWS),
            (layout.codes, sheet::CODES_ROWS),
        ] {
            if let Some(i) = found {
                while tabs[i].rows.len() >= sheet::ROWS && tabs[i].rows.len() <= cap {
                    let start = tabs[i].rows.len();
                    let page = source.rows(id, tabs[i].id, start, sheet::PAGE).await?;
                    let last = page.len() < sheet::PAGE;
                    tabs[i].rows.extend(page);
                    if last {
                        break;
                    }
                }
            }
        }
    }
    Ok(tabs)
}

/// Reads a store's source, takes in what changed and writes back how it went. A source
/// that can't be read for `deactivate_after_days` ends the store for good.
pub async fn sync(app: &App, store: &StoreId) -> anyhow::Result<()> {
    let r = sqlx::query(
        "SELECT source_kind,source_id,metadata_json,status_text,failing_since,status_tab,
                status_row,status_column,orders_tab,access_tab FROM stores
         WHERE id=? AND status='active'",
    )
    .bind(&store.0)
    .fetch_one(&app.db)
    .await?;
    let source = app
        .source(r.get("source_kind"))
        .ok_or_else(|| anyhow::anyhow!("source kind unavailable"))?;
    let id: String = r.get("source_id");
    // When the read began: grants appended before it are in what it reads.
    let read_at = now();
    let tabs = match read(source, &id).await {
        Ok(tabs) => tabs,
        Err(error) => {
            let since: i64 = r.get::<Option<i64>, _>("failing_since").unwrap_or(read_at);
            let ended = *failure(&error) == Failure::Unreachable
                && read_at - since >= app.config.deactivate_after_days * 86400;
            sqlx::query(
                "UPDATE stores SET failing_since=?,status=CASE WHEN ? THEN 'inactive' ELSE status END
                 WHERE id=?",
            )
            .bind(since)
            .bind(ended)
            .bind(&store.0)
            .execute(&app.db)
            .await?;
            if ended {
                tracing::warn!(worker = "sync", "store deactivated: source unreachable");
                // Nothing more is sent for a store that ended.
                crate::events::disable(app, store).await?;
            }
            return Err(error);
        }
    };
    let metadata: Metadata = serde_json::from_str(r.get("metadata_json"))?;
    let known = Places {
        status: r
            .get::<Option<i64>, _>("status_tab")
            .zip(r.get::<Option<i64>, _>("status_row"))
            .zip(r.get::<Option<i64>, _>("status_column"))
            .map(|((tab, row), column)| (tab, (row as usize, column as usize))),
        orders: r.get("orders_tab"),
        access: r.get("access_tab"),
    };
    let (status, places) = match sheet::classify(&tabs) {
        Ok(layout) => {
            let sheet = Sheet {
                app,
                store,
                source,
                id: &id,
                tabs: &tabs,
                layout: &layout,
                read_at,
            };
            let status = sheet
                .refresh(metadata)
                .await
                .unwrap_or_else(|e| format!("Error: {e}"));
            (status, sheet.restore().await?)
        }
        // Tabs that can't be told apart get no new ones: Stor keeps writing where it did.
        Err(e) => (format!("Error: {e}"), known),
    };
    let mut written = r.get::<Option<String>, _>("status_text");
    if let Some((tab, (row, column))) = places.status {
        // What the merchant typed over it, or a new tab's first word, is written over too.
        let shown = tabs
            .iter()
            .find(|t| t.id == tab)
            .and_then(|t| t.rows.get(row)?.get(column))
            .map(String::as_str);
        if written.as_deref() != Some(status.as_str()) || shown != Some(status.as_str()) {
            let change = Change::Write {
                tab,
                row,
                column,
                rows: vec![vec![sheet::text(&status)]],
            };
            if source
                .apply(&id, std::slice::from_ref(&change))
                .await
                .is_ok()
            {
                written = Some(status);
            }
        }
    }
    sqlx::query(
        "UPDATE stores SET failing_since=NULL,status_tab=?,status_row=?,status_column=?,
                orders_tab=?,access_tab=?,status_text=?
         WHERE id=?",
    )
    .bind(places.status.map(|(tab, _)| tab))
    .bind(places.status.map(|(_, (row, _))| row as i64))
    .bind(places.status.map(|(_, (_, column))| column as i64))
    .bind(places.orders)
    .bind(places.access)
    .bind(written)
    .bind(&store.0)
    .execute(&app.db)
    .await?;
    Ok(())
}

/// Where Stor writes in a source: the Store tab's STATUS cell, and the Orders and Access
/// tabs.
struct Places {
    status: Option<(i64, sheet::Place)>,
    orders: Option<i64>,
    access: Option<i64>,
}

/// One read of a store's source.
struct Sheet<'a> {
    app: &'a App,
    store: &'a StoreId,
    source: &'a dyn Source,
    id: &'a str,
    tabs: &'a [Tab],
    layout: &'a sheet::Layout,
    /// When the read began.
    read_at: i64,
}
/// What the payment server and the Tokens tab give prices to be resolved with.
#[derive(Default)]
struct Money {
    tokens: Vec<Token>,
    /// Tokens whose rate isn't known now, and those CoinGecko doesn't list by their ID.
    waiting: Vec<String>,
    unlisted: Vec<String>,
    /// Products are paid to an address for each order, unless they say otherwise.
    own_addresses: bool,
}
/// How a product is sold.
#[derive(Default)]
struct Sold {
    tiers: Vec<Tier>,
    quantity: Option<i64>,
    choices: Vec<Choice>,
    blocks: Vec<seats::Block>,
    grid: Option<String>,
    timed: Option<Timed>,
}
/// What a sync found wrong, the most important first, and what it says on each row.
#[derive(Default)]
struct Report {
    wrong: Vec<String>,
}
impl Report {
    fn take<T>(&mut self, result: anyhow::Result<T>) -> Option<T> {
        result
            .map_err(|error| self.wrong.push(format!("Error: {error}")))
            .ok()
    }
}
/// A cell Stor writes beside a merchant's: the row's index, the column and the value.
type Mark = (usize, &'static str, Cell);

impl Sheet<'_> {
    fn tab(&self, found: Option<usize>, role: &Role) -> anyhow::Result<&Tab> {
        found.map(|i| &self.tabs[i]).ok_or_else(|| {
            anyhow::anyhow!(
                "no {} tab. Put the names back in its first row, or start it again from the samples at {}",
                role.title,
                self.app.config.origin
            )
        })
    }

    /// Brings Stor's own tabs back when they were deleted (Store with what it last said,
    /// Orders empty, Access with the grants Stor knows to be in it, so deleting the tab
    /// revokes nothing), and finds where Stor writes.
    async fn restore(&self) -> anyhow::Result<Places> {
        let layout = self.layout;
        let mut plan = Plan::new(self.tabs, layout);
        let mut found = Places {
            status: layout
                .store
                .and_then(|i| Some((self.tabs[i].id, sheet::status_place(&self.tabs[i])?))),
            orders: layout.orders.map(|i| self.tabs[i].id),
            access: layout.access.map(|i| self.tabs[i].id),
        };
        let mut new = Places {
            status: None,
            orders: None,
            access: None,
        };
        if layout.store.is_none() {
            let raw: String = sqlx::query_scalar("SELECT metadata_json FROM stores WHERE id=?")
                .bind(&self.store.0)
                .fetch_one(&self.app.db)
                .await?;
            let rows = sheet::store_template(&serde_json::from_str(&raw)?);
            let place = sheet::status_place(&Tab::of(0, sheet::render(&rows)));
            let tab = plan.fresh(&sheet::STORE, rows);
            new.status = place.map(|place| (tab, place));
        }
        if layout.access.is_none() {
            let rows = access::known(self.app, self.store).await?;
            new.access = Some(plan.add(&sheet::ACCESS, rows));
        }
        if layout.orders.is_none() {
            let orders = plan.add(&sheet::ORDERS, Vec::new());
            plan.stats(orders);
            new.orders = Some(orders);
        }
        if !plan.changes.is_empty() && self.source.apply(self.id, &plan.changes).await.is_ok() {
            found.status = found.status.or(new.status);
            found.orders = found.orders.or(new.orders);
            found.access = found.access.or(new.access);
        }
        Ok(found)
    }

    /// Takes in every tab. Returns the status to show.
    async fn refresh(&self, metadata: Metadata) -> anyhow::Result<String> {
        let mut report = Report::default();
        let layout = self.layout;
        let mut home = metadata.home.clone();
        // Access first: revoking it must not wait for the rest of the sheet to be right.
        if let Some(i) = layout.access
            && let Some(grants) = report.take(sheet::access(&self.tabs[i]).map_err(Into::into))
        {
            access::publish(self.app, self.store, &grants, self.read_at).await?;
        }
        if let Some(i) = layout.store
            && let Some(metadata) =
                report.take(sheet::store(&self.tabs[i], metadata).map_err(Into::into))
        {
            home = metadata.home.clone();
            sqlx::query("UPDATE stores SET metadata_json=? WHERE id=?")
                .bind(serde_json::to_string(&metadata)?)
                .bind(&self.store.0)
                .execute(&self.app.db)
                .await?;
        }
        let money = match self.money().await {
            Ok(Ok(money)) => Some(money),
            // Nothing is wrong, but nothing can be sold yet.
            Ok(Err(wait)) => {
                report.wrong.push(wait);
                None
            }
            Err(error) => {
                report.wrong.push(format!("Error: {error}"));
                None
            }
        };
        let ids = layout
            .posts
            .map(|i| &self.tabs[i])
            .map_or_else(BTreeSet::new, |tab| {
                sheet::find(&tab.rows, "ID").map_or_else(BTreeSet::new, |at| column(tab, at))
            });
        let mut listed = 0;
        let mut published = 0;
        if let Some(tab) = report.take(self.tab(layout.products, &PRODUCTS))
            && let Some(mut read) = report.take(sheet::products(tab).map_err(Into::into))
        {
            let skus =
                sheet::find(&tab.rows, "SKU").map_or_else(BTreeSet::new, |at| column(tab, at));
            // Posts and products share their names: a post with a price is sold by its ID.
            for row in read.rows.iter().filter(|p| ids.contains(&p.sku)) {
                read.wrong.push(PRODUCTS.wrong_at(
                    row.at,
                    format!("SKU {} is the ID of a post. Change one of them", row.sku),
                ));
            }
            let mut articles = layout
                .posts
                .map(|i| sheet::posts(&self.tabs[i]).map_err(Into::into));
            let written = match &mut articles {
                Some(Ok(articles)) => Some(articles),
                _ => None,
            };
            self.sections(&mut report, &home, &mut read, written)
                .await?;
            listed = read.rows.iter().filter(|p| p.shown).count();
            let shown: Vec<String> = read.rows.iter().map(|p| p.slug.clone()).collect();
            let subscriptions =
                !read.wrong.is_empty() || read.rows.iter().any(|p| p.kind == Kind::Subscription);
            if let Some(money) = &money {
                self.products(&mut read, money).await?;
            }
            report.wrong.extend(lines(&read.wrong));
            if money.is_some() {
                let payments = self.tab(layout.payments, &sheet::PAYMENTS)?;
                let events = self.events(payments).await;
                report.take(events);
                let codes = self.codes(&skus).await;
                report.take(codes);
            }
            self.mark(tab, &PRODUCTS, self.product_marks(tab, &read).await?)
                .await;
            if let Some(i) = layout.posts {
                let tab = &self.tabs[i];
                if let Some(mut read) = articles.and_then(|read| report.take(read)) {
                    let slugs = shown
                        .iter()
                        .chain(read.rows.iter().map(|p| &p.slug))
                        .cloned();
                    let known = Known {
                        skus: &skus,
                        slugs: slugs.collect(),
                        subscriptions,
                    };
                    if let Some(money) = &money {
                        published = self.posts(tab, &mut read, money, &known).await?;
                    }
                    report.wrong.extend(lines(&read.wrong));
                    self.mark(tab, &POSTS, self.post_marks(tab, &read).await?)
                        .await;
                }
            } else {
                // The tab is the merchant's, and is not made again: without it, no posts.
                posts::publish(self.app, self.store, &[], &[], false).await?;
            }
        }
        if let Some(first) = report.wrong.first() {
            return Ok(match report.wrong.len() - 1 {
                0 => first.clone(),
                more => format!("{first} (and {more} more)"),
            });
        }
        let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let mut status = format!("Live · {}", count(listed, "product"));
        if published > 0 {
            status += &format!(" · {}", count(published, "post"));
        }
        let money = money.unwrap_or_default();
        if !money.waiting.is_empty() {
            status += &format!(
                " · no USD rate for {} at the moment: Stor keeps trying",
                money.waiting.join(", ")
            );
        }
        if !money.unlisted.is_empty() {
            status += &format!(
                " · CoinGecko has no USD rate for {}: check its ID in Tokens, or empty it and type the rate",
                money.unlisted.join(", ")
            );
        }
        if let Some(reason) = client::refusal(self.app, self.store).await? {
            status += &format!(" · not taking new orders: {reason}");
        }
        Ok(status)
    }

    /// Takes in the Sections tab (or makes the sections of a store without one) and says of
    /// each product and post which it is in. A tab with a mistake keeps the last good
    /// sections, and nothing is wrong with what names one of its rows.
    async fn sections(
        &self,
        report: &mut Report,
        home: &str,
        products: &mut Reading<sheet::Row>,
        mut posts: Option<&mut Reading<sheet::PostRow>>,
    ) -> anyhow::Result<()> {
        let tab = self.layout.sections.map(|i| &self.tabs[i]);
        let mut whole = true;
        let mut read = None;
        let listed: Vec<Section> = match tab {
            Some(tab) => {
                read = report.take(sheet::sections(tab).map_err(Into::into));
                whole = read.as_ref().is_some_and(|read| read.wrong.is_empty());
                if whole {
                    read.iter()
                        .flat_map(|read| &read.rows)
                        .map(|row| row.section.clone())
                        .collect()
                } else {
                    let last: String =
                        sqlx::query_scalar("SELECT sections_json FROM stores WHERE id=?")
                            .bind(&self.store.0)
                            .fetch_one(&self.app.db)
                            .await?;
                    serde_json::from_str(&last)?
                }
            }
            None => {
                let kinds: Vec<Kind> = products
                    .rows
                    .iter()
                    .filter(|p| p.shown)
                    .map(|p| p.kind)
                    .collect();
                let posts = posts.as_ref().is_some_and(|posts| !posts.rows.is_empty());
                sections::automatic(&kinds, posts)
            }
        };
        if let Some(read) = &read {
            report.wrong.extend(lines(&read.wrong));
        }
        let place = |named: &mut Vec<String>, kind| match sections::place(
            named,
            kind,
            &listed,
            tab.is_some(),
        ) {
            Ok(found) => {
                *named = found;
                None
            }
            // A name that isn't there may be in a row that is wrong: said once, on that row.
            Err(error) => (whole || named.is_empty()).then_some(error),
        };
        for row in products.rows.iter_mut().filter(|p| p.shown) {
            if let Some(error) = place(&mut row.sections, row.kind) {
                products.wrong.push(PRODUCTS.wrong_at(row.at, error));
            }
        }
        if let Some(posts) = &mut posts {
            for row in &mut posts.rows {
                if let Some(error) = place(&mut row.sections, Kind::Post) {
                    posts.wrong.push(POSTS.wrong_at(row.at, error));
                }
            }
        }
        // Two things can't stand at one address.
        let mut taken: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut stand = |sections: &[String], slug: &str, role: &Role, at: usize| {
            // Without a slug it is a post whose ID Stor makes, unlike any other.
            let (Some(section), false) = (sections.first(), slug.is_empty()) else {
                return None;
            };
            let first = taken
                .entry((section.clone(), slug.to_string()))
                .or_insert_with(|| format!("{} row {}", role.title, at + 1));
            (*first != format!("{} row {}", role.title, at + 1)).then(|| {
                role.wrong_at(
                    at,
                    format!(
                        "/{section}/{slug} is the address of {first} already. Write another Slug"
                    ),
                )
            })
        };
        for row in products.rows.iter().filter(|p| p.shown) {
            let wrong = stand(&row.sections, &row.slug, &PRODUCTS, row.at);
            products.wrong.extend(wrong);
        }
        if let Some(posts) = &mut posts {
            for row in &posts.rows {
                let wrong = stand(&row.sections, &row.slug, &POSTS, row.at);
                posts.wrong.extend(wrong);
            }
        }
        if whole {
            sqlx::query("UPDATE stores SET sections_json=?1 WHERE id=?2 AND sections_json<>?1")
                .bind(serde_json::to_string(&listed)?)
                .bind(&self.store.0)
                .execute(&self.app.db)
                .await?;
            if !home.is_empty() && !listed.iter().any(|s| s.shown && s.slug == home) {
                report.wrong.push(format!(
                    "Error: {}",
                    sheet::STORE.wrong(format!(
                        "Home is {home}, which is not a section that is shown"
                    ))
                ));
            }
        }
        if let (Some(tab), Some(read)) = (tab, &read) {
            let named = |slug: &str, sections: &[String]| sections.iter().any(|s| s == slug);
            let marks = tab
                .table(&SECTIONS)?
                .filled()
                .map(|at| {
                    let count = |n: usize, what: &str| {
                        (n > 0).then(|| format!(" · {n} {what}{}", if n == 1 { "" } else { "s" }))
                    };
                    let status = match read.rows.iter().find(|row| row.at == at) {
                        _ if read.wrong.iter().any(|w| w.row == Some(at + 1)) => {
                            let wrong = read.wrong.iter().find(|w| w.row == Some(at + 1));
                            format!("Fix: {}", wrong.map_or("", |w| &w.text))
                        }
                        Some(row) if row.section.shown => {
                            let slug = row.section.slug.as_str();
                            let sold = products
                                .rows
                                .iter()
                                .filter(|p| p.shown && named(slug, &p.sections))
                                .count();
                            let written = posts.as_ref().map_or(0, |posts| {
                                posts
                                    .rows
                                    .iter()
                                    .filter(|p| named(slug, &p.sections))
                                    .count()
                            });
                            let holds: String = [count(sold, "product"), count(written, "post")]
                                .into_iter()
                                .flatten()
                                .collect();
                            if holds.is_empty() {
                                format!("Empty, so not listed: write {slug} in Section of a product or a post")
                            } else {
                                format!("Live{holds}")
                            }
                        }
                        _ => "Hidden".into(),
                    };
                    (at, "Status", sheet::text(status))
                })
                .collect();
            self.mark(tab, &SECTIONS, marks).await;
        }
        Ok(())
    }

    /// Takes in the payment server and the tokens it is paid in. `Ok(Err(_))` is what the
    /// store waits for before it can sell.
    async fn money(&self) -> anyhow::Result<Result<Money, String>> {
        let (app, tabs, layout) = (self.app, self.tabs, self.layout);
        let payments = sheet::payments(self.tab(layout.payments, &sheet::PAYMENTS)?)?;
        let Some((url, key)) = payments.server else {
            return Ok(Err(
                "Add the URL and KEY in Payments: Payroof Wallet → Project → Stores → Connect store"
                    .into(),
            ));
        };
        let view = crate::payroof::connect::ensure(app, self.store, &url, &key).await?;
        let offered = client::display_assets(&view);
        // A missing or empty Tokens tab is filled from the payment server. Its rates are
        // read at the next sync.
        if layout.tokens.is_none_or(|i| sheet::tokens_empty(&tabs[i])) {
            let mut plan = Plan::new(tabs, layout);
            plan.tokens(layout.tokens, &offered);
            self.source.apply(self.id, &plan.changes).await?;
            return Ok(Err("Tokens added, prices follow in a moment".into()));
        }
        let now = now();
        let tab = self.tab(layout.tokens, &sheet::TOKENS)?;
        let rows = sheet::tokens(tab)?;
        // Stor reads the rates itself, for every store at once. What the tab shows is what
        // Stor last wrote there: it bridges a restart, while it is young enough.
        let coins: BTreeSet<String> = rows
            .iter()
            .filter(|r| !r.coin.is_empty())
            .map(|r| r.coin.clone())
            .collect();
        let known = app.rates.of(&coins).await;
        let mut money = Money {
            own_addresses: payments.own_addresses,
            ..Default::default()
        };
        let mut marks: Vec<Mark> = Vec::new();
        for row in rows {
            let rate = if row.coin.is_empty() {
                row.rate
            } else {
                let shown = row.rate.zip(row.updated).map(|(usd, at)| Rate { usd, at });
                let answered = known.get(&row.coin).copied();
                let rate = match answered {
                    Some(rates::Known::Rate(rate)) => Some(rate),
                    Some(rates::Known::Unlisted) => None,
                    _ => shown,
                }
                .filter(|rate| now - rate.at <= RATE_AGE);
                if let Some(rate) = rate {
                    // The minute it was priced is all the tab shows of the time.
                    if shown.is_none_or(|s| s.usd != rate.usd || (s.at - rate.at).abs() > 60) {
                        marks.push((row.at, "USD rate", Cell::Number(rate.usd)));
                        marks.push((row.at, "Rate time", Cell::Date(rate.at)));
                    }
                } else {
                    let list = if answered == Some(rates::Known::Unlisted) {
                        &mut money.unlisted
                    } else {
                        &mut money.waiting
                    };
                    if !list.contains(&row.symbol) {
                        list.push(row.symbol.clone());
                    }
                }
                rate.map(|rate| rate.usd)
            };
            let decimals = offered
                .iter()
                .find(|a| a["id"] == row.asset.as_str())
                .and_then(|a| a["decimals"].as_u64())
                .ok_or_else(|| {
                    anyhow::anyhow!("Tokens: {} is not offered by the payment server", row.asset)
                })?;
            money.tokens.push(Token {
                symbol: row.symbol,
                asset: row.asset,
                decimals: decimals as u32,
                rate,
            });
        }
        self.mark(tab, &sheet::TOKENS, marks).await;
        Ok(Ok(money))
    }

    /// The tiers and choices of a product: what each of its offers costs, and for a map
    /// what each place does.
    fn sold(&self, row: &sheet::Row, money: &Money) -> anyhow::Result<Sold> {
        let tier = |name: &str, prices: &[Price]| {
            Ok::<_, anyhow::Error>(Tier {
                name: name.into(),
                price: prices[0].label(),
                amount: prices[0].amount.clone(),
                payments: catalog::resolve(prices, &money.tokens)?,
            })
        };
        // The lowest of the prices stands for the product where it is listed.
        let from = |priced: &[(Tier, Price)]| {
            let prices: Vec<&Price> = priced.iter().map(|(_, price)| price).collect();
            let mut tiers = Vec::with_capacity(priced.len() + 1);
            if let Some((lowest, _)) = priced.get(catalog::lowest(&prices)) {
                tiers.push(Tier {
                    name: String::new(),
                    ..lowest.clone()
                });
            }
            tiers.extend(priced.iter().map(|(tier, _)| tier.clone()));
            tiers
        };
        // Times: one place each, named by the clock there.
        if let (Some(hours), [offer]) = (&row.hours, row.offers.as_slice()) {
            let name = offer.prices[0].label();
            let times = hours.times(now())?;
            return Ok(Sold {
                tiers: from(&[(tier(&name, &offer.prices)?, offer.prices[0].clone())]),
                choices: times
                    .into_iter()
                    .map(|time| Choice {
                        sku: catalog::choice_sku(&row.sku, &time.name),
                        name: time.name,
                        note: String::new(),
                        tier: name.clone(),
                        quantity: Some(offer.quantity.unwrap_or(1)),
                        access: None,
                        until: Some(time.until),
                    })
                    .collect(),
                grid: Some(
                    json!({"minutes": hours.minutes, "zone": hours.zone.name(),
                           "nights": hours.nights().map(|(from, to)| json!({"from": from, "to": to}))})
                    .to_string(),
                ),
                timed: Some(if hours.nights().is_some() {
                    Timed::Nights
                } else {
                    Timed::Hours
                }),
                ..Default::default()
            });
        }
        let Some(title) = &row.map else {
            if let [only] = row.offers.as_slice()
                && only.name.is_empty()
            {
                return Ok(Sold {
                    tiers: vec![tier("", &only.prices)?],
                    quantity: only.quantity,
                    ..Default::default()
                });
            }
            let priced = row
                .offers
                .iter()
                .map(|o| Ok((tier(&o.name, &o.prices)?, o.prices[0].clone())))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let choices = row.offers.iter().map(|o| Choice {
                sku: catalog::choice_sku(&row.sku, &o.name),
                name: o.name.clone(),
                note: String::new(),
                tier: o.name.clone(),
                quantity: o.quantity,
                access: o.access,
                until: None,
            });
            return Ok(Sold {
                tiers: from(&priced),
                choices: choices.collect(),
                ..Default::default()
            });
        };
        let tab = sheet::titled(self.tabs, title)
            .ok_or_else(|| anyhow::anyhow!("Map: there is no tab called {title}"))?;
        let mut units: Vec<&str> = money.tokens.iter().map(|t| t.symbol.as_str()).collect();
        units.push("USD");
        let map = sheet::map(tab, &row.offers, &units)
            .map_err(|e| anyhow::anyhow!("Map {title}: {e}"))?;
        // A tier for every price a place has, in the order of Price, then of the map.
        let mut priced: Vec<(Tier, Price)> = Vec::new();
        let spots = || map.places.iter().chain(map.stands.iter().map(|s| &s.spot));
        for (at, offer) in row.offers.iter().enumerate() {
            if spots().any(|p| p.deal == Deal::Offer(at)) {
                let name = if offer.name.is_empty() {
                    offer.prices[0].label()
                } else {
                    offer.name.clone()
                };
                priced.push((tier(&name, &offer.prices)?, offer.prices[0].clone()));
            }
        }
        let mut sold_at = |place: &sheet::Spot| {
            Ok::<_, anyhow::Error>(match &place.deal {
                Deal::Offer(at) => {
                    let offer = &row.offers[*at];
                    let name = if offer.name.is_empty() {
                        offer.prices[0].label()
                    } else {
                        offer.name.clone()
                    };
                    (name, offer.access)
                }
                Deal::Own(prices) => {
                    let name = prices
                        .iter()
                        .map(Price::label)
                        .collect::<Vec<_>>()
                        .join(", ");
                    if !priced.iter().any(|(t, _)| t.name == name) {
                        priced.push((tier(&name, prices)?, prices[0].clone()));
                    }
                    (name, row.access)
                }
            })
        };
        let mut choices = Vec::with_capacity(map.places.len());
        for place in &map.places {
            let (tier_name, access) = sold_at(place)?;
            choices.push(Choice {
                sku: catalog::choice_sku(&row.sku, &place.name),
                name: place.name.clone(),
                note: place.note.clone(),
                tier: tier_name,
                quantity: Some(1),
                access,
                until: None,
            });
        }
        let mut blocks = Vec::with_capacity(map.stands.len());
        for stand in &map.stands {
            let (tier, access) = sold_at(&stand.spot)?;
            blocks.push(seats::Block {
                code: seats::code(&stand.spot.name),
                name: stand.spot.name.clone(),
                note: stand.spot.note.clone(),
                tier,
                access,
                rows: stand.rows,
                groups: stand.groups.clone(),
            });
        }
        let cell = |area: &sheet::Area| json!({"r": area.row, "c": area.column, "h": area.height, "w": area.width});
        let cells: Vec<serde_json::Value> = map
            .labels
            .iter()
            .map(|label| {
                let mut cell = cell(&label.area);
                cell["text"] = json!(label.text);
                cell
            })
            .chain(map.places.iter().zip(&choices).map(|(place, choice)| {
                let mut cell = cell(&place.area);
                cell["sku"] = json!(choice.sku);
                cell
            }))
            .chain(map.stands.iter().zip(&blocks).map(|(stand, block)| {
                let mut cell = cell(&stand.spot.area);
                cell["block"] = json!(block.code);
                cell
            }))
            .collect();
        Ok(Sold {
            tiers: from(&priced),
            choices,
            blocks,
            grid: Some(
                json!({"rows": map.height, "columns": map.width, "oval": map.oval, "cells": cells})
                    .to_string(),
            ),
            ..Default::default()
        })
    }

    /// Puts the shown products on sale, when no row is wrong. What is wrong only now (a
    /// price in a token the store doesn't take, a file Stor can't see) is added to `read`.
    async fn products(&self, read: &mut Reading<sheet::Row>, money: &Money) -> anyhow::Result<()> {
        let mut products = Vec::new();
        let mut wanted = Vec::new();
        for row in read.rows.iter().filter(|p| p.shown) {
            let sold = match self.sold(row, money) {
                Ok(sold) => sold,
                Err(error) => {
                    read.wrong.push(PRODUCTS.wrong_at(row.at, error));
                    continue;
                }
            };
            wanted.extend(files::wanted(row.at, &row.images, true));
            wanted.extend(files::wanted(row.at, &row.files, false));
            products.push(Product {
                sku: row.sku.clone(),
                kind: row.kind,
                sections: row.sections.clone(),
                slug: row.slug.clone(),
                tags: row.tags.clone(),
                timed: sold.timed,
                goal: row.goal.clone(),
                files: row.files.clone(),
                title: row.title.clone(),
                description: row.description.clone(),
                tiers: sold.tiers,
                quantity: sold.quantity,
                access: sold
                    .choices
                    .first()
                    .map(|first| first.access)
                    .or_else(|| sold.blocks.first().map(|first| first.access))
                    .unwrap_or(row.access),
                choices: sold.choices,
                blocks: sold.blocks,
                grid: sold.grid,
                held_at: row.held_at,
                details: row.details.clone(),
                own_addresses: row.own_addresses.unwrap_or(money.own_addresses),
                from: row.from,
                until: row.until,
                questions: row.questions.clone(),
                images: row.images.clone(),
                delivery: row.delivery.clone(),
            });
        }
        let named = self.learn(&PRODUCTS, &wanted, &mut read.wrong).await?;
        if !read.wrong.is_empty() {
            return Ok(());
        }
        match super::publish(self.app, self.store, &products, &named).await {
            Err(error) => match error.downcast::<Oversold>() {
                Ok(over) => {
                    let at = read.rows.iter().find(|p| p.sku == over.sku).map(|p| p.at);
                    read.wrong
                        .push(PRODUCTS.wrong_at(at.unwrap_or_default(), over));
                    Ok(())
                }
                Err(error) => Err(error),
            },
            Ok(()) => Ok(()),
        }
    }
    async fn learn(
        &self,
        role: &Role,
        wanted: &[files::Wanted],
        wrong: &mut Vec<Problem>,
    ) -> anyhow::Result<Vec<(String, File)>> {
        let (named, problems) = files::learn(self.app, self.source, self.store, wanted).await?;
        wrong.extend(
            problems
                .into_iter()
                .map(|(at, text)| role.wrong_at(at, text)),
        );
        Ok(named)
    }

    /// Publishes the posts, when no row is wrong, giving those without an ID one, written
    /// into the sheet first. Returns how many the store has.
    async fn posts(
        &self,
        tab: &Tab,
        read: &mut Reading<sheet::PostRow>,
        money: &Money,
        known: &Known<'_>,
    ) -> anyhow::Result<usize> {
        let mut entries = Vec::new();
        let mut wanted = Vec::new();
        for row in &read.rows {
            match known.check(row).and_then(|()| {
                if row.prices.is_empty() {
                    return Ok(None);
                }
                let payments = catalog::resolve(&row.prices, &money.tokens)?;
                Ok(Some((row.prices[0].clone(), payments)))
            }) {
                Ok(sold) => entries.push((row, sold)),
                Err(error) => read.wrong.push(POSTS.wrong_at(row.at, error)),
            }
            wanted.extend(files::wanted(row.at, &row.preview, true));
            wanted.extend(files::wanted(row.at, &row.media, false));
        }
        let named = self.learn(&POSTS, &wanted, &mut read.wrong).await?;
        if !read.wrong.is_empty() {
            return Ok(0);
        }
        let mut ids: BTreeMap<usize, String> = read
            .rows
            .iter()
            .filter(|p| !p.id.is_empty())
            .map(|p| (p.at, p.id.clone()))
            .collect();
        let mut made = Vec::new();
        for row in read.rows.iter().filter(|p| p.id.is_empty()) {
            let drafts =
                sheet::find(&tab.rows, "ID").map_or_else(BTreeSet::new, |at| column(tab, at));
            let id = make_id(&row.title, &|id| {
                known.skus.contains(id)
                    || known.slugs.contains(id)
                    || drafts.contains(id)
                    || ids.values().any(|k| k == id)
            })?;
            made.push((row.at, "ID", sheet::text(&id)));
            ids.insert(row.at, id);
        }
        // An ID is a name people keep: it goes live only once the sheet holds it.
        if !made.is_empty() {
            let asked = made.len();
            let written = self.write(tab, &POSTS, made).await.unwrap_or_default();
            if written.len() < asked {
                read.wrong
                    .push(POSTS.wrong("the new posts' IDs couldn't be written. Stor tries again"));
                return Ok(0);
            }
        }
        let entries: Vec<posts::Entry> = entries
            .into_iter()
            .map(|(row, sold)| {
                let id = ids.get(&row.at).cloned().unwrap_or_default();
                let slug = if row.slug.is_empty() {
                    id.clone()
                } else {
                    row.slug.clone()
                };
                let mut requires = row.requires.clone();
                if sold.is_some() {
                    requires.push(id.clone());
                }
                let mut media: BTreeMap<String, usize> = BTreeMap::new();
                for reference in &row.media {
                    *media.entry(kind(reference, &named).into()).or_default() += 1;
                }
                posts::Entry {
                    post: Post {
                        id,
                        section: row.sections.first().cloned().unwrap_or_default(),
                        slug,
                        position: row.at as i64,
                        published: row.publish,
                        requires,
                        summary: Summary {
                            title: row.title.clone(),
                            teaser: row.teaser.clone(),
                            chapter: row.chapter.clone(),
                            preview: row.preview.clone(),
                            layout: row.layout,
                            media,
                            words: row.body.split_whitespace().count(),
                        },
                        body: row.body.clone(),
                        media: row.media.clone(),
                    },
                    sold,
                }
            })
            .collect();
        posts::publish(self.app, self.store, &entries, &named, money.own_addresses).await?;
        for row in &mut read.rows {
            if let Some(id) = ids.remove(&row.at) {
                row.id = id;
            }
        }
        Ok(entries.len())
    }

    /// Takes in the Payments tab's EVENTS and EVENTS SECRET: where the store's own systems
    /// are told of orders, and the secret that signs it. A URL with no secret gets one made
    /// here and written into the sheet first: a secret the seller can't read signs nothing
    /// they can check. A bad URL or secret is an error naming its row, and the last good
    /// ones stay.
    async fn events(&self, tab: &Tab) -> anyhow::Result<()> {
        let events = sheet::payments(tab)?.events;
        let (Some((row, column)), false) = (events.url_at, events.url.is_empty()) else {
            return crate::events::disable(self.app, self.store).await;
        };
        crate::events::ssrf::check(&events.url, self.app.config.development)
            .map_err(|e| anyhow::anyhow!("Payments row {}: EVENTS {e}", row + 1))?;
        let secret = if events.secret.is_empty() {
            let secret = zeroize::Zeroizing::new(crate::payroof::signature::encode_webhook_secret(
                &crate::crypto::random::<32>()?,
            ));
            let change = match events.secret_at {
                Some((row, column)) => Change::Write {
                    tab: tab.id,
                    row,
                    column,
                    rows: vec![vec![sheet::text(secret.as_str())]],
                },
                None => {
                    let named = sheet::find(&tab.rows, "Setting").unwrap_or_default();
                    let mut cells = vec![Cell::Empty; named.max(column) + 1];
                    cells[named] = sheet::text("EVENTS SECRET");
                    cells[column] = sheet::text(secret.as_str());
                    Change::Append {
                        tab: tab.id,
                        rows: vec![cells],
                    }
                }
            };
            self.source
                .apply(self.id, std::slice::from_ref(&change))
                .await
                .map_err(|_| {
                    anyhow::anyhow!("Payments: EVENTS SECRET couldn't be written to the sheet")
                })?;
            secret
        } else {
            crate::payroof::signature::decode_webhook_secret(&events.secret).map_err(|_| {
                anyhow::anyhow!(
                    "Payments row {}: EVENTS SECRET must be whsec_ and 32 bytes in base64url. Clear it and Stor makes one",
                    events.secret_at.map_or(row, |(row, _)| row) + 1
                )
            })?;
            zeroize::Zeroizing::new(events.secret.to_string())
        };
        crate::events::publish(self.app, self.store, &events.url, &secret).await
    }

    /// Takes in the Codes tab: its rows replace the pool kept. It is the merchant's and is
    /// not made again: with it gone, the products that had codes can't be sold (a buyer
    /// never gets one without), and the status says so until it is restored.
    async fn codes(&self, skus: &BTreeSet<String>) -> anyhow::Result<()> {
        let Some(tab) = self.layout.codes.map(|i| &self.tabs[i]) else {
            let held = codes::missing(self.app, self.store).await?;
            anyhow::ensure!(
                held == 0,
                "no Codes tab, so the {held} product{} with codes can't be sold. Restore its header row (Code · SKU · Order)",
                if held == 1 { "" } else { "s" }
            );
            return Ok(());
        };
        let rows = sheet::codes(tab)?;
        if let Some(unknown) = rows.iter().find(|r| !skus.contains(&r.sku)) {
            return Err(sheet::CODES
                .wrong_at(
                    unknown.at,
                    format!("{} is not a SKU in Products", unknown.sku),
                )
                .into());
        }
        codes::publish(self.app, self.store, tab.id, &rows, self.read_at).await
    }

    /// What Stor says beside each product: what is sold, what is left, and whether it is on
    /// sale.
    async fn product_marks(
        &self,
        tab: &Tab,
        read: &Reading<sheet::Row>,
    ) -> anyhow::Result<Vec<Mark>> {
        // A product with choices has sold, and has left, what they have together.
        let live: BTreeMap<String, sqlx::sqlite::SqliteRow> = sqlx::query(
            "SELECT p.sku,p.active,p.sale_from,p.sale_until,p.access,s.pooled,
                    CASE WHEN p.choice='' THEN s.taken ELSE COALESCE(c.taken,0) END AS taken,
                    CASE WHEN p.choice='' THEN s.available ELSE c.available END AS available
             FROM products p JOIN stock s ON s.store_id=p.store_id AND s.sku=p.sku
             LEFT JOIN choice_stock c ON c.store_id=?1 AND c.sku=p.sku
             WHERE p.store_id=?1 AND p.parent IS NULL AND p.kind<>'post'",
        )
        .bind(&self.store.0)
        .fetch_all(&self.app.db)
        .await?
        .into_iter()
        .map(|r| (r.get("sku"), r))
        .collect();
        let now = now();
        let mut marks = Vec::new();
        let table = tab.table(&PRODUCTS)?;
        let rows: BTreeMap<usize, &sheet::Row> = read.rows.iter().map(|p| (p.at, p)).collect();
        for at in table.filled() {
            let fix = read.wrong.iter().find(|w| w.row == Some(at + 1));
            let shown = rows.get(&at).is_none_or(|p| p.shown);
            let row = live.get(table.get(at, "SKU"));
            let on = row.filter(|r| r.get::<bool, _>("active"));
            let left = on.and_then(|r| r.get::<Option<i64>, _>("available"));
            let status = if let Some(problem) = fix {
                format!("Fix: {}", problem.text)
            } else if !shown {
                "Hidden".into()
            } else if let Some(r) = on {
                let from = r.get::<Option<i64>, _>("sale_from").filter(|t| *t > now);
                if r.get::<Option<i64>, _>("sale_until")
                    .is_some_and(|t| t <= now)
                {
                    "Sale ended".into()
                } else if let Some(from) = from {
                    format!("On sale from {}", minute(from))
                } else if left == Some(0) {
                    let ends = r
                        .get::<Option<&str>, _>("access")
                        .is_some_and(|a| a != "lifetime");
                    if r.get::<Option<i64>, _>("pooled") == Some(0) {
                        "No free codes: add some in Codes".into()
                    } else if ends {
                        "All seats taken".into()
                    } else {
                        "Sold out".into()
                    }
                } else {
                    "On sale".into()
                }
            } else {
                PENDING.into()
            };
            let number = |n: Option<i64>| n.map_or(Cell::Empty, |n| Cell::Number(n as f64));
            marks.extend([
                (at, "Sold", number(row.map(|r| r.get("taken")))),
                (at, "Left", number(left.filter(|_| shown))),
                (at, "Status", sheet::text(status)),
            ]);
        }
        Ok(marks)
    }
    /// What Stor says beside each post.
    async fn post_marks(
        &self,
        tab: &Tab,
        read: &Reading<sheet::PostRow>,
    ) -> anyhow::Result<Vec<Mark>> {
        let live: BTreeSet<String> = sqlx::query_scalar("SELECT id FROM posts WHERE store_id=?")
            .bind(&self.store.0)
            .fetch_all(&self.app.db)
            .await?
            .into_iter()
            .collect();
        let now = now();
        let table = tab.table(&POSTS)?;
        let rows: BTreeMap<usize, &sheet::PostRow> = read.rows.iter().map(|p| (p.at, p)).collect();
        Ok(table
            .filled()
            .map(|at| {
                let status =
                    if let Some(problem) = read.wrong.iter().find(|w| w.row == Some(at + 1)) {
                        format!("Fix: {}", problem.text)
                    } else {
                        match rows.get(&at) {
                            None => "Draft".into(),
                            // With an ID just made, it is live when the whole tab was right.
                            Some(p) if !live.contains(&p.id) => PENDING.into(),
                            Some(p) if p.publish > now => {
                                format!("Scheduled for {}", minute(p.publish))
                            }
                            Some(_) => "Live".into(),
                        }
                    };
                (at, "Status", sheet::text(status))
            })
            .collect())
    }
    /// Writes marks, best effort: they are written again at the next sync if they still
    /// differ.
    async fn mark(&self, tab: &Tab, role: &'static Role, marks: Vec<Mark>) {
        if let Err(error) = self.write(tab, role, marks).await {
            tracing::warn!(worker = "sync", operation = "marks", %error, "marks pending");
        }
    }
    /// Writes cells into the merchant's rows, only where they differ from what is there. A
    /// row is found by its place, and people sort and edit while Stor reads: the tab is
    /// read again right before, and a row that isn't what it was is left for the next
    /// sync. Returns the rows that now hold what was asked.
    async fn write(
        &self,
        tab: &Tab,
        role: &'static Role,
        marks: Vec<Mark>,
    ) -> anyhow::Result<BTreeSet<usize>> {
        let table = tab.table(role)?;
        let mut done = BTreeSet::new();
        let mut cells: BTreeMap<usize, BTreeMap<usize, Cell>> = BTreeMap::new();
        for (row, name, cell) in marks {
            match table.column(name) {
                Some(column)
                    if sheet::render(&[vec![cell.clone()]])[0][0] != table.get(row, name) =>
                {
                    cells.entry(row).or_default().insert(column, cell);
                }
                _ => {
                    done.insert(row);
                }
            }
        }
        let Some(last) = cells.keys().next_back() else {
            return Ok(done);
        };
        let fresh = Tab::of(
            tab.id,
            self.source.rows(self.id, tab.id, 0, last + 1).await?,
        );
        let again = fresh.table(role)?;
        let same = |row: usize| {
            role.columns.iter().all(|c| {
                table.column(c.name) == again.column(c.name)
                    && (c.by == By::Stor || table.get(row, c.name) == again.get(row, c.name))
            })
        };
        let mut changes: Vec<Change> = Vec::new();
        for (row, cells) in cells {
            if !same(row) {
                done.remove(&row);
                continue;
            }
            done.insert(row);
            // Cells that touch are written as one block, across and down.
            let mut runs: Vec<(usize, Vec<Cell>)> = Vec::new();
            for (column, cell) in cells {
                match runs.last_mut() {
                    Some((start, run)) if *start + run.len() == column => run.push(cell),
                    _ => runs.push((column, vec![cell])),
                }
            }
            for (start, run) in runs {
                let above = changes.iter_mut().rev().take(3).find_map(|c| match c {
                    Change::Write {
                        row: first,
                        column,
                        rows,
                        ..
                    } if *column == start
                        && *first + rows.len() == row
                        && rows[0].len() == run.len() =>
                    {
                        Some(rows)
                    }
                    _ => None,
                });
                match above {
                    Some(rows) => rows.push(run),
                    None => changes.push(Change::Write {
                        tab: tab.id,
                        row,
                        column: start,
                        rows: vec![run],
                    }),
                }
            }
        }
        if !changes.is_empty() {
            self.source.apply(self.id, &changes).await?;
        }
        Ok(done)
    }
}

/// A row that is right but not live, because something else isn't.
const PENDING: &str = "Not live yet: see STATUS in the Store tab";

/// What a post's Access may name.
struct Known<'a> {
    skus: &'a BTreeSet<String>,
    /// What addresses end with already.
    slugs: BTreeSet<String>,
    /// Some product is a subscription (or can't be told not to be).
    subscriptions: bool,
}
impl Known<'_> {
    fn check(&self, row: &sheet::PostRow) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.skus.contains(&row.id),
            "ID {} is the SKU of a product. Change one of them",
            row.id
        );
        for entry in &row.requires {
            if entry == MEMBERS {
                anyhow::ensure!(
                    self.subscriptions,
                    "Access is members, but no product is a subscription"
                );
            } else {
                anyhow::ensure!(
                    self.skus.contains(entry) || entry.starts_with(ORDER_PREFIX),
                    "Access: {entry} is not a SKU in Products"
                );
            }
        }
        Ok(())
    }
}

/// The cells of a column below its name.
fn column(tab: &Tab, at: usize) -> BTreeSet<String> {
    tab.rows
        .iter()
        .skip(1)
        .filter_map(|row| row.get(at))
        .map(|cell| cell.trim().to_string())
        .filter(|cell| !cell.is_empty())
        .collect()
}
fn lines(wrong: &[Problem]) -> Vec<String> {
    let mut wrong: Vec<&Problem> = wrong.iter().collect();
    wrong.sort_by_key(|problem| problem.row);
    wrong.iter().map(|p| format!("Error: {p}")).collect()
}
/// A time as the status columns write it.
fn minute(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}
/// What a stored reference is shown as.
fn kind(reference: &str, named: &[(String, File)]) -> &'static str {
    match Reference::parse(reference) {
        Ok(Reference::Drive(id)) => named
            .iter()
            .find(|(known, _)| *known == id)
            .map_or("file", |(_, file)| media::kind_of_mime(&file.mime)),
        Ok(Reference::Link(url)) => media::kind_of_url(&url),
        Err(_) => "link",
    }
}
