//! Access: what a paid order grants its key. A product grants nothing, access for good
//! (`lifetime`), or access for a period (`1 month`). A key is any name an app or site
//! chooses for its buyer (a random UUID, say), or one Stor issues at checkout. The
//! source's Access tab is the record of who holds what: Stor appends what payments
//! grant, and the merchant revokes, extends or adds access there.
use crate::{App, stores::StoreId};
use chrono::{DateTime, Months, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqliteConnection};
use zeroize::Zeroizing;

/// The prefix of the keys Stor issues.
pub const KEY_PREFIX: &str = "key_";

/// An access key: 16–128 letters, digits, `-` `.` `_` `~`. It is a bearer secret, so it
/// should be hard to guess (a random UUID, or one Stor issues).
pub fn valid_key(key: &str) -> bool {
    (16..=128).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

/// A new key for a buyer whose bag names none.
pub fn issue() -> anyhow::Result<Zeroizing<String>> {
    Ok(Zeroizing::new(crate::crypto::id(KEY_PREFIX)?))
}

/// What a key is looked up by.
pub fn hash(key: &str) -> Vec<u8> {
    crate::crypto::hash(key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Hour,
    Day,
    Week,
    Month,
    Year,
}
impl Unit {
    const ALL: [(Unit, &'static str); 5] = [
        (Unit::Hour, "hour"),
        (Unit::Day, "day"),
        (Unit::Week, "week"),
        (Unit::Month, "month"),
        (Unit::Year, "year"),
    ];
    fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(unit, _)| *unit == self)
            .map_or("", |(_, name)| name)
    }
    /// The most of this unit one period may be: ten years, so that a bag's 100 periods
    /// stay well within the dates a calendar can name.
    fn most(self) -> u32 {
        match self {
            Unit::Hour => 87_660,
            Unit::Day => 3_653,
            Unit::Week => 521,
            Unit::Month => 120,
            Unit::Year => 10,
        }
    }
}

/// What buying a product grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Access {
    /// For good.
    Lifetime,
    /// For `count` units from when the payment confirms (or from when the key's current
    /// access ends, for a renewal). Months and years follow the calendar.
    Period { count: u32, unit: Unit },
}
impl Access {
    /// A `Duration` cell: empty (nothing), `lifetime`, or `<n> <unit>` with the
    /// unit `hour`, `day`, `week`, `month` or `year` (any case, singular or plural).
    pub fn parse(cell: &str) -> anyhow::Result<Option<Self>> {
        let cell = cell.trim();
        if cell.is_empty() {
            return Ok(None);
        }
        if cell.eq_ignore_ascii_case("lifetime") {
            return Ok(Some(Self::Lifetime));
        }
        let wrong = || anyhow::anyhow!("write Duration as lifetime or a period, like 1 month");
        let (count, unit) = cell.split_once(char::is_whitespace).ok_or_else(wrong)?;
        let count: u32 = count.parse().ok().filter(|n| *n > 0).ok_or_else(wrong)?;
        let unit = unit.trim().to_ascii_lowercase();
        let unit = Unit::ALL
            .iter()
            .find(|(_, name)| unit == *name || unit.strip_suffix('s') == Some(name))
            .map(|(unit, _)| *unit)
            .ok_or_else(wrong)?;
        anyhow::ensure!(count <= unit.most(), "a Duration is at most 10 years");
        Ok(Some(Self::Period { count, unit }))
    }
    pub fn is_period(&self) -> bool {
        matches!(self, Self::Period { .. })
    }
    /// When `quantity` of it bought from `start` (Unix seconds) ends. None: never.
    pub fn end(&self, start: i64, quantity: u32) -> anyhow::Result<Option<i64>> {
        let Self::Period { count, unit } = *self else {
            return Ok(None);
        };
        let n = count
            .checked_mul(quantity.max(1))
            .ok_or_else(|| anyhow::anyhow!("period too long"))?;
        let from = DateTime::<Utc>::from_timestamp(start, 0)
            .ok_or_else(|| anyhow::anyhow!("invalid start"))?;
        let end = match unit {
            Unit::Hour => from.checked_add_signed(TimeDelta::hours(n.into())),
            Unit::Day => from.checked_add_signed(TimeDelta::days(n.into())),
            Unit::Week => from.checked_add_signed(TimeDelta::weeks(n.into())),
            Unit::Month => from.checked_add_months(Months::new(n)),
            Unit::Year => n
                .checked_mul(12)
                .and_then(|months| from.checked_add_months(Months::new(months))),
        }
        .ok_or_else(|| anyhow::anyhow!("period too long"))?;
        Ok(Some(end.timestamp()))
    }
}
impl std::fmt::Display for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lifetime => f.write_str("lifetime"),
            Self::Period { count, unit } => {
                let plural = if *count == 1 { "" } else { "s" };
                write!(f, "{count} {}{plural}", unit.name())
            }
        }
    }
}
impl From<Access> for String {
    fn from(access: Access) -> Self {
        access.to_string()
    }
}
impl TryFrom<String> for Access {
    type Error = anyhow::Error;
    fn try_from(s: String) -> anyhow::Result<Self> {
        Self::parse(&s)?.ok_or_else(|| anyhow::anyhow!("no access"))
    }
}

/// One grant: access from `start` until `end` (None: for good), in Unix seconds.
pub type Grant = (i64, Option<i64>);

/// The stretch of access a key has at `now`: its grants merged where they touch or
/// overlap, and the merged stretch that holds `now`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub since: i64,
    /// None: for good.
    pub until: Option<i64>,
}
pub fn coverage(grants: &[Grant], now: i64) -> Option<Coverage> {
    let mut sorted = grants.to_vec();
    sorted.sort_unstable_by_key(|(start, _)| *start);
    let mut merged: Vec<Coverage> = Vec::new();
    for (start, end) in sorted {
        match merged.last_mut() {
            Some(last) if last.until.is_none_or(|until| start <= until) => {
                last.until = last.until.zip(end).map(|(a, b)| a.max(b));
            }
            _ => merged.push(Coverage {
                since: start,
                until: end,
            }),
        }
    }
    merged
        .into_iter()
        .find(|c| c.since <= now && c.until.is_none_or(|until| until > now))
}

/// The grants in effect for `key` (its hash) and `sku`.
pub async fn grants(
    db: &mut SqliteConnection,
    store: &StoreId,
    key: &[u8],
    sku: &str,
) -> sqlx::Result<Vec<Grant>> {
    let rows = sqlx::query(
        "SELECT starts_at,ends_at FROM access_effective WHERE store_id=? AND key_hash=? AND sku=?",
    )
    .bind(&store.0)
    .bind(key)
    .bind(sku)
    .fetch_all(db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| (r.get("starts_at"), r.get("ends_at")))
        .collect())
}

/// The products `key` (its hash) holds: access now, or later. A key holding a product
/// with a period renews it without taking a unit of its stock.
pub async fn held(
    db: &mut SqliteConnection,
    store: &StoreId,
    key: &[u8],
    now: i64,
) -> sqlx::Result<std::collections::BTreeSet<String>> {
    let skus: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT sku FROM access_effective
         WHERE store_id=? AND key_hash=? AND (ends_at IS NULL OR ends_at>?)",
    )
    .bind(&store.0)
    .bind(key)
    .bind(now)
    .fetch_all(db)
    .await?;
    Ok(skus.into_iter().collect())
}

/// When the first of those who hold each of these products now loses it: when a place that
/// is taken is free again. One held for good is not told.
pub async fn free_at(
    app: &App,
    store: &StoreId,
    skus: &[&str],
    now: i64,
) -> anyhow::Result<std::collections::BTreeMap<String, i64>> {
    if skus.is_empty() {
        return Ok(Default::default());
    }
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT sku,MIN(ends) FROM (
           SELECT sku,key_hash,MAX(ends_at) AS ends,MAX(ends_at IS NULL) AS good
           FROM access_effective
           WHERE store_id=?1 AND sku IN (SELECT value FROM json_each(?2))
             AND (ends_at IS NULL OR ends_at>?3)
           GROUP BY sku,key_hash)
         WHERE good=0 GROUP BY sku",
    )
    .bind(&store.0)
    .bind(serde_json::to_string(skus)?)
    .bind(now)
    .fetch_all(&app.db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// What an order's lines grant once it is paid: (sku, start, end).
pub struct Plan(Vec<(String, i64, Option<i64>)>);

/// What the order grants if it is paid at `now`, or None when it can't be granted: a
/// renewal whose key no longer holds the product, with no unit left to take instead.
/// Products with a period start when the key's current access ends.
pub async fn plan(
    db: &mut SqliteConnection,
    store: &StoreId,
    order: &str,
    now: i64,
) -> anyhow::Result<Option<Plan>> {
    let r = sqlx::query("SELECT access_hash,items_json FROM orders WHERE store_id=? AND id=?")
        .bind(&store.0)
        .bind(order)
        .fetch_one(&mut *db)
        .await?;
    let Some(key) = r.get::<Option<Vec<u8>>, _>("access_hash") else {
        return Ok(Some(Plan(Vec::new())));
    };
    let items: Vec<serde_json::Value> = serde_json::from_str(r.get("items_json"))?;
    let mut grants = Vec::new();
    for item in &items {
        let Some(access) = item["access"].as_str() else {
            continue;
        };
        let access = Access::try_from(access.to_string())?;
        let sku = item["sku"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("item without SKU"))?;
        let quantity = item["quantity"]
            .as_u64()
            .and_then(|q| u32::try_from(q).ok())
            .ok_or_else(|| anyhow::anyhow!("item without quantity"))?;
        let current = coverage(&self::grants(db, store, &key, sku).await?, now);
        let start = match (access, current) {
            // Already held for good: nothing more to grant.
            (_, Some(Coverage { until: None, .. })) => continue,
            (Access::Lifetime, _) => now,
            (
                Access::Period { .. },
                Some(Coverage {
                    until: Some(end), ..
                }),
            ) => end,
            (Access::Period { .. }, None) => {
                // A renewal (no unit set aside at checkout) whose access ended or was
                // revoked meanwhile takes a unit now, if one is left.
                let seat: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM allocations WHERE store_id=? AND order_id=? AND sku=? AND quantity>0)",
                )
                .bind(&store.0)
                .bind(order)
                .bind(sku)
                .fetch_one(&mut *db)
                .await?;
                let free: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM stock
                     WHERE store_id=? AND sku=? AND (available IS NULL OR available>0))",
                )
                .bind(&store.0)
                .bind(sku)
                .fetch_one(&mut *db)
                .await?;
                if !seat && !free {
                    return Ok(None);
                }
                now
            }
        };
        grants.push((sku.to_string(), start, access.end(start, quantity)?));
    }
    Ok(Some(Plan(grants)))
}

/// Records what a paid order grants, for the Access tab.
pub async fn record(
    db: &mut SqliteConnection,
    store: &StoreId,
    order: &str,
    plan: &Plan,
) -> sqlx::Result<()> {
    for (sku, start, end) in &plan.0 {
        sqlx::query(
            "INSERT INTO access_outbox(store_id,order_id,sku,key_hash,starts_at,ends_at)
             SELECT store_id,id,?,access_hash,?,? FROM orders WHERE store_id=? AND id=?",
        )
        .bind(sku)
        .bind(start)
        .bind(end)
        .bind(&store.0)
        .bind(order)
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

/// Seals a key to where it is kept (`purpose` names the row).
pub fn seal(app: &App, store: &StoreId, purpose: &str, key: &str) -> anyhow::Result<String> {
    crate::crypto::seal(&app.master, aad(store, purpose).as_bytes(), key.as_bytes())
}
pub fn open(
    app: &App,
    store: &StoreId,
    purpose: &str,
    sealed: &str,
) -> anyhow::Result<Zeroizing<String>> {
    let plain = crate::crypto::open(&app.master, aad(store, purpose).as_bytes(), sealed)?;
    Ok(Zeroizing::new(String::from_utf8(plain.to_vec())?))
}
fn aad(store: &StoreId, purpose: &str) -> String {
    format!("stortop:v1:{}:{purpose}:access-key", store.0)
}
/// Where a customer's bag key is sealed.
pub fn customer_purpose(customer: &[u8]) -> String {
    format!("customer:{}", hex::encode(customer))
}
/// Where an order's key is sealed.
pub fn order_purpose(order: &str) -> String {
    format!("order:{order}")
}
/// Where the Access tab's keys, as last read, are sealed.
pub const GRANTS: &str = "grants";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn access_cells_are_lifetime_or_a_bounded_period() {
        assert_eq!(Access::parse("").unwrap(), None);
        assert_eq!(Access::parse(" Lifetime ").unwrap(), Some(Access::Lifetime));
        for (cell, canonical) in [
            ("1 month", "1 month"),
            ("3 Months", "3 months"),
            ("30 days", "30 days"),
            ("1 YEAR", "1 year"),
            ("12 hours", "12 hours"),
            ("2 weeks", "2 weeks"),
            ("10 years", "10 years"),
        ] {
            let access = Access::parse(cell).unwrap().unwrap();
            assert_eq!(access.to_string(), canonical);
            assert_eq!(Access::try_from(canonical.to_string()).unwrap(), access);
        }
        for bad in [
            "month",
            "0 days",
            "-1 days",
            "1.5 months",
            "1 fortnight",
            "11 years",
            "121 months",
            "forever",
        ] {
            assert!(Access::parse(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn periods_follow_the_calendar_and_multiply() {
        let start = 1_767_225_600; // 2026-01-01T00:00:00Z
        let month = Access::parse("1 month").unwrap().unwrap();
        // January has 31 days, and three months reach April.
        assert_eq!(month.end(start, 1).unwrap(), Some(start + 31 * 86400));
        assert_eq!(
            month.end(start, 3).unwrap(),
            Some(1_775_001_600) // 2026-04-01
        );
        let year = Access::parse("1 year").unwrap().unwrap();
        assert_eq!(year.end(start, 1).unwrap(), Some(1_798_761_600)); // 2027-01-01
        let hours = Access::parse("12 hours").unwrap().unwrap();
        assert_eq!(hours.end(start, 2).unwrap(), Some(start + 86400));
        assert_eq!(Access::Lifetime.end(start, 5).unwrap(), None);
        // The longest a bag can buy still has an end.
        let most = Access::parse("10 years").unwrap().unwrap();
        assert!(most.end(start, 100).unwrap().is_some());
    }
    #[test]
    fn coverage_is_the_merged_stretch_holding_now() {
        let now = 1000;
        assert_eq!(coverage(&[], now), None);
        // Back to back renewals are one stretch.
        let renewed = [(100, Some(1000)), (1000, Some(2000)), (2000, Some(3000))];
        assert_eq!(
            coverage(&renewed, now),
            Some(Coverage {
                since: 100,
                until: Some(3000)
            })
        );
        // A gap ends the stretch, and a later grant isn't access yet.
        assert_eq!(
            coverage(&[(100, Some(1500)), (2000, Some(3000))], now),
            Some(Coverage {
                since: 100,
                until: Some(1500)
            })
        );
        assert_eq!(coverage(&[(2000, Some(3000))], now), None);
        assert_eq!(coverage(&[(100, Some(1000))], now), None);
        // A grant for good swallows what it overlaps.
        assert_eq!(
            coverage(&[(500, Some(900)), (800, None), (5000, Some(6000))], now),
            Some(Coverage {
                since: 500,
                until: None
            })
        );
    }
    #[test]
    fn keys_are_long_url_safe_names() {
        assert!(valid_key("6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b"));
        assert!(valid_key(&issue().unwrap()));
        for bad in [
            "short",
            "has space in it!!",
            &"x".repeat(129),
            "ключ-ключ-ключ-ключ",
        ] {
            assert!(!valid_key(bad), "{bad:?}");
        }
    }
}
