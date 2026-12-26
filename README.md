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
| Judge payments by the chain | A payment is in time by its block's timestamp, however late its webhook arrives. One made too late is left to you, never delivered by itself |
| Tell your own systems | A signed request to your `EVENTS` address when an order is paid, late or needs review |

## How it works

```text
  Google Sheet ──► Stor ──► Storefront ──► Bag ──► Order ──► Payroof address ──► Buyer pays
  Catalog           │        you.stor.top           │            (one per order         │
  Branding          │                               ▼             and network)          ▼
  Payments          │                       stock, codes held             Payroof sees the transfer
  Access  Content   │                                                                   │
  Codes   History   │                                           signed webhook ◄────────┘
                    │                                           seen / confirmed / orphaned
                    │                                                    │
                    │                                                    ▼
                    │                                     one payment path, one set of rules
                    │                                        one transaction, idempotent
                    ▼                                                    │
       History row · Access row · Codes cell · signed event ◄───── delivered
```

### The payment path

Payroof's signed webhooks are the only source of payment events. A transfer is recorded
once however often it is reported, and the order becomes what one set of rules says from
what it received, when, and what is left in stock.

```text
  webhook  seen ─────────┐
  webhook  confirmed ────┼──►  apply(order, transfer) ──►  payments (one row per transfer)
  webhook  orphaned ─────┘                                 stray_payments (other token/network)
                                                                  │
  deadline, hold end ───────────────────────────────────────────► rules
                                                                  │
        timely confirmed >= amount ──► delivered (or late_payment: nothing left)
        confirmed >= amount only with late transfers ──► manual_review
        otherwise ──► awaiting_payment / partial / seen, then expired or manual_review
```

A transfer is **timely** when its block's timestamp is no later than the **deadline**: the
order's hour to pay plus `inclusion_grace_minutes`.

### The order lifecycle

```text
                         addresses made                deadline, nothing confirmed
  creating ─────────────────────────► awaiting_payment ───────────────────────────────► expired
     │                                     │  ▲                                           │
     │ no address                          ▼  │ transfer taken back (reorg)               │ a timely
     ▼                                 partial · seen ── seen_hold_hours ──┐              │ payment
   failed                                  │        after the deadline     ▼              │ heard late
                                           │                        manual_review         │
                                           ▼                               │              │
                          delivered / late_payment  ◄──────────────────────┴──────────────┘
                                                        timely confirmation
```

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
| `POST /v1/webhooks/{hook}` | Payroof's signed reports, the only source of payments |
| `GET /healthz`, `/readyz` | Liveness and readiness |

Details: [HTTP reference](docs/http-api.md).

## Documentation

Read it at **[payroof.github.io/stor](https://payroof.github.io/stor/)**, or here:

- [Getting started](docs/getting-started.md): from an empty sheet to a first sale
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
