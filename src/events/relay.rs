//! Sending events through a relay, so that sellers' endpoints see the relay's address and not
//! Stor's. The relay is Payroof's (`payroof relay`, or its Cloudflare Worker): one `POST`
//! with a bearer token and an [`Envelope`], answered 200 with the endpoint's status. Any
//! other answer means that the relay itself failed.
use crate::crypto;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};
use url::Url;
use zeroize::Zeroizing;

/// The environment variable with the relay's token: 32 random bytes in hex.
pub const TOKEN: &str = "STOR_RELAY_TOKEN";
/// Time allowed on top of an attempt's own timeout for the way through the relay.
const DETOUR: Duration = Duration::from_secs(5);

/// A request to make: a `POST` of `body` with exactly these headers.
#[derive(Serialize)]
pub struct Envelope {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}
/// The endpoint's status, or none if it could not be reached or may not be.
#[derive(Deserialize)]
struct Outcome {
    status: Option<u16>,
}

pub struct Relay {
    url: Url,
    token: Zeroizing<String>,
    client: reqwest::Client,
}
impl Relay {
    pub fn new(url: &str, token: &[u8; 32]) -> anyhow::Result<Self> {
        Ok(Self {
            url: Url::parse(url)?,
            token: Zeroizing::new(hex::encode(token)),
            // One client for all: every event goes to the same host and reuses connections.
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .connect_timeout(Duration::from_secs(3))
                .build()?,
        })
    }
    /// The relay of the configuration, if it names one. A token without a relay is refused:
    /// it means that the operator expects a relay that is not used.
    pub fn from_env(url: Option<&str>) -> anyhow::Result<Option<Self>> {
        match url {
            Some(url) => Ok(Some(Self::new(url, &*crypto::env_key(TOKEN)?)?)),
            None => {
                anyhow::ensure!(
                    std::env::var_os(TOKEN).is_none(),
                    "{TOKEN} is set, but the configuration has no `relay`"
                );
                Ok(None)
            }
        }
    }
    /// The endpoint's status. An error means that the relay failed; the event is then never
    /// sent directly, which would show Stor's address.
    pub async fn post(
        &self,
        envelope: &Envelope,
        timeout: Duration,
    ) -> anyhow::Result<Option<u16>> {
        let sent = async {
            let response = self
                .client
                .post(self.url.clone())
                .bearer_auth(&*self.token)
                .timeout(timeout + DETOUR)
                .json(envelope)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(reqwest::Error::without_url)?;
            anyhow::ensure!(
                response.status() == reqwest::StatusCode::OK,
                "unexpected status {}",
                response.status()
            );
            let outcome = response.json::<Outcome>().await;
            Ok(outcome.map_err(reqwest::Error::without_url)?.status)
        }
        .await;
        sent.inspect_err(|error| tracing::warn!(worker = "events", %error, "relay failed"))
    }
}
