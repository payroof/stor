//! The catalog as the source describes it, and how prices become exact payment amounts.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// A price option. In catalogs (CSV, Google Sheets) and storage the amount is a decimal
/// in the token's unit, as the merchant wrote it ("0.001"). What `persisted_payments`
/// returns, and everything after it, holds the exact smallest-unit integer.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Payment {
    pub asset: String,
    pub amount: String,
}
/// Token decimals by asset ID, as the store's payment connection reports them.
pub type Decimals = BTreeMap<String, u32>;
/// A catalog amount: a positive plain decimal, like "25", "0.5" or "0.001".
pub fn valid_amount(s: &str) -> bool {
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    s.len() <= 80
        && !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && (whole == "0" || !whole.starts_with('0'))
        && s.contains('.') != fraction.is_empty()
        && fraction.len() <= 36
        && fraction.bytes().all(|b| b.is_ascii_digit())
        && s.bytes().any(|b| (b'1'..=b'9').contains(&b))
}
/// The exact smallest-unit integer of a catalog amount: ("0.001", 18) is
/// "1000000000000000". Never rounds: more decimal places than the token has fails.
pub fn atomic_amount(s: &str, decimals: u32) -> anyhow::Result<String> {
    anyhow::ensure!(valid_amount(s), "invalid amount");
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    let fraction = fraction.trim_end_matches('0');
    anyhow::ensure!(fraction.len() <= decimals as usize, "amount too precise");
    let digits = format!("{whole}{fraction:0<width$}", width = decimals as usize);
    let digits = digits.trim_start_matches('0');
    let n = super::amount::atomic(if digits.is_empty() { "0" } else { digits })?;
    anyhow::ensure!(n > num_bigint::BigUint::default(), "invalid amount");
    Ok(n.to_string())
}
/// Most payment options one product resolves to (one per token and network).
pub const MAX_OPTIONS: usize = 32;
/// A price as the merchant writes it: an amount and a unit, `25 USD` or `25 USDC`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Price {
    pub amount: String,
    /// `USD`, or a token as the Tokens tab names it.
    pub unit: String,
}
impl Price {
    fn usd(&self) -> bool {
        self.unit.eq_ignore_ascii_case("USD")
    }
    /// How a buyer reads it: `$25`, `25 USDC`.
    pub fn label(&self) -> String {
        if self.usd() {
            format!("${}", self.amount)
        } else {
            format!("{} {}", self.amount, self.unit)
        }
    }
}
/// A token the store accepts: a row of the Tokens tab, joined with what the payment
/// server says about its asset.
#[derive(Clone, Debug)]
pub struct Token {
    pub symbol: String,
    pub asset: String,
    pub decimals: u32,
    /// US dollars per whole token. Without one, the token takes only prices in itself.
    pub rate: Option<f64>,
}
/// A Price cell: one price per line (or separated by commas), like `25 USD` or
/// `25 USDC` and `0.01 ETH` on two lines.
pub fn prices(cell: &str) -> anyhow::Result<Vec<Price>> {
    let mut prices = Vec::new();
    for part in cell
        .split([',', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let (amount, unit) = part
            .split_once(char::is_whitespace)
            .ok_or_else(|| anyhow::anyhow!("write a price as amount and unit, like 25 USD"))?;
        let unit = unit.trim();
        anyhow::ensure!(
            valid_amount(amount),
            "{amount} is not an amount. Write it like 25 or 0.01"
        );
        anyhow::ensure!(
            (1..=16).contains(&unit.len())
                && unit
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            "{unit} is not USD or a token"
        );
        anyhow::ensure!(
            !prices
                .iter()
                .any(|p: &Price| p.unit.eq_ignore_ascii_case(unit)),
            "{unit} is priced twice"
        );
        prices.push(Price {
            amount: amount.into(),
            unit: unit.into(),
        });
    }
    anyhow::ensure!(!prices.is_empty(), "add a price, like 25 USD");
    Ok(prices)
}
/// The payment options of a product's prices. A token price (`25 USDC`) is that amount
/// of every Tokens row with that name, one per network. A dollar price (`25 USD`) is
/// worth that much in every other token with a rate. A token priced in itself keeps
/// that price.
pub fn resolve(prices: &[Price], tokens: &[Token]) -> anyhow::Result<Vec<Payment>> {
    let mut options = Vec::new();
    let (dollars, fixed): (Vec<&Price>, Vec<&Price>) = prices.iter().partition(|p| p.usd());
    for price in fixed {
        let mut found = false;
        for token in tokens
            .iter()
            .filter(|t| t.symbol.eq_ignore_ascii_case(&price.unit))
        {
            atomic_amount(&price.amount, token.decimals).map_err(|_| {
                anyhow::anyhow!(
                    "{} has more decimals than {} has",
                    price.label(),
                    token.symbol
                )
            })?;
            options.push(Payment {
                asset: token.asset.clone(),
                amount: price.amount.clone(),
            });
            found = true;
        }
        anyhow::ensure!(found, "{} is not in the Tokens tab", price.unit);
    }
    if let Some(price) = dollars.first() {
        let usd: f64 = price.amount.parse()?;
        let mut found = false;
        for token in tokens {
            let Some(rate) = token.rate else { continue };
            found = true;
            if !options.iter().any(|o: &Payment| o.asset == token.asset) {
                options.push(Payment {
                    asset: token.asset.clone(),
                    amount: in_token(usd, rate, token.decimals),
                });
            }
        }
        anyhow::ensure!(found, "no token in the Tokens tab has a USD rate");
    }
    anyhow::ensure!(
        options.len() <= MAX_OPTIONS,
        "more than {MAX_OPTIONS} payment options"
    );
    Ok(options)
}
/// Dollars in a token at `rate`, rounded up to six significant digits (never more
/// decimals than the token has): $25 at 4012.5 is 0.00623053 ETH.
pub fn in_token(usd: f64, rate: f64, decimals: u32) -> String {
    let value = usd / rate;
    let places = (5 - value.log10().floor() as i32).clamp(0, decimals as i32);
    let scale = 10f64.powi(places);
    // A hair under the exact product, so 6.25 stays 6.25 instead of 6.250001.
    let units = (value * scale * (1.0 - 1e-12)).ceil();
    let text = format!("{:.*}", places as usize, units / scale);
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text
    };
    if valid_amount(&text) {
        text
    } else {
        // Smaller than the token's smallest unit: one unit.
        format!("0.{}1", "0".repeat(decimals.saturating_sub(1) as usize))
    }
}
/// Stored options with exact integer amounts. An option whose token decimals aren't
/// known (no payment connection yet) or can't hold its amount exactly is left out.
pub fn persisted_payments(raw: &str, decimals: &Decimals) -> anyhow::Result<Vec<Payment>> {
    let payments: Vec<Payment> = serde_json::from_str(raw)?;
    anyhow::ensure!(
        (1..=MAX_OPTIONS).contains(&payments.len()),
        "invalid persisted payment count"
    );
    let mut assets = BTreeSet::new();
    let mut exact = Vec::new();
    for p in &payments {
        asset(&p.asset)?;
        anyhow::ensure!(
            assets.insert(&p.asset) && valid_amount(&p.amount),
            "invalid persisted payment"
        );
        if let Some(amount) = decimals
            .get(&p.asset)
            .and_then(|d| atomic_amount(&p.amount, *d).ok())
        {
            exact.push(Payment {
                asset: p.asset.clone(),
                amount,
            });
        }
    }
    Ok(exact)
}
/// What a product is. It decides how the storefront lays it out and speaks of it, and
/// nothing about how it is paid, granted or delivered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Anything counted in units: a shelf of cards.
    #[default]
    Goods,
    /// An app, a plugin, a game: a page that presents it, and sells it.
    Software,
    /// A file to keep: a book, music, a template.
    Download,
    /// A membership or a plan: access for a period.
    Subscription,
    /// Work done for the buyer, or time with someone.
    Service,
    /// A room, a court, a tool, an hour of someone: taken for a time of its own.
    Booking,
    /// Entry to an event, with a seat or without.
    Ticket,
    /// A place one or a few hold for a while: an ad, a sponsor's spot, a desk.
    Slot,
    /// A gift with nothing owed.
    Donation,
    /// A goal that many pay toward, for a reward or without one.
    Campaign,
    /// One post of the Posts tab, bought for good. Not a Type: a post's Price makes it.
    Post,
}
impl Kind {
    /// What the Type column takes.
    pub const NAMES: [&str; 10] = [
        "goods",
        "software",
        "download",
        "subscription",
        "service",
        "booking",
        "ticket",
        "slot",
        "donation",
        "campaign",
    ];
    const TYPES: [Kind; 10] = [
        Kind::Goods,
        Kind::Software,
        Kind::Download,
        Kind::Subscription,
        Kind::Service,
        Kind::Booking,
        Kind::Ticket,
        Kind::Slot,
        Kind::Donation,
        Kind::Campaign,
    ];
    pub fn name(self) -> &'static str {
        Self::TYPES
            .iter()
            .position(|kind| *kind == self)
            .map_or("post", |at| Self::NAMES[at])
    }
    /// A Type cell. Left empty, it is what the product's access says of it.
    pub fn parse(cell: &str, access: Option<super::access::Access>) -> anyhow::Result<Self> {
        if cell.is_empty() {
            return Ok(match access {
                Some(access) if access.is_period() => Self::Subscription,
                Some(_) => Self::Software,
                None => Self::Goods,
            });
        }
        let kind = Self::NAMES
            .iter()
            .position(|name| cell.eq_ignore_ascii_case(name))
            .map(|at| Self::TYPES[at])
            .ok_or_else(|| anyhow::anyhow!("Type must be one of {}", Self::NAMES.join(", ")))?;
        anyhow::ensure!(
            !matches!(kind, Self::Subscription | Self::Slot)
                || access.is_some_and(|a| a.is_period()),
            "a {} needs a Duration that ends, like 1 month",
            kind.name()
        );
        Ok(kind)
    }
    /// Whether what is paid is given, not owed for: its quantity is how much, not how many
    /// things are delivered.
    pub fn gift(self) -> bool {
        matches!(self, Self::Donation | Self::Campaign)
    }
    /// The kind a stored product has.
    pub fn stored(name: &str) -> Self {
        Self::NAMES
            .iter()
            .position(|known| *known == name)
            .map_or(Self::Post, |at| Self::TYPES[at])
    }
}
/// Store presentation, from the source's Store tab.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub title: String,
    pub description: String,
    pub website: Option<String>,
    /// Custom CSS, from the Style cell without its leading theme word.
    pub style: String,
    /// `auto` (the visitor's system and toggle), or `light` or `dark` (forced).
    pub theme: String,
    /// The section that is the front page, by its slug. Empty: the first.
    pub home: String,
}
/// Splits a Style cell into its theme and CSS. A first word of `light`, `dark` or
/// `auto` (any case) is the theme and the rest is CSS. Otherwise the whole cell is CSS
/// and the theme is `auto`.
pub fn split_style(cell: &str) -> (&'static str, String) {
    let cell = cell.trim();
    let (word, rest) = cell.split_once(char::is_whitespace).unwrap_or((cell, ""));
    for theme in ["light", "dark", "auto"] {
        if word.eq_ignore_ascii_case(theme) {
            return (theme, rest.trim().to_string());
        }
    }
    ("auto", cell.to_string())
}
impl Metadata {
    /// A new store is titled with its address until its Store tab is read.
    pub fn new(slug: &str) -> Self {
        Self {
            title: slug.into(),
            description: String::new(),
            website: None,
            style: String::new(),
            theme: "auto".into(),
            home: String::new(),
        }
    }
}
/// One Products row, its payment options resolved against the payment server's tokens.
#[derive(Clone, Default)]
pub struct Product {
    pub sku: String,
    pub kind: Kind,
    /// The sections it is in, by slug. Its address begins with the first.
    pub sections: Vec<String>,
    /// What its address ends with.
    pub slug: String,
    /// What it is found by within them.
    pub tags: Vec<String>,
    pub title: String,
    pub description: String,
    /// What it costs: one tier for a product sold one way. One with choices has a tier for
    /// each price among them, and starts with the lowest under the name `""`.
    pub tiers: Vec<Tier>,
    /// How many are sold in all, or with an access period, how many keys may hold it at
    /// once. None: no limit. With choices, each of them says so itself.
    pub quantity: Option<i64>,
    /// What buying it grants the order's access key (with choices, what the first does).
    pub access: Option<super::access::Access>,
    /// The ways it is sold: options, places on a map, or times.
    pub choices: Vec<Choice>,
    /// The blocks of seats on its map.
    pub blocks: Vec<super::seats::Block>,
    /// How the places are laid out, or how long the times are (JSON).
    pub grid: Option<String>,
    /// The choices are times, or nights.
    pub timed: Option<Timed>,
    /// How much a campaign is to raise, in the unit all its prices are in.
    pub goal: Option<Price>,
    /// When it takes place: a wall clock's time as written, no time zone.
    pub held_at: Option<i64>,
    pub details: Vec<Detail>,
    /// Each order is paid to an address of its own, not to the product's.
    pub own_addresses: bool,
    /// The sale window (Unix seconds). Before `from` the product is listed but can't be
    /// bought. From `until` on it is not listed.
    pub from: Option<i64>,
    pub until: Option<i64>,
    /// What the buyer answers before the product goes in the bag.
    pub questions: Vec<super::ask::Question>,
    pub images: Vec<String>,
    pub delivery: zeroize::Zeroizing<String>,
    /// The files its buyers open or download, as media references.
    pub files: Vec<String>,
}
/// What the times of a product are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Timed {
    Hours,
    Nights,
}
/// A price of a product, by the name its choices refer to it by.
#[derive(Clone, Debug, PartialEq)]
pub struct Tier {
    pub name: String,
    /// The first price as written, for display: `$25`, `25 USDC`.
    pub price: String,
    /// The amount of that price, in its unit.
    pub amount: String,
    pub payments: Vec<Payment>,
}
/// One way a product is sold: an option, a place on its map, or a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Its own SKU: the product's, `~` and a code made of its name ([`choice_sku`]).
    pub sku: String,
    pub name: String,
    pub note: String,
    /// The [`Tier`] it is sold at.
    pub tier: String,
    pub quantity: Option<i64>,
    pub access: Option<super::access::Access>,
    /// When it can no longer be bought (Unix seconds): a time that has come.
    pub until: Option<i64>,
}
/// A line of what else is to know of a product: `Where: Main hall`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub name: String,
    pub value: String,
}
/// Most options a product has, places a map has, and choices all products of a store have.
pub const OPTIONS_MAX: usize = 30;
pub const PLACES_MAX: usize = 2_000;
pub const CHOICES_MAX: usize = 5_000;
/// Longest SKU of a product with choices: the rest of 64 is for theirs.
pub const PARENT_SKU_MAX: usize = 40;
/// Longest name of a choice, and note on a place, in characters.
pub const NAME_MAX: usize = 60;
pub const NOTE_MAX: usize = 200;
/// The SKU of a product's choice, made of its name alone, so a sold seat stays sold
/// wherever its cell is moved. A name that doesn't fit an address gets a code of its hash.
pub fn choice_sku(product: &str, name: &str) -> String {
    const LONGEST: usize = 64 - PARENT_SKU_MAX - 1;
    let plain = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " -._:,/()'\"".contains(c));
    let code: String = name
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if plain && (1..=LONGEST).contains(&code.len()) {
        format!("{product}~{code}")
    } else {
        format!(
            "{product}~{}",
            hex::encode(&crate::crypto::hash_bytes(name.as_bytes())[..6])
        )
    }
}
/// The lowest of several prices, by their first amounts when all are in one unit, else the
/// first of them.
pub fn lowest(prices: &[&Price]) -> usize {
    let amount = |price: &Price| price.amount.parse::<f64>().unwrap_or(f64::MAX);
    let Some(first) = prices.first() else {
        return 0;
    };
    if !prices
        .iter()
        .all(|p| p.unit.eq_ignore_ascii_case(&first.unit))
    {
        return 0;
    }
    let mut best = 0;
    for (at, price) in prices.iter().enumerate() {
        if amount(price) < amount(prices[best]) {
            best = at;
        }
    }
    best
}
/// Most files a product delivers.
pub const FILES_MAX: usize = 30;
/// Most tags a product has, and the longest, in characters.
pub const TAGS_MAX: usize = 10;
pub const TAG_MAX: usize = 30;
pub const MAX_IMAGES: usize = crate::media::IMAGES_MAX;
/// Product images: up to five Google Drive files or HTTPS links, separated by spaces,
/// commas or new lines. They are kept as [`crate::media::Reference`]s.
pub fn images(cell: &str) -> anyhow::Result<Vec<String>> {
    Ok(crate::media::parse(cell, MAX_IMAGES)?
        .iter()
        .map(ToString::to_string)
        .collect())
}
pub fn asset(s: &str) -> anyhow::Result<String> {
    let (chain, asset) = s
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("invalid asset"))?;
    let id: u64 = chain
        .strip_prefix("eip155:")
        .ok_or_else(|| anyhow::anyhow!("unsupported family"))?
        .parse()?;
    anyhow::ensure!(id > 0 && chain == format!("eip155:{id}"), "invalid chain");
    if let Some(contract) = asset.strip_prefix("erc20:") {
        anyhow::ensure!(
            contract.len() == 42
                && contract.starts_with("0x")
                && contract[2..].bytes().all(|b| b.is_ascii_hexdigit())
                && contract == contract.to_ascii_lowercase(),
            "invalid contract"
        );
    } else {
        let n: u32 = asset
            .strip_prefix("slip44:")
            .ok_or_else(|| anyhow::anyhow!("unsupported asset"))?
            .parse()?;
        anyhow::ensure!(asset == format!("slip44:{n}"), "invalid native asset");
    }
    Ok(chain.into())
}
/// Store presentation: a title, and bounded description, website and style.
pub fn validate_metadata(metadata: &Metadata) -> anyhow::Result<()> {
    anyhow::ensure!(
        !metadata.title.trim().is_empty()
            && metadata.title.len() <= 200
            && metadata.description.len() <= 4000
            && metadata.style.len() <= 65536
            && ["auto", "light", "dark"].contains(&metadata.theme.as_str()),
        "invalid metadata"
    );
    if let Some(w) = &metadata.website {
        let u = url::Url::parse(w)?;
        anyhow::ensure!(
            u.scheme() == "https" && u.username().is_empty() && u.password().is_none(),
            "invalid website URL"
        );
    }
    Ok(())
}
pub fn valid_sku(sku: &str) -> bool {
    !sku.is_empty()
        && sku.len() <= 64
        && sku
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}
/// SKUs that mean something else in a post's Access: words, and orders by their prefix.
pub fn reserved_sku(sku: &str) -> bool {
    ["free", "members"]
        .iter()
        .any(|word| sku.eq_ignore_ascii_case(word))
        || sku.starts_with(super::posts::ORDER_PREFIX)
}
/// Longest Title of a product and its Description, in characters, and its Delivery, in
/// bytes.
pub const TITLE_MAX: usize = 200;
pub const DESCRIPTION_MAX: usize = 10_000;
pub const DELIVERY_MAX: usize = 65_536;
/// Most units a product's Stock (or Seats) counts.
pub const QUANTITY_MAX: i64 = 1_000_000;
/// A complete catalog snapshot: at most 1000 products and [`CHOICES_MAX`] choices, all
/// with unique SKUs.
pub fn validate_products(products: &[Product]) -> anyhow::Result<()> {
    anyhow::ensure!(products.len() <= 1000, "more than 1000 products");
    anyhow::ensure!(
        products.iter().map(|p| p.choices.len()).sum::<usize>() <= CHOICES_MAX,
        "more than {CHOICES_MAX} options and places in all products"
    );
    let count = |quantity: Option<i64>| quantity.is_none_or(|n| (0..=QUANTITY_MAX).contains(&n));
    let mut skus = BTreeSet::new();
    for p in products {
        anyhow::ensure!(
            valid_sku(&p.sku)
                && skus.insert(p.sku.as_str())
                && !p.title.is_empty()
                && p.title.chars().count() <= TITLE_MAX
                && p.description.chars().count() <= DESCRIPTION_MAX
                && p.delivery.len() <= DELIVERY_MAX
                && count(p.quantity)
                && p.images.len() <= MAX_IMAGES
                && p.files.len() <= FILES_MAX
                && p.tags.len() <= TAGS_MAX
                && (p.sections.is_empty() || super::pages::valid_end(&p.slug))
                && p.questions.len() <= super::ask::MAX_QUESTIONS
                && p.from.zip(p.until).is_none_or(|(from, until)| until > from),
            "invalid product {}",
            p.sku
        );
        for choice in &p.choices {
            anyhow::ensure!(
                valid_sku(&choice.sku)
                    && count(choice.quantity)
                    && p.tiers.iter().any(|t| t.name == choice.tier),
                "invalid choice {}",
                choice.sku
            );
            anyhow::ensure!(
                skus.insert(choice.sku.as_str()),
                "{} is the SKU of two things",
                choice.sku
            );
        }
        for block in &p.blocks {
            anyhow::ensure!(
                p.tiers.iter().any(|t| t.name == block.tier),
                "invalid block {}",
                block.name
            );
        }
        anyhow::ensure!(
            p.tiers.iter().filter(|t| t.name.is_empty()).count() == 1,
            "invalid price of {}",
            p.sku
        );
        for option in p.tiers.iter().map(|tier| &tier.payments) {
            let mut assets = BTreeSet::new();
            anyhow::ensure!(
                (1..=MAX_OPTIONS).contains(&option.len()),
                "invalid payment count"
            );
            for payment in option {
                asset(&payment.asset)?;
                anyhow::ensure!(
                    assets.insert(&payment.asset) && valid_amount(&payment.amount),
                    "invalid payment"
                );
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod amount_tests {
    use super::*;
    #[test]
    fn catalog_amounts_are_exact_decimals() {
        assert_eq!(atomic_amount("0.001", 18).unwrap(), "1000000000000000");
        assert_eq!(atomic_amount("25", 6).unwrap(), "25000000");
        assert_eq!(atomic_amount("1.50", 2).unwrap(), "150");
        assert_eq!(atomic_amount("0.000001", 6).unwrap(), "1");
        assert_eq!(atomic_amount("7", 0).unwrap(), "7");
        // Never rounded: more places than the token has is refused.
        assert!(atomic_amount("0.0000001", 6).is_err());
        assert!(atomic_amount("1.5", 0).is_err());
        for bad in [
            "", "0", "0.0", "01", "1.", ".5", "-1", "1e3", " 1", "1,5", "0x10",
        ] {
            assert!(!valid_amount(bad), "{bad:?}");
            assert!(atomic_amount(bad, 18).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn stored_options_become_integers_only_with_known_decimals() {
        let raw = r#"[{"asset":"eip155:1/slip44:60","amount":"0.5"},{"asset":"eip155:8453/slip44:60","amount":"1"}]"#;
        let decimals = Decimals::from([("eip155:1/slip44:60".to_string(), 18)]);
        let exact = persisted_payments(raw, &decimals).unwrap();
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].amount, "500000000000000000");
        assert!(
            persisted_payments(raw, &Decimals::new())
                .unwrap()
                .is_empty()
        );
        assert!(
            persisted_payments(
                r#"[{"asset":"eip155:1/slip44:60","amount":"01"}]"#,
                &decimals
            )
            .is_err()
        );
    }
}
#[cfg(test)]
mod price_tests {
    use super::*;
    fn token(symbol: &str, asset: &str, decimals: u32, rate: Option<f64>) -> Token {
        Token {
            symbol: symbol.into(),
            asset: asset.into(),
            decimals,
            rate,
        }
    }
    #[test]
    fn prices_are_amounts_with_units() {
        assert_eq!(
            prices("25 USD\n0.01 ETH, 3 dai").unwrap(),
            vec![
                Price {
                    amount: "25".into(),
                    unit: "USD".into()
                },
                Price {
                    amount: "0.01".into(),
                    unit: "ETH".into()
                },
                Price {
                    amount: "3".into(),
                    unit: "dai".into()
                },
            ]
        );
        assert_eq!(prices("25 usd").unwrap()[0].label(), "$25");
        assert_eq!(prices("25 USDC").unwrap()[0].label(), "25 USDC");
        for bad in ["", "25", "USDC 25", "25 USDC, 3 usdc", "-1 ETH", "1 E TH"] {
            assert!(prices(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn dollars_become_every_rated_token_and_token_prices_stay_exact() {
        let tokens = [
            token("USDC", "eip155:1/erc20:0xa", 6, Some(1.0)),
            token("USDC", "eip155:56/erc20:0xb", 18, Some(1.0)),
            token("ETH", "eip155:1/slip44:60", 18, Some(4012.5)),
            token("TEST", "eip155:31337/erc20:0xc", 6, None),
        ];
        let options = resolve(&prices("25 USD").unwrap(), &tokens).unwrap();
        let amounts: Vec<(&str, &str)> = options
            .iter()
            .map(|o| (o.asset.as_str(), o.amount.as_str()))
            .collect();
        assert_eq!(
            amounts,
            [
                ("eip155:1/erc20:0xa", "25"),
                ("eip155:56/erc20:0xb", "25"),
                ("eip155:1/slip44:60", "0.00623053")
            ]
        );
        // A token's own price wins over its dollar price.
        let mixed = resolve(&prices("25 USD\n20 usdc").unwrap(), &tokens).unwrap();
        assert_eq!(mixed[0].amount, "20");
        assert_eq!(mixed.len(), 3);
        assert_eq!(
            resolve(&prices("5 TEST").unwrap(), &tokens).unwrap().len(),
            1
        );
        assert!(resolve(&prices("1 DAI").unwrap(), &tokens).is_err());
        assert!(resolve(&prices("0.0000001 USDC").unwrap(), &tokens).is_err());
        assert!(resolve(&prices("1 USD").unwrap(), &tokens[3..]).is_err());
    }
    #[test]
    fn dollar_amounts_round_up_to_six_significant_digits() {
        assert_eq!(in_token(25.0, 1.0, 6), "25");
        assert_eq!(in_token(25.0, 0.9998, 6), "25.0051");
        assert_eq!(in_token(10.0, 3.0, 18), "3.33334");
        assert_eq!(in_token(1_000_000.0, 0.5, 6), "2000000");
        assert_eq!(in_token(25.0, 1e9, 6), "0.000001");
        assert_eq!(in_token(25.0, 4000.0, 18), "0.00625");
    }
}
#[cfg(test)]
mod kind_tests {
    use super::*;
    use crate::commerce::access::Access;
    #[test]
    fn an_empty_type_follows_the_duration_and_some_types_need_one() {
        let (month, lifetime) = (
            Access::parse("1 month").unwrap(),
            Access::parse("lifetime").unwrap(),
        );
        assert_eq!(Kind::parse("", month).unwrap(), Kind::Subscription);
        assert_eq!(Kind::parse("", lifetime).unwrap(), Kind::Software);
        assert_eq!(Kind::parse("", None).unwrap(), Kind::Goods);
        assert_eq!(Kind::parse("Software", month).unwrap(), Kind::Software);
        assert!(Kind::parse("slot", None).is_err());
        assert!(Kind::parse("subscription", lifetime).is_err());
        // A post is no Type: only a post's Price makes one.
        assert!(Kind::parse("post", None).is_err());
        for name in Kind::NAMES {
            assert_eq!(Kind::stored(name).name(), name);
            assert_eq!(serde_json::to_value(Kind::stored(name)).unwrap(), name);
        }
        assert_eq!(Kind::stored(Kind::Post.name()), Kind::Post);
    }
    #[test]
    fn a_choices_sku_is_made_of_its_name() {
        assert_eq!(choice_sku("show", "A12"), "show~A12");
        assert_eq!(choice_sku("call", "10:00 Mon"), "call~10-00-Mon");
        assert_eq!(choice_sku("ad", "Sidebar, top"), "ad~Sidebar-top");
        assert_ne!(choice_sku("c", "C++"), choice_sku("c", "C"));
        // Another alphabet or a long name still gets one, always the same.
        let far = choice_sku("show", "Балкон 1");
        assert!(valid_sku(&far) && far == choice_sku("show", "Балкон 1"));
        assert_ne!(far, choice_sku("show", "Балкон 2"));
        assert!(valid_sku(&choice_sku(&"x".repeat(40), &"y".repeat(60))));
    }
    #[test]
    fn the_lowest_price_is_told_within_one_unit_only() {
        let of = |cells: &[&str]| {
            let prices: Vec<Price> = cells.iter().map(|c| prices(c).unwrap().remove(0)).collect();
            lowest(&prices.iter().collect::<Vec<_>>())
        };
        assert_eq!(of(&["50 USD", "20 usd", "30 USD"]), 1);
        assert_eq!(of(&["50 USD", "0.01 ETH"]), 0);
    }
}
