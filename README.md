<p align="center">
  <img src="docs/assets/header.svg" alt="Stor: a Google Sheet becomes a storefront, takes a crypto payment, hears of it through a Payroof webhook and delivers" width="960">
</p>

<p align="center">
  <a href="https://github.com/payroof/stor/actions/workflows/ci.yml"><img src="https://github.com/payroof/stor/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/stortop"><img src="https://img.shields.io/crates/v/stortop.svg" alt="crates.io"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

# Stor

**Run an online store from a Google Sheet and get paid in crypto.** Products, posts, prices and
branding live in the sheet. Customers pay *your* address through a
[Payroof](https://github.com/payroof/payroof) server, and what they bought is delivered the
moment the payment confirms. Stor never holds a blockchain key.

Run your own server: one small binary, SQLite, no build step for the web pages. Every store
lives at a subdomain of yours, such as `your-name.example.com`.

## Why Stor?

| You want to | Stor gives you |
|---|---|
| Sell without building a shop | A store is `subdomain = Google Sheet`. Edit the sheet, the store follows |
| Keep the money | Customers pay your own address. Stor holds a Payroof key that makes addresses, never a wallet key |
| Price exactly | `25 USDC`, `0.01 ETH`: exact integer amounts per network, a QR code and a payment window |
| Deliver instantly | Codes, links or instructions appear only after the payment confirms |
| Sell access | Software, subscriptions and places your app checks with `GET /v1/access`; revoke or extend in the sheet |
| Sell anything | Goods, software, downloads, subscriptions, services, bookings, tickets, ad places, donations, campaigns: each has a page of its own kind |
| Lay it out as it should be | Fourteen views, from cards, a gallery and plans to a media library and a course. Each is a section with its own address, switched in the header. A new store shows all of them, filled with samples |
| Take bookings | Write the opening hours once. Buyers pick a day and a time in a calendar, or the nights of their stay |
| Deliver files | Any Google Drive file, downloaded by its buyers only, always in its latest version |
| Sell by the place | Draw a hall, a plane or a page in a tab, cell by cell. Buyers choose on it. One map serves any number of events |
| Fill a stadium | One cell is a whole block of seats, and rings of blocks are shown as the bowl they are. Buyers open a block and pick their seats, or let the page find the best ones together |
| Let buyers change their mind | An unpaid order switches to another token or network in place. A payment already on its way is not lost |
| Sell for cents | A product's orders share one address and are told apart by their exact amount: a hundred small payments are collected for one fee |
| Publish | Posts mixing text, images, video, audio and files, as a feed, a library, a player or a course: free, for subscribers, or sold one by one |
| Keep buyers without accounts | A buyer's access key brings their purchases back on another device |
| Give every unit a code | A Codes tab pools license keys or vouchers: held at checkout, handed out on payment, written back to the sheet |
| Ask and schedule | Questions before the bag, a sale window (`From`, `Until`) |
| Judge payments by the chain | A payment is in time by its block's timestamp, however late its webhook arrives. One made too late is left to you, never delivered by itself |
| Tell your own systems | A signed request to your `EVENTS` address when an order is paid, late or needs review |

## How it works

```text
  Google Sheet ──► Stor ──► Storefront ──► Bag ──► Order ──► Payroof address ──► Buyer pays
  Store  Sections   │       you.example.com         │            (one per product       │
  Products  Posts   │                               ▼             and network)          ▼
  Payments          │                       stock, codes held             Payroof sees the transfer
  Access            │                                                                   │
  Codes   Orders    │                                           signed webhook ◄────────┘
                    │                                           seen / confirmed / orphaned
                    │                                                    │
                    │                                                    ▼
                    │                                     one payment path, one set of rules
                    │                                        one transaction, idempotent
                    ▼                                                    │
       Orders row · Access row · Codes cell · signed event ◄───── delivered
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
| **Store** | Title, description, website, front page, theme and CSS | `STATUS` |
| **Sections** (optional) | The pages of the store: address, title, view, icon | What is in each, and what to fix |
| **Products** | What you sell: type, prices, options, duration, stock or seats, map, hours, goal, date, images, files, delivery, questions, sale window | Sold, left, and what to fix |
| **Posts** | Text, media, who may read it and its price | The ID, and what to fix |
| **Payments** | The Payroof `URL` and `KEY`, optionally `EVENTS` | `EVENTS SECRET` |
| **Tokens** | Which tokens prices use | The offered tokens, their dollar rates |
| **Maps** (optional) | A tab for each: seats, ad places, desks | |
| **Access** | Revoke, extend or add keys | Each paid grant |
| **Codes** (optional) | A pool of codes per SKU | The order of each code handed out |
| **Orders** | | One row per product line of each paid order |
| **Stats** | | Charts over Orders |

## HTTP interface

| Route | Purpose |
|---|---|
| `POST /v1/stores` | Create a store (proof of work, per-client limits) |
| `GET /v1/catalog`, `/v1/cart`, `POST /v1/checkout`, `GET /v1/orders` | The storefront |
| `GET /v1/access` | Does this key hold this product? (bearer key, open CORS) |
| `GET /v1/posts` | The feed, as a key or customer sees it |
| `GET /media/{token}` | A Drive file streamed through a signed link |
| `POST /v1/webhooks/{hook}` | Payroof's signed reports, the only source of payments |
| `GET /healthz`, `/readyz` | Liveness and readiness |

Details: [HTTP reference](docs/http-api.md).

## Documentation

Read it at **[payroof.github.io/stor](https://payroof.github.io/stor/)**, or here:

- [Getting started](docs/getting-started.md): from an empty sheet to a first sale
- [Configuration](docs/configuration.md): config keys, environment, Docker, running from source
- [Google Sheets](docs/google-sheets.md): every tab and column, posts, Markdown, codes, and rules for AI agents
- [Access](docs/access.md): licenses, subscriptions and ad slots, checked with one request, and the buyer's key
- [Events](docs/events.md): signed notifications to your own systems, and how to verify them
- [HTTP reference](docs/http-api.md): routes, store creation, store CSS, errors
- [How it works](docs/architecture.md): features, security, scaling and operations
- [Development](docs/development.md): checks and releases
- [Changelog](CHANGELOG.md)

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT](LICENSE-MIT), at your option.
