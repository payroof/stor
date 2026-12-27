//! Secrets at rest and signed links: XChaCha20-Poly1305 sealing bound to where a value
//! belongs (its AAD), keyed hashes for guessable values, and purpose-separated HMAC tokens.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;
pub fn random<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut b = [0; N];
    getrandom::fill(&mut b).map_err(|_| anyhow::anyhow!("random source unavailable"))?;
    Ok(b)
}
pub fn id(prefix: &str) -> anyhow::Result<String> {
    Ok(format!(
        "{prefix}{}",
        URL_SAFE_NO_PAD.encode(random::<32>()?)
    ))
}
pub fn hash(s: &str) -> Vec<u8> {
    hash_bytes(s.as_bytes())
}
pub fn hash_bytes(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}
/// A 32-byte key given as 64 hex characters in the environment variable `name`.
pub fn env_key(name: &str) -> anyhow::Result<Zeroizing<[u8; 32]>> {
    let s = Zeroizing::new(std::env::var(name).map_err(|_| anyhow::anyhow!("{name} must be set"))?);
    let b = Zeroizing::new(hex::decode(&*s).map_err(|_| anyhow::anyhow!("{name} must be hex"))?);
    let key: [u8; 32] = b
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("{name} must be 32 bytes (64 hex characters)"))?;
    Ok(Zeroizing::new(key))
}
pub fn seal(key: &[u8; 32], aad: &[u8], data: &[u8]) -> anyhow::Result<String> {
    let n = random::<24>()?;
    let cipher =
        XChaCha20Poly1305::new_from_slice(key).map_err(|_| anyhow::anyhow!("invalid key"))?;
    let nonce = XNonce::try_from(n.as_slice()).map_err(|_| anyhow::anyhow!("invalid nonce"))?;
    let c = cipher
        .encrypt(&nonce, Payload { msg: data, aad })
        .map_err(|_| anyhow::anyhow!("encryption failed"))?;
    let mut b = n.to_vec();
    b.extend(c);
    Ok(URL_SAFE_NO_PAD.encode(b))
}
pub fn open(key: &[u8; 32], aad: &[u8], envelope: &str) -> anyhow::Result<Zeroizing<Vec<u8>>> {
    let b = URL_SAFE_NO_PAD.decode(envelope)?;
    anyhow::ensure!(
        b.len() >= 40 && b.len() <= 4 * 1024 * 1024,
        "invalid envelope"
    );
    let cipher =
        XChaCha20Poly1305::new_from_slice(key).map_err(|_| anyhow::anyhow!("invalid key"))?;
    let nonce = XNonce::try_from(&b[..24]).map_err(|_| anyhow::anyhow!("invalid nonce"))?;
    Ok(Zeroizing::new(
        cipher
            .decrypt(&nonce, Payload { msg: &b[24..], aad })
            .map_err(|_| anyhow::anyhow!("authentication failed"))?,
    ))
}

/// A key for one purpose, derived from the master key under `label`: what one purpose
/// signs can never be taken for another's, and the master key itself signs nothing.
fn derive(master: &[u8; 32], label: &str) -> Zeroizing<[u8; 32]> {
    let mut mac = Hmac::<Sha256>::new_from_slice(master).expect("HMAC key");
    mac.update(label.as_bytes());
    Zeroizing::new(mac.finalize().into_bytes().into())
}
/// What `data` is looked up by when it may be guessed (a voucher code, say), which a plain
/// hash lets anyone holding the database test: an HMAC under the key derived for `label`.
pub fn keyed_hash(master: &[u8; 32], label: &str, data: &[u8]) -> Vec<u8> {
    let key = derive(master, label);
    let mut mac = Hmac::<Sha256>::new_from_slice(&*key).expect("HMAC key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
/// `data` readable by anyone but changeable by no one: `<data>.<tag>`, both base64url,
/// the tag an HMAC under the key derived for `label`.
pub fn sign(master: &[u8; 32], label: &str, data: &[u8]) -> String {
    let key = derive(master, label);
    let mut mac = Hmac::<Sha256>::new_from_slice(&*key).expect("HMAC key");
    mac.update(data);
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(data),
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}
/// The data of a token [`sign`] made under `label`. The tag is compared in constant time.
pub fn verify(master: &[u8; 32], label: &str, token: &str) -> Option<Vec<u8>> {
    let (data, tag) = token.split_once('.')?;
    let (data, tag) = (
        URL_SAFE_NO_PAD.decode(data).ok()?,
        URL_SAFE_NO_PAD.decode(tag).ok()?,
    );
    let key = derive(master, label);
    let mut mac = Hmac::<Sha256>::new_from_slice(&*key).expect("HMAC key");
    mac.update(&data);
    mac.verify_slice(&tag).ok()?;
    Some(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_tokens_hold_their_data_for_their_purpose_only() {
        let (key, data) = ([5; 32], b"abc:1".as_slice());
        let token = sign(&key, "one", data);
        assert_eq!(verify(&key, "one", &token).as_deref(), Some(data));
        assert_eq!(verify(&key, "two", &token), None);
        assert_eq!(verify(&[6; 32], "one", &token), None);
        let (body, tag) = token.split_once('.').unwrap();
        let other = URL_SAFE_NO_PAD.encode(b"abc:2");
        for bad in [
            format!("{other}.{tag}"),
            format!("{body}.{}", &tag[1..]),
            format!("{body}."),
            body.to_string(),
            String::new(),
            format!("{token}."),
        ] {
            assert_eq!(verify(&key, "one", &bad), None, "{bad}");
        }
    }
}
