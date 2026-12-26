//! A store's source: where its merchant keeps the catalog, branding and payment
//! settings, and where Stor writes the store's status and its sales. Google Sheets is
//! the one kind today. Another kind implements [`Source`] and nothing else changes.
pub mod access;
pub mod codes;
pub mod content;
pub mod files;
pub mod google;
pub mod history;
pub mod sheet;
use crate::{
    App,
    commerce::catalog::{Metadata, Product},
    crypto::{open, seal},
    stores::StoreId,
};
use sheet::{Cell, Tab};
use sqlx::Row;
use std::{future::Future, pin::Pin};

/// A boxed future, so [`Source`] can be used as a trait object.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'a>>;

/// One change to a source. A list of them is applied together.
#[derive(Clone, Debug)]
pub enum Change {
    /// A new tab with this ID and title.
    Add { tab: i64, title: String },
    /// An existing tab gets a new title.
    Rename { tab: i64, title: String },
    /// Rows written from a cell on, over what is there.
    Write {
        tab: i64,
        row: usize,
        column: usize,
        rows: Vec<Vec<Cell>>,
    },
    /// Rows added after the last one.
    Append { tab: i64, rows: Vec<Vec<Cell>> },
    /// A tab of statistics over the History tab (`history` is its title) and, when the
    /// Catalog and Access tabs are known (their titles), what is left of each product.
    Stats {
        tab: i64,
        history: String,
        catalog: Option<String>,
        access: Option<String>,
    },
    /// Marks the source as this store's.
    Mark { store: String },
}

/// Why a source can't be read or changed.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// Missing, or not shared with Stor.
    Unreachable,
    /// Shared without edit access.
    ReadOnly,
    /// Reachable, but the request failed for another reason (a temporary error).
    Unavailable,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unreachable => "source unreachable",
            Self::ReadOnly => "source read-only",
            Self::Unavailable => "source unavailable",
        })
    }
}
impl std::error::Error for Failure {}

/// Where a store keeps its catalog, branding and payment settings. Implement it to
/// serve stores from something other than Google Sheets (or from memory, in tests) and
/// pass it in [`crate::State::sources`].
pub trait Source: Send + Sync {
    /// The kind stored with each store, e.g. `google`.
    fn kind(&self) -> &'static str;
    /// The source ID in what a merchant pasted (a link or a bare ID), if it is one of
    /// this kind.
    fn id(&self, input: &str) -> Option<String>;
    /// The account a merchant shares the source with, as an editor.
    fn account(&self) -> &str;
    /// Every tab with its first [`sheet::ROWS`] rows and [`sheet::COLUMNS`] columns.
    /// Errors are [`Failure`]s.
    fn read<'a>(&'a self, id: &'a str) -> Fut<'a, Vec<Tab>>;
    /// Rows `start..start + count` of one tab ([`sheet::COLUMNS`] columns), for a tab
    /// longer than what [`Source::read`] returns. Errors are [`Failure`]s.
    fn rows<'a>(
        &'a self,
        id: &'a str,
        tab: i64,
        start: usize,
        count: usize,
    ) -> Fut<'a, Vec<Vec<String>>>;
    /// Applies the changes in one step. Errors are [`Failure`]s.
    fn apply<'a>(&'a self, id: &'a str, changes: &'a [Change]) -> Fut<'a, ()>;
    /// What a file the merchant shared with Stor's account is, by its Drive ID: its type
    /// and name. A file Stor can't see is [`Failure::Unreachable`].
    fn file<'a>(&'a self, id: &'a str) -> Fut<'a, File>;
    /// A file the merchant shared with Stor's account, or the part of it a `Range`
    /// header (`bytes=0-1023`) asks for. Files are streamed on, never kept. A file Stor
    /// can't see is [`Failure::Unreachable`].
    fn download<'a>(&'a self, id: &'a str, range: Option<&'a str>) -> Fut<'a, Download>;
}

/// What a source knows of a file it holds for a store.
#[derive(Clone, Debug)]
pub struct File {
    /// Its media type (`image/png`).
    pub mime: String,
    pub name: String,
}

/// A file on its way to a viewer.
pub struct Download {
    /// 200 for the whole file, 206 for the range asked, 416 for a range outside it.
    pub status: u16,
    pub content_type: String,
    /// Bytes in `body`, when the source says.
    pub length: Option<u64>,
    /// Which bytes of the file `body` holds (`bytes 0-1023/4096`), for a 206 or 416.
    pub range: Option<String>,
    pub body: axum::body::Body,
}

/// Why `error` happened. Anything that is not a [`Failure`] counts as `Unavailable`.
pub fn failure(error: &anyhow::Error) -> &Failure {
    error.downcast_ref().unwrap_or(&Failure::Unavailable)
}

/// The payment server's URL and KEY, when a store is created from the Wallet.
pub struct Payments {
    pub url: String,
    pub key: zeroize::Zeroizing<String>,
}

/// Prepares a source for a new store: proves edit access and adds the tabs it lacks
/// (Catalog with sample products, Branding, Payments, Access, Content, History with
/// Stats; not Codes, which is optional and the merchant's). Tabs that
/// are there and filled in are kept as they are. The Payments the Wallet sends are
/// written over the tab's URL and KEY.
pub async fn setup(
    app: &App,
    source: &dyn Source,
    id: &str,
    store: &str,
    payments: Option<&Payments>,
) -> anyhow::Result<()> {
    let tabs = source.read(id).await?;
    let layout = sheet::classify(&tabs)?;
    // The payment server's tokens fill the Tokens tab and price the sample products.
    let view = match payments {
        Some(p) => match crate::payroof::client::server(app, &p.url) {
            Ok(origin) => crate::payroof::client::server_view(app, &origin, &p.key)
                .await
                .ok(),
            Err(_) => None,
        },
        None => None,
    };
    let symbol = view.as_ref().and_then(preferred_symbol);
    let mut plan = Plan::new(&tabs, &layout);
    let sample = sheet::catalog_template(symbol.as_deref());
    // The Content sample asks for a product of the Catalog that grants access for a period.
    let period = if sheet::wants_content(&tabs, layout.catalog) {
        sheet::period_sku(&sheet::render(&sample))
    } else {
        layout
            .catalog
            .and_then(|i| sheet::period_sku(&tabs[i].rows))
    };
    let catalog = if sheet::wants_content(&tabs, layout.catalog) {
        let tab = plan.place(layout.catalog, "Catalog", sample);
        plan.named(tab)
    } else {
        layout.catalog.map(|i| tabs[i].title.clone())
    };
    if sheet::wants_content(&tabs, layout.tokens) {
        let assets = view
            .as_ref()
            .map(crate::payroof::client::display_assets)
            .unwrap_or_default();
        plan.tokens(layout.tokens, &assets);
    }
    if sheet::wants_content(&tabs, layout.branding) {
        plan.place(layout.branding, "Branding", sheet::branding_template(store));
    }
    if let Some(p) = payments {
        plan.place(
            layout.payments,
            "Payments",
            sheet::payments_template(&p.url, &p.key),
        );
    } else if sheet::wants_content(&tabs, layout.payments) {
        plan.place(
            layout.payments,
            "Payments",
            sheet::payments_template("", ""),
        );
    }
    let access = match layout.access {
        Some(i) => tabs[i].title.clone(),
        None => {
            let tab = plan.access(Vec::new());
            plan.named(tab).unwrap_or_default()
        }
    };
    if sheet::wants_content(&tabs, layout.content) {
        plan.place(
            layout.content,
            "Content",
            sheet::content_template(period.as_deref()),
        );
    }
    if layout.history.is_none() {
        plan.history(catalog, Some(access));
    }
    plan.changes.push(Change::Mark {
        store: store.into(),
    });
    source.apply(id, &plan.changes).await
}

/// The starting content for missing tabs: an empty tab is reused (a new spreadsheet's
/// `Sheet1`), else a tab is added under a title no other tab has.
struct Plan<'a> {
    tabs: &'a [Tab],
    empty: std::vec::IntoIter<usize>,
    titles: Vec<String>,
    ids: Vec<i64>,
    changes: Vec<Change>,
}
impl<'a> Plan<'a> {
    fn new(tabs: &'a [Tab], layout: &sheet::Layout) -> Self {
        Self {
            tabs,
            empty: layout.empty.clone().into_iter(),
            titles: tabs.iter().map(|t| t.title.to_lowercase()).collect(),
            ids: tabs.iter().map(|t| t.id).collect(),
            changes: Vec::new(),
        }
    }
    fn title(&mut self, name: &str) -> String {
        let title = (1..)
            .map(|n| {
                if n == 1 {
                    name.to_string()
                } else {
                    format!("{name} {n}")
                }
            })
            .find(|t| !self.titles.contains(&t.to_lowercase()))
            .unwrap_or_else(|| name.into());
        self.titles.push(title.to_lowercase());
        title
    }
    /// A new tab ID, never one in use.
    fn id(&mut self) -> i64 {
        let mut id = 0;
        while id == 0 || self.ids.contains(&id) {
            id = crate::crypto::random::<4>()
                .map(|b| i64::from(u32::from_le_bytes(b) >> 1))
                .unwrap_or(1);
        }
        self.ids.push(id);
        id
    }
    /// A tab for `name` with `rows`, the role's own tab when it has one. Returns its ID.
    fn place(&mut self, role: Option<usize>, name: &str, rows: Vec<Vec<Cell>>) -> i64 {
        let tab = match role.or_else(|| self.empty.next()) {
            Some(i) => {
                let tab = self.tabs[i].id;
                if role.is_none() {
                    let title = self.title(name);
                    self.changes.push(Change::Rename { tab, title });
                }
                tab
            }
            None => {
                let (tab, title) = (self.id(), self.title(name));
                self.changes.push(Change::Add { tab, title });
                tab
            }
        };
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column: 0,
            rows,
        });
        tab
    }
    /// The title `tab` has once the planned changes are made.
    fn named(&self, tab: i64) -> Option<String> {
        self.changes
            .iter()
            .rev()
            .find_map(|c| match c {
                Change::Add { tab: t, title } | Change::Rename { tab: t, title } if *t == tab => {
                    Some(title.clone())
                }
                _ => None,
            })
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|t| t.id == tab)
                    .map(|t| t.title.clone())
            })
    }
    /// A Tokens tab listing `assets`, with its rate source.
    fn tokens(&mut self, role: Option<usize>, assets: &[serde_json::Value]) {
        let tab = self.place(role, "Tokens", sheet::tokens_template(assets));
        let (column, rows) = sheet::rates_source();
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column,
            rows,
        });
    }
    /// A History tab, and a Stats tab charting it (and the stock left in `catalog`, with
    /// `access` holding the keys of products with a period). Returns History's ID.
    fn history(&mut self, catalog: Option<String>, access: Option<String>) -> i64 {
        let history = self.title("History");
        let tab = self.id();
        self.changes.push(Change::Add {
            tab,
            title: history.clone(),
        });
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column: 0,
            rows: sheet::history_template(),
        });
        let (stats, title) = (self.id(), self.title("Stats"));
        self.changes.push(Change::Add { tab: stats, title });
        self.changes.push(Change::Stats {
            tab: stats,
            history,
            catalog,
            access,
        });
        tab
    }
    /// An Access tab holding `rows` under its header. Returns its ID.
    fn access(&mut self, rows: Vec<Vec<Cell>>) -> i64 {
        let (tab, title) = (self.id(), self.title("Access"));
        self.changes.push(Change::Add { tab, title });
        let mut all = sheet::access_template();
        all.extend(rows);
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column: 0,
            rows: all,
        });
        tab
    }
}

/// A stablecoin when the server offers one, else its first token.
fn preferred_symbol(view: &serde_json::Value) -> Option<String> {
    let symbols: Vec<String> = crate::payroof::client::display_assets(view)
        .iter()
        .filter_map(|a| a["symbol"].as_str().map(str::to_string))
        .collect();
    ["USDC", "USDT", "DAI", "ETH"]
        .iter()
        .find_map(|s| symbols.iter().find(|x| x.eq_ignore_ascii_case(s)).cloned())
        .or_else(|| symbols.into_iter().next())
}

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

/// One tab read whole, in pages, up to `cap` rows.
async fn whole(
    source: &dyn Source,
    id: &str,
    tab: i64,
    cap: usize,
) -> anyhow::Result<Vec<Vec<String>>> {
    let mut rows = source.rows(id, tab, 0, sheet::PAGE).await?;
    while rows.len() % sheet::PAGE == 0 && rows.len() <= cap {
        let page = source.rows(id, tab, rows.len(), sheet::PAGE).await?;
        let last = page.len() < sheet::PAGE;
        rows.extend(page);
        if last {
            break;
        }
    }
    Ok(rows)
}

/// Reads a store's source and takes in what changed: Access, Branding, Payments, the
/// Catalog and Content.
/// What it finds wrong is written to the Payments tab's STATUS line, and the last good
/// catalog stays live. A source that can't be read for `deactivate_after_days` ends the
/// store for good.
pub async fn sync(app: &App, store: &StoreId) -> anyhow::Result<()> {
    let r = sqlx::query(
        "SELECT source_kind,source_id,metadata_json,status_text,failing_since,
                status_tab,status_row,history_tab,access_tab FROM stores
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
    let now = crate::time::now();
    let tabs = match read(source, &id).await {
        Ok(tabs) => tabs,
        Err(error) => {
            let since: i64 = r.get::<Option<i64>, _>("failing_since").unwrap_or(now);
            let ended = *failure(&error) == Failure::Unreachable
                && now - since >= app.config.deactivate_after_days * 86400;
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
    let (status, places) = match sheet::classify(&tabs) {
        Ok(layout) => {
            let status = refresh(app, store, (source, &id), &tabs, &layout, metadata, now)
                .await
                .unwrap_or_else(|e| format!("Error: {e}"));
            (
                status,
                Some(restore(app, store, (source, &id), &tabs, &layout).await?),
            )
        }
        // Tabs that can't be told apart get no new ones: Stor keeps writing where it did.
        Err(e) => (format!("Error: {e}"), None),
    };
    let places = places.unwrap_or_else(|| Places {
        status: r
            .get::<Option<i64>, _>("status_tab")
            .zip(r.get::<Option<i64>, _>("status_row"))
            .map(|(tab, row)| (tab, row as usize)),
        history: r.get("history_tab"),
        access: r.get("access_tab"),
    });
    let mut written = r.get::<Option<String>, _>("status_text");
    if let Some((tab, row)) = places.status
        && written.as_deref() != Some(status.as_str())
    {
        let change = Change::Write {
            tab,
            row,
            column: 1,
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
    sqlx::query(
        "UPDATE stores SET failing_since=NULL,status_tab=?,status_row=?,history_tab=?,access_tab=?,
                status_text=?
         WHERE id=?",
    )
    .bind(places.status.map(|(tab, _)| tab))
    .bind(places.status.map(|(_, row)| row as i64))
    .bind(places.history)
    .bind(places.access)
    .bind(written)
    .bind(&store.0)
    .execute(&app.db)
    .await?;
    Ok(())
}

/// Where Stor writes in a source: the Payments tab's STATUS cell (tab and row), and
/// the History and Access tabs.
struct Places {
    status: Option<(i64, usize)>,
    history: Option<i64>,
    access: Option<i64>,
}

/// Brings Stor's own tabs back when they were deleted (History empty, Access with the
/// grants Stor knows to be in it, so deleting the tab revokes nothing), and finds where
/// Stor writes.
async fn restore(
    app: &App,
    store: &StoreId,
    (source, id): (&dyn Source, &str),
    tabs: &[Tab],
    layout: &sheet::Layout,
) -> anyhow::Result<Places> {
    let status = layout.payments.and_then(|i| {
        let row = sheet::payments(&tabs[i]).ok()?.status_row?;
        Some((tabs[i].id, row))
    });
    let mut plan = Plan::new(tabs, layout);
    let access = match layout.access {
        Some(i) => tabs[i].id,
        None => plan.access(access::known(app, store).await?),
    };
    let history = match layout.history {
        Some(i) => tabs[i].id,
        None => plan.history(
            layout.catalog.map(|i| tabs[i].title.clone()),
            plan.named(access),
        ),
    };
    if !plan.changes.is_empty() && source.apply(id, &plan.changes).await.is_err() {
        return Ok(Places {
            status,
            history: layout.history.map(|i| tabs[i].id),
            access: layout.access.map(|i| tabs[i].id),
        });
    }
    Ok(Places {
        status,
        history: Some(history),
        access: Some(access),
    })
}

/// Takes in the Access tab, then the settings and catalog. Returns the status to show.
async fn refresh(
    app: &App,
    store: &StoreId,
    (source, id): (&dyn Source, &str),
    tabs: &[Tab],
    layout: &sheet::Layout,
    metadata: Metadata,
    read_at: i64,
) -> anyhow::Result<String> {
    // Access first: revoking it must not wait for the rest of the sheet to be right.
    let granted = match layout.access {
        Some(i) => match sheet::access(&tabs[i]) {
            Ok(grants) => access::publish(app, store, &grants, read_at).await,
            Err(error) => Err(error),
        },
        None => Ok(()),
    };
    let status = settings(app, store, (source, id), tabs, layout, metadata, read_at).await;
    granted.and(status)
}

/// Takes in the source's settings and catalog. Returns the status to show.
async fn settings(
    app: &App,
    store: &StoreId,
    (source, id): (&dyn Source, &str),
    tabs: &[Tab],
    layout: &sheet::Layout,
    metadata: Metadata,
    read_at: i64,
) -> anyhow::Result<String> {
    let tab = |role: Option<usize>, name: &str| {
        role.map(|i| &tabs[i])
            .ok_or_else(|| anyhow::anyhow!("no {name} tab. Restore its header row"))
    };
    let metadata = sheet::branding(tab(layout.branding, "Branding")?, metadata)?;
    sqlx::query("UPDATE stores SET metadata_json=? WHERE id=?")
        .bind(serde_json::to_string(&metadata)?)
        .bind(&store.0)
        .execute(&app.db)
        .await?;
    let payments_tab = tab(layout.payments, "Payments")?;
    let payments = sheet::payments(payments_tab)?;
    let Some((url, key)) = payments.server else {
        return Ok("Add the URL and KEY: Payroof Wallet → Project → Stores → Connect store".into());
    };
    let view = crate::payroof::connect::ensure(app, store, &url, &key).await?;
    let offered = crate::payroof::client::display_assets(&view);
    // A missing or empty Tokens tab is filled from the payment server. Its rates are
    // read at the next sync.
    if layout.tokens.is_none_or(|i| sheet::tokens_empty(&tabs[i])) {
        let mut plan = Plan::new(tabs, layout);
        plan.tokens(layout.tokens, &offered);
        source.apply(id, &plan.changes).await?;
        return Ok("Tokens added; prices follow in a moment".into());
    }
    let mut tokens = Vec::new();
    // Rates read from CoinGecko stay empty until someone allows external data in the
    // sheet (Google asks once per sheet), and Google fetches them again only while the
    // sheet is open, or when the fetching cell is written. So Stor rewrites that cell
    // before rates age, and a rate older than RATE_AGE is not used: the status names
    // both kinds of token instead of failing.
    let now = crate::time::now();
    let tokens_tab = tab(layout.tokens, "Tokens")?;
    let rows = sheet::tokens(tokens_tab)?;
    let aging = rows
        .iter()
        .any(|r| r.updated.is_some_and(|t| now - t > RATE_REFRESH));
    // At most once per RATE_REFRESH: each rewrite is one call to CoinGecko.
    let due = aging
        && app
            .rates_refreshed
            .lock()
            .map(|mut asked| {
                let due = asked.get(&store.0).is_none_or(|t| now - t > RATE_REFRESH);
                if due {
                    asked.insert(store.0.clone(), now);
                }
                due
            })
            .unwrap_or(false);
    if due {
        let (column, cells) = sheet::rates_source();
        let change = Change::Write {
            tab: tokens_tab.id,
            row: 0,
            column,
            rows: cells,
        };
        source.apply(id, std::slice::from_ref(&change)).await?;
    }
    let (mut waiting, mut stale): (Vec<String>, Vec<String>) = Default::default();
    for mut row in rows {
        let old = row.updated.is_some_and(|t| now - t > RATE_AGE);
        let list = if old {
            Some(&mut stale)
        } else if row.fetched && row.rate.is_none() {
            Some(&mut waiting)
        } else {
            None
        };
        if let Some(list) = list
            && !list.contains(&row.symbol)
        {
            list.push(row.symbol.clone());
        }
        if old {
            row.rate = None;
        }
        let decimals = offered
            .iter()
            .find(|a| a["id"] == row.asset.as_str())
            .and_then(|a| a["decimals"].as_u64())
            .ok_or_else(|| {
                anyhow::anyhow!("Tokens: {} is not offered by the payment server", row.asset)
            })?;
        tokens.push(crate::commerce::catalog::Token {
            symbol: row.symbol,
            asset: row.asset,
            decimals: decimals as u32,
            rate: row.rate,
        });
    }
    let rows = sheet::catalog(tab(layout.catalog, "Catalog")?)?;
    let mut products = Vec::with_capacity(rows.len());
    for row in rows {
        let payments = crate::commerce::catalog::resolve(&row.prices, &tokens)
            .map_err(|e| anyhow::anyhow!("Catalog {}: {e}", row.sku))?;
        products.push(Product {
            price: row.prices[0].label(),
            sku: row.sku,
            title: row.title,
            description: row.description,
            payments,
            quantity: row.quantity,
            access: row.access,
            from: row.from,
            until: row.until,
            questions: row.questions,
            images: row.images,
            delivery: row.delivery,
        });
    }
    let named = files::learn(
        app,
        source,
        store,
        &products
            .iter()
            .flat_map(|p| files::wanted(&format!("Catalog {}", p.sku), &p.images))
            .collect::<Vec<_>>(),
    )
    .await?;
    publish(app, store, &products, &named).await?;
    // The Catalog is live whatever the Content tab says: each tab keeps its last good
    // reading on its own, and the first thing wrong is the status.
    let skus: Vec<&str> = products.iter().map(|p| p.sku.as_str()).collect();
    let events = read_events(app, store, (source, id), payments_tab, &payments.events).await;
    let rest = async {
        read_codes(app, store, layout.codes.map(|i| &tabs[i]), &skus, read_at).await?;
        read_content(
            app,
            store,
            (source, id),
            layout.content.map(|i| &tabs[i]),
            &skus,
        )
        .await
    }
    .await;
    // The first thing wrong is the status: the Payments tab's, then the Codes and Content's.
    events.and(rest)?;
    let mut status = format!(
        "Live · {} product{}",
        products.len(),
        if products.len() == 1 { "" } else { "s" }
    );
    if !waiting.is_empty() {
        status += &format!(
            " · no USD rate for {}: click Allow access on Google's external data warning",
            waiting.join(", ")
        );
    }
    if !stale.is_empty() {
        status += &format!(" · USD rate out of date for {}", stale.join(", "));
    }
    if let Some(reason) = crate::payroof::client::refusal(app, store).await? {
        status += &format!(" · not taking new orders: {reason}");
    }
    Ok(status)
}
/// Takes in the Payments tab's EVENTS and EVENTS SECRET: where the store's own systems are
/// told of orders, and the secret that signs it. A URL with no secret gets one made here
/// and written into the sheet first: a secret the seller can't read signs nothing they
/// can check. A bad URL or secret is an error naming its row, and the last good ones stay.
async fn read_events(
    app: &App,
    store: &StoreId,
    (source, id): (&dyn Source, &str),
    tab: &Tab,
    events: &sheet::Events,
) -> anyhow::Result<()> {
    let (Some(row), false) = (events.url_row, events.url.is_empty()) else {
        return crate::events::disable(app, store).await;
    };
    crate::events::ssrf::check(&events.url, app.config.development)
        .map_err(|e| anyhow::anyhow!("Payments row {}: EVENTS {e}", row + 1))?;
    let secret = if events.secret.is_empty() {
        let secret = zeroize::Zeroizing::new(crate::payroof::signature::encode_webhook_secret(
            &crate::crypto::random::<32>()?,
        ));
        let change = match events.secret_row {
            Some(row) => Change::Write {
                tab: tab.id,
                row,
                column: 1,
                rows: vec![vec![sheet::text(secret.as_str())]],
            },
            None => Change::Append {
                tab: tab.id,
                rows: vec![vec![
                    sheet::text("EVENTS SECRET"),
                    sheet::text(secret.as_str()),
                    sheet::text(sheet::EVENTS_SECRET_NOTE),
                ]],
            },
        };
        source
            .apply(id, std::slice::from_ref(&change))
            .await
            .map_err(|_| {
                anyhow::anyhow!("Payments: EVENTS SECRET couldn't be written to the sheet")
            })?;
        secret
    } else {
        crate::payroof::signature::decode_webhook_secret(&events.secret).map_err(|_| {
            anyhow::anyhow!(
                "Payments row {}: EVENTS SECRET must be whsec_ and 32 bytes in base64url. Clear it and Stor makes one",
                events.secret_row.unwrap_or(row) + 1
            )
        })?;
        zeroize::Zeroizing::new(events.secret.to_string())
    };
    crate::events::publish(app, store, &events.url, &secret).await
}
/// Takes in the Codes tab: its rows replace the pool kept. It is the merchant's and is not
/// made again: with it gone, the products that had codes can't be sold (a buyer never
/// gets one without), and the status says so until it is restored. `skus` are the
/// Catalog's.
async fn read_codes(
    app: &App,
    store: &StoreId,
    tab: Option<&Tab>,
    skus: &[&str],
    read_at: i64,
) -> anyhow::Result<()> {
    let Some(tab) = tab else {
        let held = codes::missing(app, store).await?;
        anyhow::ensure!(
            held == 0,
            "no Codes tab, so the {held} product{} with codes can't be sold. Restore its header row (Code · SKU · Order)",
            if held == 1 { "" } else { "s" }
        );
        return Ok(());
    };
    let rows = sheet::codes(tab)?;
    if let Some(unknown) = rows.iter().find(|r| !skus.contains(&r.sku.as_str())) {
        anyhow::bail!(
            "Codes row {}: {} is not a SKU in the Catalog",
            unknown.row,
            unknown.sku
        );
    }
    codes::publish(app, store, tab.id, &rows, read_at).await
}
/// Takes in the Content tab: its rows replace the items kept. A deleted tab is no
/// content (it is the merchant's, and is not made again). `skus` are the Catalog's.
async fn read_content(
    app: &App,
    store: &StoreId,
    (source, _): (&dyn Source, &str),
    tab: Option<&Tab>,
    skus: &[&str],
) -> anyhow::Result<()> {
    let Some(tab) = tab else {
        if crate::commerce::content::any(app, store).await? {
            content::publish(app, store, &[], &[]).await?;
        }
        return Ok(());
    };
    let rows = sheet::content(tab)?;
    for row in &rows {
        // An order is named by its ID, which no product's SKU is likely to look like.
        if let Some(unknown) = row.requires.iter().find(|r| {
            !skus.contains(&r.as_str()) && !r.starts_with(crate::commerce::content::ORDER_PREFIX)
        }) {
            anyhow::bail!(
                "Content row {}: {unknown} is not a SKU in the Catalog or an order (ord_…)",
                row.row
            );
        }
    }
    let named = files::learn(
        app,
        source,
        store,
        &rows
            .iter()
            .flat_map(|r| files::wanted(&format!("Content row {}", r.row), &r.media))
            .collect::<Vec<_>>(),
    )
    .await?;
    let entries: Vec<_> = rows
        .into_iter()
        .map(|r| crate::commerce::content::Entry {
            date: r.date,
            requires: r.requires,
            title: r.title,
            text: r.text,
            media: r.media,
        })
        .collect();
    content::publish(app, store, &entries, &named).await
}
/// When Stor makes Google fetch rates again (seconds since CoinGecko priced them).
const RATE_REFRESH: i64 = 45 * 60;
/// The oldest rate a dollar price is converted with.
const RATE_AGE: i64 = 2 * 60 * 60;

pub fn delivery_aad(store: &StoreId, sku: &str, revision: i64) -> String {
    format!("stortop:v2:{}:product:{sku}:{revision}:delivery", store.0)
}

/// Replaces the live catalog with `products` in one transaction, and the Drive files they
/// name with `named`. Products no longer listed stay for their orders, hidden. Stock
/// can't drop below what is sold or held.
pub async fn publish(
    app: &App,
    store: &StoreId,
    products: &[Product],
    named: &[(String, File)],
) -> anyhow::Result<()> {
    crate::commerce::catalog::validate_products(products)?;
    let mut tx = crate::db::write(&app.db).await?;
    let revision: i64 = sqlx::query_scalar("SELECT revision+1 FROM stores WHERE id=?")
        .bind(&store.0)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE products SET active=0 WHERE store_id=?")
        .bind(&store.0)
        .execute(&mut *tx)
        .await?;
    for p in products {
        let committed: Option<i64> =
            sqlx::query_scalar("SELECT reserved+sold FROM products WHERE store_id=? AND sku=?")
                .bind(&store.0)
                .bind(&p.sku)
                .fetch_optional(&mut *tx)
                .await?;
        anyhow::ensure!(
            committed.is_none_or(|n| n <= p.quantity),
            "Catalog {}: Stock is below the {} already sold or in checkout",
            p.sku,
            committed.unwrap_or(0)
        );
        let sealed = seal(
            &app.master,
            delivery_aad(store, &p.sku, revision).as_bytes(),
            p.delivery.as_bytes(),
        )?;
        sqlx::query(
            "INSERT INTO products
             (store_id,sku,title,description,price,payments_json,images_json,capacity,
              delivery_ciphertext,source_revision,access,sale_from,sale_until,questions_json)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(store_id,sku) DO UPDATE SET title=excluded.title,price=excluded.price,
                 description=excluded.description,payments_json=excluded.payments_json,
                 images_json=excluded.images_json,capacity=excluded.capacity,
                 access=excluded.access,sale_from=excluded.sale_from,
                 sale_until=excluded.sale_until,questions_json=excluded.questions_json,
                 delivery_ciphertext=excluded.delivery_ciphertext,
                 source_revision=excluded.source_revision,active=1",
        )
        .bind(&store.0)
        .bind(&p.sku)
        .bind(&p.title)
        .bind(&p.description)
        .bind(&p.price)
        .bind(serde_json::to_string(&p.payments)?)
        .bind(serde_json::to_string(&p.images)?)
        .bind(p.quantity)
        .bind(sealed)
        .bind(revision)
        .bind(p.access.map(|a| a.to_string()))
        .bind(p.from)
        .bind(p.until)
        .bind(serde_json::to_string(&p.questions)?)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE stores SET revision=? WHERE id=?")
        .bind(revision)
        .bind(&store.0)
        .execute(&mut *tx)
        .await?;
    files::keep(&mut tx, store, "catalog", named).await?;
    tx.commit().await?;
    Ok(())
}
pub fn delivery(
    app: &App,
    store: &StoreId,
    r: &sqlx::sqlite::SqliteRow,
) -> anyhow::Result<zeroize::Zeroizing<Vec<u8>>> {
    open(
        &app.master,
        delivery_aad(store, r.get("sku"), r.get("source_revision")).as_bytes(),
        r.get("delivery_ciphertext"),
    )
}
