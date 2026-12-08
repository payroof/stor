# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.3.0] - 2026-12-08

Requires Payroof 0.5.0 or later (reconciliation uses its transfers listing and `orphaned` events).

### Added
- A Content tab (`Date · Requires · Title · Text · Media`): what holding something unlocks. A row is public, or requires SKUs and/or paid orders; a Date schedules it. Created with two sample rows for new stores, and offered as `Content.csv`.
- `GET /v1/library`: everything a viewer can open now, newest first, in pages with a signed cursor. The viewer is an access key (`Authorization: Bearer`, open CORS, no cookie) or the storefront's customer, whose bag key, orders and their keys count. A Library page at `/library`, reachable from the header and from a delivered order.
- Media references in Catalog `Images` and Content `Media`: Google Drive files (sharing links or `drive:<ID>`) or HTTPS links. Drive files are never stored: `GET /media/{token}` streams them from Drive with `Range`, through HMAC capability links (public catalog images last until the end of the next UTC day, the library's `content_link_seconds`, default 1 hour). Only images, video, audio and PDF are served.
- Config: `content_link_seconds` and `[limits] media_per_minute` (default 600). The service account needs the Drive API enabled and the scope `drive.readonly`.
- `store.library` in the catalog response, and `media-src` in the storefront's CSP.
- A Codes tab (`Code · SKU · Order`, optional, never added by Stor, offered as `Codes.csv`): a pool of per-unit deliveries (license keys, vouchers, links, seats). A product with codes delivers one per unit sold (one per purchase for a product with an access period, renewals included), beside its Delivery text. What can be bought is the smaller of Stock and the free codes. Codes are held at checkout like stock, handed out in the order of the rows when the payment confirms in the same transaction that takes the stock (`late_payment` when too few are left), sealed, and found by a keyed hash. An outbox writes the order into each code's Order cell, finding the row by its code when it writes. Until a read that began after that write, Stor's own assignment stays authoritative, as for Access. Up to 50,000 rows, read in pages. With the tab deleted (it is not made again) the products that had codes can't be sold, and STATUS says so.
- Catalog `Ask`: up to 5 questions per product (one per line, 100 characters each, ` (optional)` ends an optional one). The storefront asks them on the product page, and answers (up to 1000 characters, plain text) travel with the bag line in `PUT /v1/cart/{sku}` as `answers`. They are sealed with the bag line and the order, shown in the order, appended to History in its new last column `Answers` as `Question: answer` lines, and available to code through `commerce::ask::of_order`. A changed question set voids stored answers. New errors `400 invalid_answers` and `409 answers_required`.
- Catalog `From` and `Until`: a sale window. Before `From` a product is listed with when it goes on sale ("On sale from …") and can't be added or checked out; from `Until` on it is not listed and can't be bought; both are `409 not_on_sale`, renewals included. An order made inside the window and paid later still completes. The catalog gives `on_sale`, `on_sale_from`, `on_sale_until` and `questions`; cart items give the same, with `answers` and `answered`.
- `crypto::keyed_hash`, an HMAC under a key derived for one purpose, to look up values that may be guessed.
- One payment path: `commerce::payment::apply` takes a set of observed transfers for an order in a transaction and is used by the webhooks and by reconciliation alike (exact totals, confirmed-only fulfilment, stock, codes and access taken atomically, `late_payment`, idempotent per transfer).
- The `orphaned` webhook event: a transfer taken back by a reorg is removed (the order goes `seen` to `partial` or `awaiting_payment`). Refused as `invalid_event` and logged for a transfer that is confirmed.
- Reconciliation: a worker asks the payment server's `GET …/references/{reference}/transfers` for orders awaiting payment, partly paid or seen (every minute) and for expired or `manual_review` orders (every 15 minutes) until `reconcile_days` (default 7, 1-90) after their window ended, with the order's own connection (retired ones too). Answers must be about the order, in the exact shape. A `429` backs the connection off; 60 orders at most per tick. `orders.checked_at` and `connections.poll_after` record it.
- A payment to an order's address in another token or network is recorded (`stray_payments`, shown as `stray` in the order). Once confirmed, an order that isn't delivered is `manual_review`: its stock goes back on sale, the buyer is told what arrived and that the seller will sort it out, and it is never fulfilled automatically.
- History appends a row when an order enters `manual_review` too (a reviewed order that is later paid has a row for each). Stats leaves `manual review` rows out.
- Events: the Payments tab's optional `EVENTS` (an HTTPS URL) and `EVENTS SECRET` (Stor writes `whsec_…` into the sheet when it is empty). `order.paid`, `order.late_payment` and `order.manual_review` are queued in the status change's transaction (`event_outbox`, only for a store with a URL) and POSTed, signed (`Stor-Event-Id`, `Stor-Timestamp`, `Stor-Signature: v1=…`, Payroof's scheme), with the order, its answers and its access key but never its codes or delivery text. HTTPS on port 443 and public addresses only (DNS resolved and pinned per attempt, no redirects or proxy, response body unread), stores in parallel, retried with exponential backoff and jitter for a day, then marked failed. See [docs/events.md](docs/events.md).
- Config: `reconcile_days`.

### Changed
- Every API response gives media as `{"url", "type", "name"?}`: catalog `images` and an order item's `image` are no longer plain URLs.
- `Source` has two more methods, `file` and `download`, for Drive files. `commerce::order::view` and `checkout` take the address links are made on.
- **Start 0.3.0 with a new database**: the schema in `migrations/0001_initial.sql` changed in place. It gains `media`, `content`, `content_requirements`, `codes`, `code_outbox`, `stray_payments` and `event_outbox`, the `code_pool` and `stock_left` views, and new columns on `products`, `carts`, `orders`, `allocations`, `connections` and `stores`. `history_outbox` keeps one row per order and status.
- The Catalog header is `SKU · Title · Description · Price · Stock · Access · From · Until · Ask · Images · Delivery` (11 columns), and History's `SKU … Transaction · Answers`. Sheets with the old headers are not recognised as them. The Stats formulas still read the Catalog's SKU, Stock and Access (columns A, E and F) and History's first ten columns.
- `source::history::lines` takes the status the row records. Two more workers, `workers::start_reconcile` and `workers::start_events`, are started with the others.
- The Payments tab template gains `EVENTS` and `EVENTS SECRET` rows after `STATUS`.
- A confirmed transfer in another token or network no longer vanishes (see Added): a `confirmed` webhook for the order's address in another asset or chain now leaves the order in `manual_review` where it was ignored.
- Signatures changed: `commerce::cart::lines` takes the `App`, `commerce::cart::set` takes the answers, `commerce::inventory::take` takes the `App` (it assigns codes), and `catalog::Product` and `sheet::Row` gain the window and questions.

## [0.2.0] - 2026-11-29

### Added
- Access: a Catalog `Access` column (`lifetime`, or a period such as `1 month`) makes a product grant the buyer's key access. Apps, sites and scripts check it with `GET /v1/access` (`Authorization: Bearer <key>`, open CORS, no cookie).
- Keys chosen by the seller's app or site, passed in the product link's `#access=` fragment, or issued by Stor at checkout and shown with the delivery. `PATCH /v1/cart` sets the bag's key.
- Subscriptions and slots: quantity counts periods, renewing extends from the current end, and the Stock of a product with a period is how many keys may hold it at once.
- An Access tab, the record of who holds what: Stor appends each paid grant, and the merchant revokes, extends or adds rows. Changes take effect at the next sync. A deleted Access tab is written again with every known grant.
- The Stats tab's stock-left table counts the keys holding a product with a period.
- [docs/access.md](docs/access.md) with recipes for an app, an ad block and a README sponsor line.

### Changed
- The Catalog header is `SKU · Title · Description · Price · Stock · Access · Images · Delivery`.
- Dates are read as serial numbers, whatever the sheet's locale.
- A sheet whose tabs can't be told apart no longer gets new History tabs, and its STATUS line reports why.
- Rust 1.100.0 and updated dependencies (altcha 1.1, jsonwebtoken 12, sqlx 0.9.1, tokio 1.54, toml 1.2 and others).
- The database schema changed. Start 0.2.0 with a new database.

## [0.1.0] - 2026-10-25

First public release.

### Added
- Storefronts kept in Google Sheets: one request maps a subdomain to a sheet, and Stor prepares the Catalog, Branding, Payments, History and Stats tabs.
- Exact cryptocurrency checkout through Payroof, with QR codes, payment windows and partial payments that add up.
- Delivery of encrypted product text only after the payment is confirmed.
- Stock reservation at checkout, released when a payment window expires.
- Paid orders appended to the History tab, with a Stats tab for sales charts.
- Light, dark and automatic themes with optional custom CSS.
- Single static binary with embedded web UI and SQLite, a hardened Docker image, health endpoints and graceful shutdown.
