//! A store's source: where its merchant keeps the products, posts and settings, and where
//! Stor writes how the store is doing, its sales and who holds what. Google Sheets is
//! the one kind today. Another kind implements [`Source`] and nothing else changes.
pub mod access;
pub mod codes;
pub mod files;
pub mod google;
pub mod orders;
pub mod posts;
pub mod sheet;
pub mod sync;
use crate::{
    App,
    commerce::{
        access::Access,
        catalog::{Choice, Kind, Product, Timed},
        seats,
    },
    crypto::{open, seal},
    stores::StoreId,
};
use sheet::{Area, Cell, Role, Tab};
use sqlx::Row;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
};
pub use sync::sync;
use zeroize::Zeroizing;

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
    /// A tab Stor made or filled gets the looks of its role: colours, widths, notes on the
    /// names, lists to pick from. It changes no value.
    Format { tab: i64, role: &'static Role },
    /// A map Stor made as an example gets its looks: these cells merged, the places tinted.
    Map {
        tab: i64,
        merges: Vec<Area>,
        places: Vec<Area>,
    },
    /// A tab of statistics over the Orders tab (`orders` is its title).
    Stats { tab: i64, orders: String },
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

/// Where a store keeps its products, posts and settings. Implement it to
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

/// Prepares a source for a new store: proves edit access and adds the tabs it lacks, front
/// to back as the merchant sees them (Codes is optional and the merchant's). Tabs that are
/// there and filled in are kept as they are. The Payments the Wallet sends are written
/// over the tab's URL and KEY.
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
    if sheet::wants_content(&tabs, layout.store) {
        let rows = sheet::store_template(&sheet::sample_metadata(store));
        plan.place(layout.store, &sheet::STORE, rows);
    }
    // The samples name the sample sections, so they come and stay together.
    let samples = sheet::wants_content(&tabs, layout.products)
        && sheet::wants_content(&tabs, layout.posts)
        && sheet::wants_content(&tabs, layout.sections);
    if samples {
        plan.place(
            layout.sections,
            &sheet::SECTIONS,
            sheet::sections_template(),
        );
    }
    let products = if sheet::wants_content(&tabs, layout.products) {
        let rows = sheet::products_template(symbol.as_deref(), samples);
        let sold = Tab::of(0, sheet::render(&rows));
        plan.place(layout.products, &sheet::PRODUCTS, rows);
        // The maps the samples choose places on.
        for sample in &sheet::SAMPLE_MAPS {
            if sheet::titled(&tabs, sample.title).is_none() {
                plan.map(sample);
            }
        }
        sheet::products(&sold)
    } else {
        layout.products.map_or_else(
            || Err(sheet::PRODUCTS.wrong("missing")),
            |i| sheet::products(&tabs[i]),
        )
    };
    if sheet::wants_content(&tabs, layout.posts) {
        // A sample post is for members only when something makes one.
        let members = products.is_ok_and(|p| p.rows.iter().any(|p| p.kind == Kind::Subscription));
        plan.place(
            layout.posts,
            &sheet::POSTS,
            sheet::posts_template(crate::time::now(), members, samples),
        );
    }
    if layout.orders.is_none() {
        let orders = plan.add(&sheet::ORDERS, Vec::new());
        if layout.access.is_none() {
            plan.add(&sheet::ACCESS, Vec::new());
        }
        plan.stats(orders);
    } else if layout.access.is_none() {
        plan.add(&sheet::ACCESS, Vec::new());
    }
    if let Some(p) = payments {
        let rows = sheet::payments_template(&p.url, &p.key);
        plan.place(layout.payments, &sheet::PAYMENTS, rows);
    } else if sheet::wants_content(&tabs, layout.payments) {
        let rows = sheet::payments_template("", "");
        plan.place(layout.payments, &sheet::PAYMENTS, rows);
    }
    if sheet::wants_content(&tabs, layout.tokens) {
        let assets = view
            .as_ref()
            .map(crate::payroof::client::display_assets)
            .unwrap_or_default();
        plan.tokens(layout.tokens, &assets);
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
    /// `rows` in the tab that plays `role` (`found`), else in an empty one, else in a new
    /// one. In a tab that is there, they follow its own order of columns.
    fn place(&mut self, found: Option<usize>, role: &'static Role, rows: Vec<Vec<Cell>>) {
        let Some(i) = found.or_else(|| self.empty.next()) else {
            self.fresh(role, rows);
            return;
        };
        let tab = self.tabs[i].id;
        let rows = match self.tabs[i].rows.first() {
            Some(first) if found.is_some() => {
                let same = first
                    .iter()
                    .map(|name| name.trim())
                    .take(role.columns.len())
                    .eq(role.names());
                if same {
                    rows
                } else {
                    rows.into_iter()
                        .map(|row| sheet::arrange(first, role, row))
                        .collect()
                }
            }
            _ => {
                let title = self.title(role.title);
                self.changes.push(Change::Rename { tab, title });
                rows
            }
        };
        self.fill(tab, role, rows);
    }
    /// A new tab of `role` holding `rows`, its header first. Returns its ID.
    fn fresh(&mut self, role: &'static Role, rows: Vec<Vec<Cell>>) -> i64 {
        let (tab, title) = (self.id(), self.title(role.title));
        self.changes.push(Change::Add { tab, title });
        self.fill(tab, role, rows);
        tab
    }
    /// A new tab of `role`, `rows` under its header. Returns its ID.
    fn add(&mut self, role: &'static Role, rows: Vec<Vec<Cell>>) -> i64 {
        let mut all = sheet::empty_template(role);
        all.extend(rows);
        self.fresh(role, all)
    }
    fn fill(&mut self, tab: i64, role: &'static Role, rows: Vec<Vec<Cell>>) {
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column: 0,
            rows,
        });
        self.changes.push(Change::Format { tab, role });
    }
    /// The title the tab added as `tab` got.
    fn named(&self, tab: i64) -> String {
        self.changes
            .iter()
            .find_map(|c| match c {
                Change::Add { tab: t, title } if *t == tab => Some(title.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }
    /// A new tab with an example of a map, under its own title, which products name.
    fn map(&mut self, sample: &sheet::SampleMap) {
        let (tab, title) = (self.id(), sample.title.to_string());
        self.titles.push(title.to_lowercase());
        self.changes.push(Change::Add { tab, title });
        self.changes.push(Change::Write {
            tab,
            row: 0,
            column: 0,
            rows: sample.cells(),
        });
        self.changes.push(Change::Map {
            tab,
            merges: sample.merges(),
            places: sample.places(),
        });
    }
    /// A Tokens tab listing `assets`.
    fn tokens(&mut self, found: Option<usize>, assets: &[serde_json::Value]) {
        self.place(found, &sheet::TOKENS, sheet::tokens_template(assets));
    }
    /// A Stats tab charting the Orders tab added as `orders`.
    fn stats(&mut self, orders: i64) {
        let orders = self.named(orders);
        let (tab, title) = (self.id(), self.title("Stats"));
        self.changes.push(Change::Add { tab, title });
        self.changes.push(Change::Stats { tab, orders });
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

/// Rows of `role` as Stor makes them, put in the order of the columns of `tab` as it is now.
/// A tab without a column Stor needs there takes none: they wait until it is put right.
async fn arranged(
    source: &dyn Source,
    id: &str,
    tab: i64,
    role: &'static Role,
    rows: Vec<Vec<Cell>>,
) -> anyhow::Result<Vec<Vec<Cell>>> {
    let first = Tab::of(tab, source.rows(id, tab, 0, 1).await?);
    anyhow::ensure!(first.plays(role), "the {} tab lost its header", role.title);
    first.table(role)?;
    Ok(rows
        .into_iter()
        .map(|row| sheet::arrange(&first.rows[0], role, row))
        .collect())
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

/// What a product's files are sealed to: its store, itself and the reading they came with.
fn files_aad(store: &StoreId, sku: &str, revision: i64) -> String {
    format!("stortop:v1:{}:product:{sku}:{revision}:files", store.0)
}
pub fn delivery_aad(store: &StoreId, sku: &str, revision: i64) -> String {
    format!("stortop:v1:{}:product:{sku}:{revision}:delivery", store.0)
}

/// More is sold or in checkout than the sheet now says there is.
#[derive(Debug)]
pub struct Oversold {
    pub sku: String,
    pub committed: i64,
}
impl std::fmt::Display for Oversold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Stock is below the {} already sold or in checkout",
            self.committed
        )
    }
}
impl std::error::Error for Oversold {}

/// Replaces the live products with `products`, in this order, in one transaction, and the
/// Drive files they name with `named`. Products no longer listed stay for their orders,
/// hidden, and posts' own products are left to [`posts::publish`]. Stock can't drop below
/// what is sold or held ([`Oversold`]).
pub async fn publish(
    app: &App,
    store: &StoreId,
    products: &[Product],
    named: &[(String, File)],
) -> anyhow::Result<()> {
    let mut tx = crate::db::write(&app.db).await?;
    list(app, &mut tx, store, products, false).await?;
    files::keep(&mut tx, store, "products", named).await?;
    tx.commit().await?;
    Ok(())
}
/// Makes `products` the ones of their sort on sale: posts' own, or all others. What didn't
/// change is left as it is, so a sheet read every other minute costs nothing.
async fn list(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    products: &[Product],
    posts: bool,
) -> anyhow::Result<()> {
    crate::commerce::catalog::validate_products(products)?;
    let revision: i64 =
        sqlx::query_scalar("UPDATE stores SET revision=revision+1 WHERE id=? RETURNING revision")
            .bind(&store.0)
            .fetch_one(&mut **tx)
            .await?;
    let kept: HashMap<String, sqlx::sqlite::SqliteRow> = sqlx::query(
        "SELECT sku,active,digest,reserved,sold,(kind='post')=?2 AS ours FROM products
         WHERE store_id=?1 AND block=''",
    )
    .bind(&store.0)
    .bind(posts)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| (r.get("sku"), r))
    .collect();
    let mut listed: HashSet<&str> = HashSet::new();
    let mut position = 0;
    for p in products {
        for row in rows(p) {
            position += 1;
            listed.insert(row.sku);
            let known = kept.get(row.sku);
            if let (Some(quantity), Some(known)) = (row.quantity, known) {
                // The holders of a product with a period are counted, not what it sold:
                // fewer Seats than that only means no new ones.
                let ends = row.access.is_some_and(|a| a.is_period());
                let committed =
                    known.get::<i64, _>("reserved") + if ends { 0 } else { known.get("sold") };
                if committed > quantity {
                    return Err(Oversold {
                        sku: p.sku.clone(),
                        committed,
                    }
                    .into());
                }
            }
            let digest = row.digest(app, position)?;
            if known.is_some_and(|r| {
                r.get::<bool, _>("active")
                    && r.get::<Option<&[u8]>, _>("digest") == Some(digest.as_slice())
            }) {
                continue;
            }
            row.write(app, tx, store, (position, revision), &digest)
                .await?;
        }
        price(tx, store, p).await?;
        seats::publish(tx, store, &p.sku, &p.blocks).await?;
        if let Some(grid) = &p.grid {
            sqlx::query(
                "INSERT INTO maps(store_id,sku,grid_json) VALUES(?,?,?)
                 ON CONFLICT(store_id,sku) DO UPDATE SET grid_json=excluded.grid_json
                 WHERE grid_json<>excluded.grid_json",
            )
            .bind(&store.0)
            .bind(&p.sku)
            .bind(grid)
            .execute(&mut **tx)
            .await?;
        }
    }
    for (sku, known) in &kept {
        if known.get("active") && known.get("ours") && !listed.contains(sku.as_str()) {
            // The seats of its blocks go with it.
            sqlx::query(
                "UPDATE products SET active=0 WHERE store_id=?1 AND (sku=?2 OR parent=?2 AND block<>'')",
            )
            .bind(&store.0)
            .bind(sku)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}
/// The prices of a product. One no longer used stays, for the bags that hold it.
async fn price(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    p: &Product,
) -> anyhow::Result<()> {
    for (position, tier) in p.tiers.iter().enumerate() {
        sqlx::query(
            "INSERT INTO prices(store_id,sku,tier,position,price,amount,payments_json)
             VALUES(?,?,?,?,?,?,?)
             ON CONFLICT(store_id,sku,tier) DO UPDATE SET position=excluded.position,
                 price=excluded.price,amount=excluded.amount,payments_json=excluded.payments_json
             WHERE position<>excluded.position OR price<>excluded.price
                OR payments_json<>excluded.payments_json",
        )
        .bind(&store.0)
        .bind(&p.sku)
        .bind(&tier.name)
        .bind(position as i64)
        .bind(&tier.price)
        .bind(&tier.amount)
        .bind(serde_json::to_string(&tier.payments)?)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
/// A row of `products`: a product, or one of its choices.
struct Listed<'a> {
    product: &'a Product,
    sku: &'a str,
    choice: Option<&'a Choice>,
    quantity: Option<i64>,
    access: Option<Access>,
}
/// Whether a product is bought by one of its choices.
fn chosen(p: &Product) -> bool {
    !p.choices.is_empty() || !p.blocks.is_empty()
}
fn rows(p: &Product) -> impl Iterator<Item = Listed<'_>> {
    std::iter::once(Listed {
        product: p,
        sku: &p.sku,
        choice: None,
        // What there is of it is told by its choices.
        quantity: p.quantity.filter(|_| !chosen(p)),
        access: p.access,
    })
    .chain(p.choices.iter().map(move |c| Listed {
        product: p,
        sku: &c.sku,
        choice: Some(c),
        quantity: c.quantity,
        access: c.access,
    }))
}
impl Listed<'_> {
    fn title(&self) -> String {
        match self.choice {
            Some(choice) => format!("{} · {}", self.product.title, choice.name),
            None => self.product.title.clone(),
        }
    }
    /// Keyed, because it covers the delivery, which may be a guessable code.
    fn digest(&self, app: &App, position: i64) -> anyhow::Result<Vec<u8>> {
        let p = self.product;
        let own = self.choice.is_none().then_some((
            &p.description,
            (&p.details, p.held_at, p.own_addresses),
            (p.from, p.until),
            &p.questions,
            &p.images,
            (p.delivery.as_str(), &p.files),
            (p.grid.is_some(), p.timed, chosen(p)),
            (&p.sections, &p.slug, &p.tags, &p.goal),
        ));
        let choice = self
            .choice
            .map(|c| (&p.sku, &c.name, &c.note, &c.tier, c.until));
        let what = Zeroizing::new(serde_json::to_vec(&(
            position,
            p.kind,
            self.title(),
            self.quantity,
            self.access,
            choice,
            own,
        ))?);
        Ok(crate::crypto::keyed_hash(
            &app.master,
            "stortop:v1:product-digest",
            &what,
        ))
    }
    async fn write(
        &self,
        app: &App,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        store: &StoreId,
        (position, revision): (i64, i64),
        digest: &[u8],
    ) -> anyhow::Result<()> {
        let p = self.product;
        let own = self.choice.is_none();
        // What the product says of itself is on its own row alone.
        let sealed = if own {
            seal(
                &app.master,
                delivery_aad(store, &p.sku, revision).as_bytes(),
                p.delivery.as_bytes(),
            )?
        } else {
            String::new()
        };
        let files = if own && !p.files.is_empty() {
            Some(seal(
                &app.master,
                files_aad(store, &p.sku, revision).as_bytes(),
                &serde_json::to_vec(&p.files)?,
            )?)
        } else {
            None
        };
        let list = |json: serde_json::Result<String>| if own { json } else { Ok("[]".into()) };
        sqlx::query(
            "INSERT INTO products
             (store_id,sku,kind,parent,name,note,choice,tier,position,title,description,held_at,
              details_json,address,images_json,capacity,delivery_ciphertext,source_revision,
              access,sale_from,sale_until,questions_json,digest,sections_json,section,slug,tags_json,goal_json,
              files_ciphertext)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(store_id,sku) DO UPDATE SET kind=excluded.kind,parent=excluded.parent,
                 name=excluded.name,note=excluded.note,choice=excluded.choice,
                 tier=excluded.tier,position=excluded.position,title=excluded.title,
                 description=excluded.description,held_at=excluded.held_at,
                 details_json=excluded.details_json,address=excluded.address,
                 images_json=excluded.images_json,capacity=excluded.capacity,
                 access=excluded.access,sale_from=excluded.sale_from,
                 sale_until=excluded.sale_until,questions_json=excluded.questions_json,
                 delivery_ciphertext=excluded.delivery_ciphertext,
                 source_revision=excluded.source_revision,digest=excluded.digest,
                 sections_json=excluded.sections_json,section=excluded.section,
                 slug=excluded.slug,tags_json=excluded.tags_json,
                 goal_json=excluded.goal_json,files_ciphertext=excluded.files_ciphertext,active=1",
        )
        .bind(&store.0)
        .bind(self.sku)
        .bind(p.kind.name())
        .bind(self.choice.map(|_| &p.sku))
        .bind(self.choice.map_or("", |c| &c.name))
        .bind(self.choice.map_or("", |c| &c.note))
        .bind(
            match (own && chosen(p), p.timed) {
                (true, Some(Timed::Hours)) => "hours",
                (true, Some(Timed::Nights)) => "nights",
                (true, None) if p.grid.is_some() => "map",
                (true, None) => "options",
                (false, _) => "",
            },
        )
        .bind(self.choice.map_or("", |c| &c.tier))
        .bind(position)
        .bind(self.title())
        .bind(if own { p.description.as_str() } else { "" })
        .bind(p.held_at.filter(|_| own))
        .bind(list(serde_json::to_string(&p.details))?)
        .bind(if p.own_addresses { "order" } else { "product" })
        .bind(list(serde_json::to_string(&p.images))?)
        .bind(self.quantity)
        .bind(sealed)
        .bind(revision)
        .bind(self.access.map(|a| a.to_string()))
        .bind(p.from.filter(|_| own))
        .bind(match self.choice {
            Some(choice) => choice.until,
            None => p.until,
        })
        .bind(list(serde_json::to_string(&p.questions))?)
        .bind(digest)
        .bind(list(serde_json::to_string(&p.sections))?)
        .bind(p.sections.first().filter(|_| own).map_or("", |s| s))
        .bind(if own { p.slug.as_str() } else { "" })
        .bind(list(serde_json::to_string(&p.tags))?)
        .bind(
            p.goal
                .as_ref()
                .filter(|_| own)
                .map(serde_json::to_string)
                .transpose()?,
        )
        .bind(files)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}
/// The media references of a product's files, from a row that has some.
pub fn files_of(
    app: &App,
    store: &StoreId,
    r: &sqlx::sqlite::SqliteRow,
) -> anyhow::Result<Vec<String>> {
    let plain = open(
        &app.master,
        files_aad(store, r.get("sku"), r.get("source_revision")).as_bytes(),
        r.get("files_ciphertext"),
    )?;
    Ok(serde_json::from_slice(&plain)?)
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
