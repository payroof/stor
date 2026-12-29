//! Dollar rates of tokens, read from CoinGecko. One answer serves every store: what is
//! asked is asked for all of them at once and kept for [`REFRESH`] seconds. A rate says
//! when it was priced, and one that is too old is never used (see `source::sync`).
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Seconds a rate is kept before it is asked for again.
const REFRESH: i64 = 5 * 60;
/// Seconds before asking again when CoinGecko didn't answer.
const RETRY: i64 = 60;
/// Seconds after which a token no store asked for is forgotten.
const FORGET: i64 = 86_400;
/// Most tokens asked for in one request.
const BATCH: usize = 200;

/// A rate in dollars, and when it was priced (Unix seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub usd: f64,
    pub at: i64,
}
pub fn valid_rate(usd: f64) -> bool {
    usd.is_finite() && usd > 0.0 && usd < 1e12
}
/// A token's ID at CoinGecko: `usd-coin`.
pub fn valid_coin(id: &str) -> bool {
    (1..=100).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

#[derive(Default)]
struct Coin {
    rate: Option<Rate>,
    /// When CoinGecko last answered for it, whether it knew it or not.
    asked: i64,
    /// When a store last wanted it.
    wanted: i64,
}
#[derive(Default)]
struct Kept {
    coins: HashMap<String, Coin>,
    /// Not before when CoinGecko is asked again, after it failed.
    after: i64,
}
pub struct Rates {
    url: String,
    http: reqwest::Client,
    kept: tokio::sync::Mutex<Kept>,
}
/// What is known of a token's rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Known {
    Rate(Rate),
    /// CoinGecko answered, and has no such token or no price of it.
    Unlisted,
    /// CoinGecko hasn't answered.
    Unavailable,
}
impl Rates {
    pub fn new(url: String, http: reqwest::Client) -> Self {
        Self {
            url,
            http,
            kept: Default::default(),
        }
    }
    /// The rates of these tokens. Those who ask while a request is under way wait for it
    /// and share its answer.
    pub async fn of(&self, coins: &BTreeSet<String>) -> BTreeMap<String, Known> {
        let now = crate::time::now();
        let mut kept = self.kept.lock().await;
        for id in coins {
            kept.coins.entry(id.clone()).or_default().wanted = now;
        }
        kept.coins.retain(|_, coin| now - coin.wanted < FORGET);
        let due = |coin: &Coin| now - coin.asked >= REFRESH;
        if now >= kept.after && coins.iter().any(|id| kept.coins.get(id).is_some_and(due)) {
            let mut ids: Vec<String> = kept
                .coins
                .iter()
                .filter(|(_, coin)| due(coin))
                .map(|(id, _)| id.clone())
                .collect();
            ids.sort_unstable();
            for ids in ids.chunks(BATCH) {
                match self.fetch(ids).await {
                    Ok(answer) => {
                        for id in ids {
                            let coin = kept.coins.entry(id.clone()).or_default();
                            coin.asked = now;
                            coin.rate = answer.get(id).copied();
                        }
                    }
                    Err(error) => {
                        tracing::warn!(worker = "sync", operation = "rates", %error, "CoinGecko unavailable");
                        kept.after = now + RETRY;
                        break;
                    }
                }
            }
        }
        coins
            .iter()
            .map(|id| {
                let known = match kept.coins.get(id) {
                    Some(Coin {
                        rate: Some(rate), ..
                    }) => Known::Rate(*rate),
                    Some(coin) if coin.asked > 0 => Known::Unlisted,
                    _ => Known::Unavailable,
                };
                (id.clone(), known)
            })
            .collect()
    }
    /// `{"ethereum":{"usd":4012.5,"last_updated_at":1760000000}}`. A token it leaves out,
    /// or has no price of, is left out here.
    async fn fetch(&self, ids: &[String]) -> anyhow::Result<HashMap<String, Rate>> {
        let answer = crate::fetch::json(
            self.http
                .get(&self.url)
                .query(&[
                    ("vs_currencies", "usd"),
                    ("include_last_updated_at", "true"),
                    ("ids", &ids.join(",")),
                ])
                .header("user-agent", concat!("stor/", env!("CARGO_PKG_VERSION")))
                .send()
                .await?
                .error_for_status()?,
        )
        .await?;
        let answer = answer
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("not an answer of prices"))?;
        Ok(answer
            .iter()
            .filter_map(|(id, coin)| {
                let usd = coin["usd"].as_f64().filter(|usd| valid_rate(*usd))?;
                let at = coin["last_updated_at"].as_i64().filter(|t| *t > 0)?;
                Some((id.clone(), Rate { usd, at }))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::RawQuery, http::StatusCode, routing::get};
    use std::sync::{Arc, Mutex};
    #[tokio::test]
    async fn one_request_serves_everyone_until_its_answer_ages() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = asked.clone();
        let app = Router::new().route(
            "/price",
            get(move |RawQuery(q): RawQuery| {
                let seen = seen.clone();
                async move {
                    let q = q.unwrap_or_default();
                    seen.lock().unwrap().push(q.clone());
                    if q.contains("down") {
                        return Err(StatusCode::TOO_MANY_REQUESTS);
                    }
                    Ok(Json(serde_json::json!({
                        "ethereum": {"usd": 4012.5, "last_updated_at": 1_760_000_000},
                        "dead": {"usd": null, "last_updated_at": null}
                    })))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/price", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let rates = Rates::new(url, reqwest::Client::new());
        let of = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let ethereum = Known::Rate(Rate {
            usd: 4012.5,
            at: 1_760_000_000,
        });
        let known = rates.of(&of(&["ethereum", "dead"])).await;
        assert_eq!(known["ethereum"], ethereum);
        assert_eq!(known["dead"], Known::Unlisted);
        assert_eq!(rates.of(&of(&["ethereum"])).await["ethereum"], ethereum);
        assert_eq!(asked.lock().unwrap().len(), 1);
        // A failure leaves what is known, and is not repeated at once.
        for _ in 0..2 {
            let known = rates.of(&of(&["ethereum", "down"])).await;
            assert_eq!(known["ethereum"], ethereum);
            assert_eq!(known["down"], Known::Unavailable);
        }
        assert_eq!(asked.lock().unwrap().len(), 2);
    }
    #[test]
    fn a_coin_is_named_by_a_plain_id() {
        assert!(valid_coin("usd-coin") && valid_coin("polygon-ecosystem-token"));
        for bad in ["", "a b", "a,b", "a&x=1", "эфир"] {
            assert!(!valid_coin(bad), "{bad:?}");
        }
    }
}
