//! Reading responses from the servers Stor calls (Payroof servers, Google, CoinGecko).
use serde_json::Value;

/// Most bytes of a response body that are read.
const MAX_BYTES: usize = 2 * 1024 * 1024;

/// The JSON body of `response`, read in chunks so an oversized body is refused early.
pub async fn json(response: reqwest::Response) -> anyhow::Result<Value> {
    json_up_to(response, MAX_BYTES).await
}
/// The same, for an answer that may be longer.
pub async fn json_up_to(mut response: reqwest::Response, most: usize) -> anyhow::Result<Value> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(body.len() + chunk.len() <= most, "response too large");
        body.extend(chunk);
    }
    Ok(serde_json::from_slice(&body)?)
}
