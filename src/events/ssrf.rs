//! Outgoing requests to an address a merchant typed in a sheet, which must never reach
//! Stor's own network: the address is checked, resolved, and the exact IPs checked are
//! the ones connected to.
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use url::{Host, Url};

/// The URL if it is one Stor may send to: HTTPS on port 443 without credentials, and
/// not an address of a private network. `allow_private` (development) also allows HTTP,
/// other ports and private addresses. The name is resolved by [`client`], not here.
pub fn check(raw: &str, allow_private: bool) -> anyhow::Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| anyhow::anyhow!("is not a URL"))?;
    anyhow::ensure!(
        url.scheme() == "https" || (allow_private && url.scheme() == "http"),
        "must be an HTTPS URL"
    );
    anyhow::ensure!(
        url.username().is_empty() && url.password().is_none() && url.fragment().is_none(),
        "must not hold a login or a #fragment"
    );
    anyhow::ensure!(
        allow_private || url.port_or_known_default() == Some(443),
        "must use port 443"
    );
    match url.host() {
        None => anyhow::bail!("needs a host"),
        Some(Host::Ipv4(ip)) => {
            anyhow::ensure!(
                allow_private || !forbidden(ip.into()),
                "is a private address"
            )
        }
        Some(Host::Ipv6(ip)) => {
            anyhow::ensure!(
                allow_private || !forbidden(ip.into()),
                "is a private address"
            )
        }
        Some(Host::Domain(_)) => {}
    }
    Ok(url)
}

/// A client for one request to `url`, connecting only to the addresses its host resolves
/// to now, every one of them checked. TLS still verifies the host's name. It follows no
/// redirect, uses no proxy, and gives up quickly. A new client for each attempt: DNS is
/// never trusted for longer.
pub async fn client(
    raw: &str,
    allow_private: bool,
    timeout: Duration,
) -> anyhow::Result<(reqwest::Client, Url)> {
    let url = check(raw, allow_private)?;
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("needs a host"))?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| anyhow::anyhow!("needs a port"))?;
    let addresses: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::lookup_host((host, port)),
    )
    .await??
    .collect();
    anyhow::ensure!(!addresses.is_empty(), "host did not resolve");
    anyhow::ensure!(
        allow_private || addresses.iter().all(|a| !forbidden(a.ip())),
        "host resolves to a private address"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(3))
        .resolve_to_addrs(host, &addresses)
        .build()?;
    Ok((client, url))
}

/// Addresses that aren't the public internet: private, loopback, link-local, shared,
/// documentation, multicast and reserved ranges, and IPv6 outside global unicast.
fn forbidden(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => forbidden_v4(v),
        IpAddr::V6(v) => forbidden_v6(v),
    }
}
fn forbidden_v4(v: Ipv4Addr) -> bool {
    let o = v.octets();
    v.is_private()
        || v.is_loopback()
        || v.is_link_local()
        || o[0] == 0
        || o[0] >= 224
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || (o[0] == 192 && o[1] == 0)
        || (o[0] == 198 && (18..=19).contains(&o[1]))
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
}
fn forbidden_v6(v: Ipv6Addr) -> bool {
    let s = v.segments();
    (s[0] & 0xe000) != 0x2000
        || (s[0] == 0x2001 && (s[1] <= 0x1ff || s[1] == 0xdb8))
        || s[0] == 0x2002
        || v.is_loopback()
        || v.is_multicast()
        || v.is_unspecified()
        || v.to_ipv4_mapped().is_some_and(forbidden_v4)
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xffc0) == 0xfe80
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_public_internet_is_reachable() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fd00::1",
        ] {
            assert!(forbidden(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2606:4700::1111"] {
            assert!(!forbidden(ip.parse().unwrap()), "{ip}");
        }
    }
    #[test]
    fn a_url_is_https_on_443_without_a_login_or_a_private_address() {
        for ok in [
            "https://hooks.example/stor",
            "https://hooks.example:443/a?b=1",
        ] {
            assert!(check(ok, false).is_ok(), "{ok}");
        }
        for bad in [
            "http://hooks.example/stor",
            "https://hooks.example:8443/",
            "https://user:pw@hooks.example/",
            "https://hooks.example/#frag",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://10.0.0.1/",
            "ftp://hooks.example/",
            "hooks.example",
        ] {
            assert!(check(bad, false).is_err(), "{bad}");
        }
        // Development reaches the machine itself, over HTTP and any port.
        assert!(check("http://127.0.0.1:9000/hook", true).is_ok());
    }
}
