//! The configuration file (TOML): where Stor listens, which payment servers it trusts, and
//! the limits and schedules that keep it small. See `config/stor.example.toml`.
use serde::Deserialize;
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bind: std::net::SocketAddr,
    pub origin: String,
    /// Other origins of the same server for its own page and store creation, e.g. its
    /// loopback address next to a LAN one. Webhooks always use `origin`.
    #[serde(default)]
    pub origin_aliases: Vec<String>,
    pub store_suffix: String,
    /// Other host suffixes that reach the same stores, e.g. `stor.localhost:8081` on
    /// the machine itself next to a LAN one. Store links use `store_suffix`.
    #[serde(default)]
    pub store_suffix_aliases: Vec<String>,
    pub database: String,
    /// The Payroof servers (origins) stores may use for payments: at least one.
    pub payroof_origins: Vec<String>,
    /// Allows HTTP origins and non-`Secure` cookies. Never in production.
    #[serde(default)]
    pub development: bool,
    /// A service-account key file. Without one, no store can be created.
    pub google_credentials: Option<String>,
    /// How often each store's source is read again.
    #[serde(default = "sync_seconds")]
    pub sync_seconds: i64,
    /// A store whose source can't be read for this long is deactivated for good.
    #[serde(default = "deactivate_after_days")]
    pub deactivate_after_days: i64,
    /// How long the media links of posts last (60 seconds to a day). Links to
    /// product images last until the end of the next UTC day, whatever this says.
    #[serde(default = "content_link_seconds")]
    pub content_link_seconds: i64,
    /// How many browsers one access key opens a store in at a time. The ones that entered
    /// it last count.
    #[serde(default = "devices_per_key")]
    pub devices_per_key: i64,
    /// How long after its payment window an order still counts a transfer whose block is
    /// that late: what a payment sent just in time may take to be included.
    #[serde(default = "inclusion_grace_minutes")]
    pub inclusion_grace_minutes: i64,
    /// How long after that deadline a payment made in time but not yet confirmed keeps
    /// the order's stock reserved, before the order is left to the merchant.
    #[serde(default = "seen_hold_hours")]
    pub seen_hold_hours: i64,
    /// How long a received webhook is remembered, to answer a repeat without applying it.
    #[serde(default = "received_events_days")]
    pub received_events_days: i64,
    /// Sends sellers' events through this relay (see [`crate::events::relay`]). Omitted:
    /// directly.
    pub relay: Option<String>,
    /// Where dollar rates are read: CoinGecko's `simple/price`, or one that answers like it.
    #[serde(default = "rates_url")]
    pub rates_url: String,
    #[serde(default)]
    pub trusted_proxies: Vec<crate::trusted_proxy::Cidr>,
    /// Store names refused whole (impersonation, phishing bait). Given, it replaces the
    /// built-in list. Stor's technical names stay reserved either way. See `reserved`.
    #[serde(default = "crate::reserved::default_names")]
    pub reserved_names: Vec<String>,
    /// Words refused anywhere in a store name, as one of its hyphen-separated parts.
    /// Given, it replaces the built-in list.
    #[serde(default = "crate::reserved::default_words")]
    pub blocked_words: Vec<String>,
    #[serde(default)]
    pub limits: Limits,
}
fn rates_url() -> String {
    "https://api.coingecko.com/api/v3/simple/price".into()
}
fn sync_seconds() -> i64 {
    120
}
fn deactivate_after_days() -> i64 {
    7
}
fn content_link_seconds() -> i64 {
    3600
}
fn devices_per_key() -> i64 {
    5
}
fn inclusion_grace_minutes() -> i64 {
    5
}
fn seen_hold_hours() -> i64 {
    24
}
fn received_events_days() -> i64 {
    30
}
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub json_body: usize,
    pub webhook_body: usize,
    pub request_timeout_seconds: u64,
    pub concurrency: usize,
    pub customers_per_store: i64,
    pub ordinary_per_minute: i64,
    /// Webhooks per minute from one address. They come from the payment servers, each
    /// from one address and signed, so this is far above `ordinary_per_minute`: it only
    /// bounds what an unsigned flood can cost.
    pub webhook_per_minute: i64,
    pub proof_per_minute: i64,
    pub create_per_minute: i64,
    /// Media files (`/media/{token}`) one client may ask for per minute. A video is read
    /// in many requests, one per range.
    pub media_per_minute: i64,
    /// Stores one client address may create per day.
    pub stores_per_day: i64,
    pub rate_limit_entries: i64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            json_body: 32768,
            webhook_body: 16384,
            request_timeout_seconds: 30,
            concurrency: 64,
            customers_per_store: 10000,
            ordinary_per_minute: 120,
            webhook_per_minute: 6000,
            proof_per_minute: 10,
            create_per_minute: 3,
            media_per_minute: 600,
            stores_per_day: 10,
            rate_limit_entries: 100000,
        }
    }
}
impl Limits {
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            (1..=1024 * 1024).contains(&self.json_body)
                && (1..=1024 * 1024).contains(&self.webhook_body),
            "invalid body limits"
        );
        anyhow::ensure!(
            (1..=300).contains(&self.request_timeout_seconds)
                && (1..=1024).contains(&self.concurrency),
            "invalid execution limits"
        );
        for n in [
            self.customers_per_store,
            self.ordinary_per_minute,
            self.webhook_per_minute,
            self.proof_per_minute,
            self.create_per_minute,
            self.media_per_minute,
            self.stores_per_day,
            self.rate_limit_entries,
        ] {
            anyhow::ensure!((1..=1000000).contains(&n), "invalid quota");
        }
        Ok(())
    }
}
/// A relay's URL. It is never shown in an error: its path may be meant to stay private.
fn check_relay(raw: &str, development: bool) -> anyhow::Result<()> {
    let url = url::Url::parse(raw).map_err(|_| anyhow::anyhow!("relay is not a URL"))?;
    anyhow::ensure!(
        url.scheme() == "https" || (development && url.scheme() == "http"),
        "relay must be an HTTPS URL"
    );
    anyhow::ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "relay must not hold a login, a query or a fragment"
    );
    Ok(())
}
impl Config {
    /// Reads and validates the TOML file at `path`.
    pub fn load(path: &str) -> anyhow::Result<Self> {
        let c: Self = toml::from_str(&std::fs::read_to_string(path)?)?;
        for origin in std::iter::once(&c.origin).chain(&c.origin_aliases) {
            let u = url::Url::parse(origin)?;
            anyhow::ensure!(
                u.path() == "/"
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none(),
                "invalid origin"
            );
            anyhow::ensure!(
                u.host_str().is_some()
                    && (u.scheme() == "https" || (c.development && u.scheme() == "http")),
                "HTTPS required"
            );
        }
        anyhow::ensure!(
            std::iter::once(&c.store_suffix)
                .chain(&c.store_suffix_aliases)
                .all(|s| !s.is_empty() && !s.contains('/')),
            "invalid store suffix"
        );
        // Entries are names as stores have them: lowercase letters, digits and hyphens.
        for entry in c.reserved_names.iter().chain(&c.blocked_words) {
            anyhow::ensure!(
                (1..=40).contains(&entry.len())
                    && entry
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    && !entry.starts_with('-')
                    && !entry.ends_with('-'),
                "invalid reserved_names or blocked_words entry: {entry:?} (lowercase letters, digits, inner hyphens)"
            );
        }
        anyhow::ensure!(
            !c.payroof_origins.is_empty(),
            "payroof_origins must list at least one Payroof server"
        );
        for origin in &c.payroof_origins {
            let u = url::Url::parse(origin)?;
            anyhow::ensure!(
                u.host_str().is_some()
                    && u.path() == "/"
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
                    && (u.scheme() == "https" || (c.development && u.scheme() == "http")),
                "invalid payroof_origins entry"
            );
        }
        if let Some(relay) = &c.relay {
            check_relay(relay, c.development)?;
        }
        let rates =
            url::Url::parse(&c.rates_url).map_err(|_| anyhow::anyhow!("rates_url is not a URL"))?;
        anyhow::ensure!(
            rates.scheme() == "https" || (c.development && rates.scheme() == "http"),
            "rates_url must be an HTTPS URL"
        );
        anyhow::ensure!(
            (30..=3600).contains(&c.sync_seconds) && (1..=365).contains(&c.deactivate_after_days),
            "invalid sync schedule"
        );
        anyhow::ensure!(
            (60..=86400).contains(&c.content_link_seconds),
            "invalid content_link_seconds (60 to 86400)"
        );
        anyhow::ensure!(
            (1..=1000).contains(&c.devices_per_key),
            "invalid devices_per_key (1 to 1000)"
        );
        anyhow::ensure!(
            (0..=60).contains(&c.inclusion_grace_minutes),
            "invalid inclusion_grace_minutes (0 to 60)"
        );
        anyhow::ensure!(
            (1..=720).contains(&c.seen_hold_hours),
            "invalid seen_hold_hours (1 to 720)"
        );
        // Payroof retries for 14 days: a webhook is remembered well beyond that.
        anyhow::ensure!(
            (30..=365).contains(&c.received_events_days),
            "invalid received_events_days (30 to 365)"
        );
        c.limits.validate()?;
        Ok(c)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn useful_limits_are_bounded() {
        let mut limits = Limits::default();
        assert!(limits.validate().is_ok());
        limits.concurrency = 0;
        assert!(limits.validate().is_err());
        limits = Limits::default();
        limits.json_body = usize::MAX;
        assert!(limits.validate().is_err());
        limits = Limits::default();
        limits.rate_limit_entries = 0;
        assert!(limits.validate().is_err());
        assert!(toml::from_str::<Limits>("unknown_limit=1").is_err());
    }
    #[test]
    fn a_relay_is_an_https_url_without_a_login_or_a_query() {
        for (relay, ok) in [
            ("https://relay.example.com", true),
            ("https://relay.example.com/events", true),
            ("http://relay.example.com", false),
            ("https://user:pw@relay.example.com", false),
            ("https://relay.example.com/?token=x", false),
            ("relay.example.com", false),
        ] {
            assert_eq!(check_relay(relay, false).is_ok(), ok, "{relay}");
        }
        assert!(check_relay("http://127.0.0.1:9000", true).is_ok());
    }
    #[test]
    fn content_links_last_from_a_minute_to_a_day() {
        let file = |seconds: i64| {
            let path = std::env::temp_dir().join(format!("stortop-config-{seconds}.toml"));
            std::fs::write(
                &path,
                format!(
                    "bind=\"127.0.0.1:1\"\norigin=\"https://stor.example\"\nstore_suffix=\"stor.example\"\ndatabase=\"sqlite::memory:\"\npayroof_origins=[\"https://api.example\"]\ncontent_link_seconds={seconds}\n"
                ),
            )
            .unwrap();
            let loaded = Config::load(path.to_str().unwrap());
            std::fs::remove_file(path).unwrap();
            loaded.is_ok()
        };
        assert!(file(60) && file(3600) && file(86400));
        assert!(!file(59) && !file(86401) && !file(0));
    }
    #[test]
    fn the_example_file_is_valid_and_lists_the_default_limits() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/config/stor.example.toml");
        let config = Config::load(path).unwrap();
        let defaults = Limits::default();
        assert_eq!(config.limits.json_body, defaults.json_body);
        assert_eq!(config.limits.webhook_body, defaults.webhook_body);
        assert_eq!(
            config.limits.request_timeout_seconds,
            defaults.request_timeout_seconds
        );
        assert_eq!(config.limits.concurrency, defaults.concurrency);
        assert_eq!(
            config.limits.customers_per_store,
            defaults.customers_per_store
        );
        assert_eq!(
            config.limits.ordinary_per_minute,
            defaults.ordinary_per_minute
        );
        assert_eq!(
            config.limits.webhook_per_minute,
            defaults.webhook_per_minute
        );
        assert_eq!(config.limits.proof_per_minute, defaults.proof_per_minute);
        assert_eq!(config.limits.create_per_minute, defaults.create_per_minute);
        assert_eq!(config.limits.media_per_minute, defaults.media_per_minute);
        assert_eq!(config.limits.stores_per_day, defaults.stores_per_day);
        assert_eq!(
            config.limits.rate_limit_entries,
            defaults.rate_limit_entries
        );
        assert_eq!(
            (config.sync_seconds, config.deactivate_after_days),
            (120, 7)
        );
        assert_eq!(config.content_link_seconds, 3600);
        assert_eq!(
            (
                config.inclusion_grace_minutes,
                config.seen_hold_hours,
                config.received_events_days
            ),
            (5, 24, 30)
        );
    }
    #[test]
    fn payment_times_are_bounded_and_webhooks_are_remembered_for_a_month_at_least() {
        let file = |line: &str| {
            let path = std::env::temp_dir().join(format!("stortop-config-{line}.toml"));
            std::fs::write(
                &path,
                format!(
                    "bind=\"127.0.0.1:1\"\norigin=\"https://stor.example\"\nstore_suffix=\"stor.example\"\ndatabase=\"sqlite::memory:\"\npayroof_origins=[\"https://api.example\"]\n{line}\n"
                ),
            )
            .unwrap();
            let loaded = Config::load(path.to_str().unwrap());
            std::fs::remove_file(path).unwrap();
            loaded.is_ok()
        };
        for good in [
            "inclusion_grace_minutes=0",
            "inclusion_grace_minutes=60",
            "seen_hold_hours=1",
            "seen_hold_hours=720",
            "received_events_days=30",
            "received_events_days=365",
        ] {
            assert!(file(good), "{good}");
        }
        for bad in [
            "inclusion_grace_minutes=-1",
            "inclusion_grace_minutes=61",
            "seen_hold_hours=0",
            "seen_hold_hours=721",
            "received_events_days=29",
            "received_events_days=366",
        ] {
            assert!(!file(bad), "{bad}");
        }
    }
}
