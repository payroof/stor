---
title: Configuration
description: The Stor configuration file, keys, Docker and running from source.
---

# Configuration

Stor reads one TOML file, passed as the only argument (`stor <config.toml>`). Start
from [`config/stor.example.toml`](../config/stor.example.toml), which documents
every key and its default.

## Config file

| Key | Purpose |
|---|---|
| `bind`, `origin` | Listen address and Stor's own origin (creation page, webhooks) |
| `origin_aliases` | Other origins of the same server, e.g. loopback next to a LAN address |
| `store_suffix` | Host suffix of stores: `<store>.<store_suffix>` |
| `store_suffix_aliases` | Other suffixes that reach the same stores. Store links use `store_suffix` |
| `database` | SQLite URL. Its directory must be writable |
| `payroof_origins` | Origins of the Payroof servers stores may connect to (at least one) |
| `google_credentials` | Service-account key file. Merchants share sheets, and the Drive files their media come from, with its account. The Google Cloud project needs the **Google Sheets API and the Google Drive API** enabled: Stor asks for the scopes `https://www.googleapis.com/auth/spreadsheets` (edit sheets) and `https://www.googleapis.com/auth/drive.readonly` (read the files shared with it) |
| `sync_seconds` | How often each sheet is read (30-3600, default 120) |
| `deactivate_after_days` | A sheet unreadable this long ends its store (default 7) |
| `content_link_seconds` | How long the media links of posts last (60-86400, default 3600). Links to product images last until the end of the next UTC day, whatever this says |
| `devices_per_key` | In how many browsers one access key opens a store at a time (1-1000, default 5). One more signs out the browser that entered it first. App and site checks (`GET /v1/access`) are not counted |
| `inclusion_grace_minutes` | A buyer has an hour to pay. A transfer is in time when its block's timestamp is no later than the end of that window plus this (0-60, default 5). When the webhook arrives never matters |
| `seen_hold_hours` | How long after that deadline a payment made in time but not yet confirmed keeps the order's stock reserved, before the order is left to the merchant (1-720, default 24) |
| `received_events_days` | How long a received webhook is remembered, to answer a repeat (30-365, default 30) |
| `development` | Allows HTTP origins. Events may also go to HTTP, other ports and private addresses. **Never in production** |
| `rates_url` | Where dollar rates are read: CoinGecko's `simple/price` by default, or one that answers the same way |
| `relay` | Sends [events](events.md#delivery) through this relay, an HTTPS URL, so that sellers' endpoints do not see the server's address. Omitted: directly. It is a [Payroof relay](https://payroof.github.io/payroof/operations#hide-the-server-address); one can serve both programs |
| `trusted_proxies` | CIDRs whose forwarding headers set the client IP |
| `reserved_names`, `blocked_words` | Store names refused whole (brands, phishing bait) and words refused in any name (sexual content, abuse, hate, illegal trade, fraud). The example file lists the defaults. Stor's technical names (`www`, `api`, `mail`, `login`, ...) are always reserved |
| `[limits]` | Body, rate, concurrency, stores per client per day, customers per store, `media_per_minute` (media files per client per minute, default 600: a video is read in many range requests) and `webhook_per_minute` (signed webhooks per payment server address per minute, default 6000). See the example file for every key and default |

## Environment

| Variable | Purpose |
|---|---|
| `STOR_MASTER_KEY` | Encrypts payment keys, webhook secrets, delivery data and posts, and (through keys derived from it for one purpose each) signs media links and feed cursors |
| `STOR_ALTCHA_KEY` | Signs proof-of-work challenges |
| `STOR_RELAY_TOKEN` | The token shared with the relay, 64 hex characters. Set it only together with `relay` |
| `RUST_LOG` | Log filter, e.g. `info` (JSON logs on stdout) |

Each key is 32 random bytes as 64 hex characters, and the first two must differ:

```sh
export STOR_MASTER_KEY=$(openssl rand -hex 32) \
       STOR_ALTCHA_KEY=$(openssl rand -hex 32)
```

Back up the database **and** the master key.

## Docker

[`compose.yaml`](../compose.yaml) runs `ghcr.io/payroof/stor:<version>` read-only,
without capabilities or privilege escalation, as UID 10001, with the database on a
named volume. Mount your config at `/etc/stor/stor.toml` and set
`bind = "0.0.0.0:8080"` and `database = "sqlite:///data/stor.db"` in it.

```sh
cp config/stor.example.toml stor.toml   # edit as above, plus origin,
                                              # store_suffix and payroof_origins
docker compose up -d                          # or add --build to build locally
curl -fsS http://127.0.0.1:8081/readyz
```

Stor needs a reachable Payroof server (`payroof_origins`) and wildcard DNS and TLS for
`*.<store_suffix>`.

## From source

Requires the Rust toolchain pinned in [`rust-toolchain.toml`](../rust-toolchain.toml).

```sh
RUST_LOG=info cargo run --locked --release -- config/stor.example.toml
```

With `google_credentials` set, open `http://127.0.0.1:8081` to create a store (or use
Payroof Wallet). It is served at `http://<store>.stor.localhost:8081`.
