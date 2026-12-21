<p align="center">
  <img src="docs/assets/header.svg" alt="Stor: a Google Sheet becomes a storefront, takes a crypto payment, hears of it through a Payroof webhook and delivers" width="960">
</p>

<p align="center">
  <a href="https://github.com/payroof/stor/actions/workflows/ci.yml"><img src="https://github.com/payroof/stor/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/stortop"><img src="https://img.shields.io/crates/v/stortop.svg" alt="crates.io"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

# Stor

**Run an online store from a Google Sheet and get paid in crypto.** Products, prices and
branding live in the sheet. Customers pay *your* address through a
[Payroof](https://github.com/payroof/payroof) server, and what they bought is delivered the
moment the payment confirms. Stor never holds a blockchain key.

**Try it now at [stor.top](https://stor.top)**: your store lives at `your-name.stor.top`.
Or run your own server: one small binary, SQLite, no build step for the web pages.

## Why Stor?

| You want to | Stor gives you |
|---|---|
| Sell without building a shop | A store is `subdomain = Google Sheet`. Edit the sheet, the store follows |
| Keep the money | Customers pay your own address. Stor holds a Payroof key that makes addresses, never a wallet key |
| Price exactly | `25 USDC`, `0.01 ETH`: exact integer amounts per network, a QR code and a payment window |
| Deliver instantly | Codes, links or instructions appear only after the payment confirms |
| Sell access | Licenses, subscriptions and slots your app checks with `GET /v1/access`; revoke or extend in the sheet |
| Unlock content | A Content tab of notes, files, video and links for everyone, or only for holders |
| Give every unit a code | A Codes tab pools license keys or vouchers: held at checkout, handed out on payment, written back to the sheet |
| Ask and schedule | Questions before the bag, a sale window (`From`, `Until`) |
| Never miss a payment | Webhooks and a reconciliation worker feed one payment path, so a lost webhook or a late payment still arrives |
| Tell your own systems | A signed request to your `EVENTS` address when an order is paid, late or needs review |

## How it works

```text
  Google Sheet ──► Stor ──► Storefront ──► Bag ──► Order ──► Payroof address ──► Buyer pays
  Catalog           │        you.stor.top           │            (one per order)        │
  Branding          │                               ▼                                   ▼
  Payments          │                       stock, codes held             Payroof sees the transfer
  Access  Content   │                                                    │                   │
  Codes   History   │                                           signed webhook        reconciliation poll
                    │                                           seen / confirmed /    (every minute, then
                    │                                           orphaned              backing off)
                    │                                                    └─────────┬─────────┘
                    │                                                              ▼
                    │                                                  commerce::payment::apply
                    │                                                  one transaction, idempotent
                    ▼                                                              │
       History row · Access row · Codes cell · signed event ◄────── delivered ◄────┘
```

### The payment path

A transfer reaches an order three ways, and all three become the same `Transfer` applied
by one function in one SQLite transaction. A webhook and a poll racing over a transfer
change nothing twice.

```text
  webhook  seen ─────────┐
  webhook  confirmed ────┼──►  apply(order, transfers)  ──►  payments (one row per transfer)
  webhook  orphaned ─────┤         │                          stray_payments (other token/network)
  poll     list ─────────┘         ▼
                          confirmed total >= amount ?
                          │ yes                     │ no
                          ▼                         ▼
              take stock + codes + access      awaiting_payment / partial / seen
              ├─ all taken ──► delivered
              └─ nothing left ─► late_payment
```

### The order lifecycle

```text
                         address made                      window ends, nothing paid
  creating ─────────────────────────► awaiting_payment ───────────────────────────────► expired
     │                                     │  ▲                                           │
     │ Payroof unreachable                 ▼  │ transfer taken back (reorg)               │ a late, full
     ▼                                  partial ──► seen                                  │ payment
   failed                                  │         │                                    ▼
                                           │         │ confirmed total >= amount     delivered
                       window ends with    │         ▼                               or late_payment
                       something paid      │     delivered / late_payment
                                           ▼
                                     manual_review
                    (a stray transfer in another token or network is flagged to
                     the seller to refund, but never blocks a correct payment)
```

| Status | Meaning | Asked about at the payment server |
|---|---|---|
| `creating` | Stock held, payment address not made yet | no (a worker finishes it) |
| `awaiting_payment`, `partial`, `seen` | Open | every minute |
| `expired` | Window ended with nothing paid (a confirmed stray payment makes it `manual_review`) | at half its age, 15 minutes to a day, until `reconcile_days` |
| `manual_review` | The window ended with something paid but not the whole order | as `expired` |
| `delivered` | Paid in full and confirmed | no |
| `late_payment` | Paid, but nothing was left to deliver | no |
| `failed` | The payment address could not be made | no |

### Events for your own systems

```text
  status changes to delivered / late_payment / manual_review,
  or a stray payment (another token or network) confirms
        │  (same transaction, only if the store has EVENTS)
        ▼
  event_outbox ──► built when sent ──► POST https://your.hook   Stor-Signature: v1=HMAC
        ▲                                 │   HTTPS :443, public IPs only, no redirects
        │  backoff 20 s ... 4 h, a day     ▼
        └───────────── 2xx? ── no ────  store left alone until its next try
                         │ yes
                         ▼
                      forgotten
```

See [Events](docs/events.md) for the payload and how to verify it.

## Built to run for years

Stor runs on a 1 vCPU, 1 GB server. Every query a worker runs often is served by an index
(asserted by `tests/indexes.rs`), every worker does a bounded amount of work a tick, and
everything that grows has a retention rule.

| Concern | How it is bounded |
|---|---|
| Orders waiting on payment | Each has a `next_check`; a tick asks at most 8 connections x 60 orders, a rate-limited payment server is left alone, and an order stops being asked about `reconcile_days` after it expired |
| Unpaid and expired orders | Forgotten (with their stock holds) `reconcile_days` + 30 days after their window |
| Events | Read by store and sequence; a failing endpoint costs one attempt per backoff however long its queue; given up after a day, failed rows kept 30 days |
| Outboxes (History, Access, Codes) | Per store, 100 rows a batch; a store or an order that fails delays only itself |
| Visitors | A customer with nothing in the bag is forgotten after a day, one with a bag after 30 days; customers with orders stay |
| Webhooks, proofs, counters | Received webhooks are remembered 30 days; proofs and rate counters until they expire |
| SQLite | WAL, `synchronous=NORMAL`, `busy_timeout` 5 s, a 64 MiB log cap, planner statistics refreshed on close, one writer at a time (`BEGIN IMMEDIATE`) |
| Payment server load | A store's token list is read every 15 minutes, not at every sync |

## Install

The command is called `stortop`.

- **Homebrew:** `brew install payroof/tap/stor`
- **Cargo:** `cargo install stortop`
- **Docker:** `docker pull ghcr.io/payroof/stor:0.4.0` (see [`compose.yaml`](compose.yaml))
- **Prebuilt binaries:** download from [GitHub Releases](https://github.com/payroof/stor/releases).

## Quick start

You need a [Payroof](https://github.com/payroof/payroof) server (0.6.0 or later) and a
Google service account whose key file you give Stor.

```sh
export STORTOP_MASTER_KEY=$(openssl rand -hex 32)
export STORTOP_ALTCHA_KEY=$(openssl rand -hex 32)
curl -O https://raw.githubusercontent.com/payroof/stor/main/config/stortop.example.toml
# edit it: origin, store_suffix, payroof_origins, google_credentials
stortop stortop.example.toml
```

Open <http://127.0.0.1:8081> to create a store (or let Payroof Wallet do it in one click).
It is served at `http://<store>.stor.localhost:8081`. For Docker and production setup, see
[Configuration](docs/configuration.md).

## The sheet

Stor adds the tabs a sheet lacks, with sample rows, and recognises them by their header row,
whatever they are named.

| Tab | You write | Stor writes |
|---|---|---|
| **Catalog** | Products: SKU, title, price, stock, access, sale window, questions, images, delivery | |
| **Branding** | Title, description, website, theme and CSS | |
| **Payments** | The Payroof `URL` and `KEY`, optionally `EVENTS` | `STATUS`, `EVENTS SECRET` |
| **Tokens** | Which tokens prices use, and their rates | The offered tokens, the rate formulas |
| **Access** | Revoke, extend or add keys | Each paid grant |
| **Content** | Notes, files, links and who may open them | |
| **Codes** (optional) | A pool of codes per SKU | The order of each code handed out |
| **History** | | One row per product line of each paid order |
| **Stats** | | Charts over History |

## HTTP interface

| Route | Purpose |
|---|---|
| `POST /v1/stores` | Create a store (proof of work, per-client limits) |
| `GET /v1/catalog`, `/v1/cart`, `POST /v1/checkout`, `GET /v1/orders/{id}` | The storefront |
| `GET /v1/access` | Does this key hold this product? (bearer key, open CORS) |
| `GET /v1/library` | What a key or customer can open |
| `GET /media/{token}` | A Drive file streamed through a signed link |
| `POST /v1/webhooks/{hook}` | Payroof's signed reports |
| `GET /healthz`, `/readyz` | Liveness and readiness |

Details: [HTTP reference](docs/http-api.md).

## Documentation

- [Configuration](docs/configuration.md): config keys, environment, Docker, running from source
- [Google Sheets](docs/google-sheets.md): the tabs, prices, questions, sale windows, Codes, Access, History and Stats
- [Access](docs/access.md): licenses, subscriptions and ad slots, checked with one request
- [Events](docs/events.md): signed notifications to your own systems, and how to verify them
- [HTTP reference](docs/http-api.md): routes, store creation, store CSS, errors
- [How it works](docs/architecture.md): features, security, scaling and operations
- [Development](docs/development.md): checks and releases
- [Changelog](CHANGELOG.md)

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option.
