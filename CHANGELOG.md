# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.14.1] - 2026-12-31

### Fixed
- A product sold by blocks of seats at several prices says `from` before the lowest, also while none is sold.

## [0.14.0] - 2026-12-31

### Breaking
- No upgrade from 0.13: start with an empty database.
- Items of an order are stored with their price in every token. `choice` of a product may be `nights`, and a map has `oval` and `blocks`.
- Store CSS: `.back-link` is gone. New stable classes are `.stands`, `.bowl` and `.stay`.

### Added
- An unpaid order can be paid with another token or on another network: the buyer changes it on the order's page, and keeps the order, its address and its window. A payment already sent in the token picked before still pays it. `PUT /v1/orders/{id}/payment`, and `payment_options` of an order.
- Blocks of seats: a cell like `Lower | 101 | 14 rows of 20` is a whole stand, and `rows of 3+3` has an aisle. A map of a stadium is a small table, up to 150,000 seats. Buyers open a block, pick their seats in it, or have the best ones side by side found for them.
- `Shape: oval` in a map shows its blocks as the bowl of a stadium around the field.
- Stays by the night: `Length: 1 night` in Hours, with a calendar to pick the days of arrival and leaving.
- Samples: a flat by the hour, by the night and by the month; a plane, a train and a bus with a choice of seats; football in a stadium, and basketball and hockey in one arena. Five maps to copy, and the section icons `home` and `plane`.

### Changed
- The way back from a product, a post and an order is in the header, in the place of the store's mark, and takes no line of the page. It returns to where the list was scrolled to.
- The pictures of a post lead to it from every list. On its own page they open large, as before.
- Small squares of a map show the letter of a seat named like `12 A`.

### Fixed
- Picking a place no longer changes its height or moves the map.

## [0.13.0] - 2026-12-31

### Breaking
- Store CSS: the class `.lock` is gone, and the parts of a product's page have moved. New stable classes are `.product-buybox`, `.player`, `.paywall` and `.unlock`.
- The cover in the `Preview` of a locked post is shown blurred behind what opens it.

### Added
- A player of Stor's own for video and audio, in the colours of the store: position, speed, sound, full screen, and keys (space, arrows, M, F).
- A locked post stands blurred, with what is inside and what opens it over it. The price of the post itself comes first.
- Photos of a product open full screen, and are stepped with arrows on the picture.

### Changed
- The page of a product: one card buys it. The price as the merchant wrote it, then the options under a heading of their own ("Choose a plan"), times, questions, and one line for the token and network that opens on demand.
- Times to book are picked in that card. The table of facts says what the seller wrote, without the list of accepted tokens.
- Pictures are shown whole everywhere, over themselves blurred where the shape differs. Lists, product pages and posts cropped them.
- The storefront's script and styles are split by page.

### Fixed
- A busy database no longer drops a queued event for good.
- Retries of events reach the four hours between attempts that were documented.
- Two stores created at once from one sheet are told `source_in_use`, not `subdomain_taken`.
- The limit of customers per store holds for visitors who come at once.
- An order's page no longer goes back to an older status when the payment window ends, polls slowly after it, and opens while something else is under way.
- The creation page works when `GET /v1/info` is late or fails.
- Errors of a proxy in front of Stor are told by their status.
- Copying twice in a row brings the icon back.
- `LICENSE-APACHE` holds the whole license.

## [0.12.0] - 2026-12-31

### Breaking
- No upgrade from 0.11: start with an empty database, and add the column `Slug` to Products and Posts.
- The addresses `/p/{sku}` and `/post/{id}` are gone. A product and a post are at `/{section}/{slug}`, both parts from the sheet.
- A section can't be called `v1` or `media`.

### Added
- `Slug` of a product and a post: what its address ends with. Empty, it is the SKU or the ID. It can be changed freely: orders, access and codes know an item by its SKU.
- An address left behind (another Slug, another section) leads to the new one until something else takes it.
- Two items at one address are told on the row, with the row that has it.
- `path` of products, posts, what unlocks a post, and the items of carts and orders; `GET /v1/pages/{section}/{slug}`.

### Fixed
- Links in Markdown to a store's own sections open in place.

## [0.11.0] - 2026-12-31

### Breaking
- No upgrade from 0.10: start with an empty database. Add the new columns to the sheet, or delete the Products and Posts tabs and create the store again.
- **Products** has the new columns `Section`, `Hours`, `Goal`, `Tags` and `Files`, **Posts** has `Section`, `Chapter` and `Preview`.
- **Store**: `Home` replaces `Layout`. In `GET /v1/catalog`, `store.sections` and `store.home` replace `store.layout` and `store.posts`.
- `/shop` and `/posts` are gone: every page is a section with an address of its own.

### Added
- **Sections**: a new optional tab with the pages of the store, each at `/{section}` with a title, an icon and a View. One is the front page. A button in the header opens a menu of them, in place of tabs and type filters. Without the tab, each type of product and the posts have a section.
- **Fourteen views**: grid, list, shelf, gallery, showcase, plans, agenda, places, support and campaigns for products; feed, library, media and course for posts.
- **Bookings**: the Type `booking` and the column `Hours`. Opening hours are written once for every week, with a length, a time zone, notice and closed days, and buyers pick times in a calendar.
- **Campaigns**: the Type `campaign` with a `Goal`. Stor counts what confirmed payments bought, without a rate, and shows how far it is, by how many and how long is left.
- **Files** of any kind, delivered with an order and downloaded by its buyers only: Drive files or links, always the current version, open for as long as the access lasts.
- `Preview` of a post: a cover, a sample or a trailer that everyone sees. `Chapter` and the order of the rows make a course, with its contents and the way from one lesson to the next.
- `Tags` to narrow a section down, and samples (video, audio) on a product's page.
- `GET /v1/posts` takes `section` and `outline`.
- A new sheet shows a store of every kind: 15 sections, 36 products and 18 posts with drawings, music and films of their own, served from the documentation site.

### Changed
- A donation or a campaign takes up to 10,000 units in a line, typed or stepped, and is thanked for once.
- A post's Media may be files of any kind. What a browser could run is sent as an attachment, never shown.
- The example map Timetable is replaced by Workspace: times are booked by `Hours`.

## [0.10.0] - 2026-12-29

### Breaking
- No upgrade from 0.9: start with an empty database, and add the new columns to the sheet (or delete the Products and Tokens tabs and let Stor add them again).
- **Products** has the new columns `Map`, `Date`, `Details` and `Address`. The Type `license` is now `software`. The Layout `plans` is gone: `shop` lays out every type its own way.
- **Tokens**: `Rate time` is a date that Stor writes. The formula in column N is gone.
- A product with options or places is bought by their SKUs. In orders, one more status is written into the sheet: `unclaimed payment`.

### Added
- **One address for each product.** All orders of a product are paid to its address and are told apart by their exact amount, so a hundred payments of ten cents are collected for one network fee. `Address` of a product, or `ADDRESS` in Payments for the whole store, set to `order` gives each order an address of its own, as before.
- **Options**: sizes, editions, kinds of ticket, periods. A line for each in Price (`VIP: 50 USD`), with its own Duration, Stock and Seats.
- **Maps**: draw a hall, a page or a week in a tab, a cell for each place, merged cells as one. Buyers choose on it, several at once. One map serves any number of products, each with its own prices and sales. New sheets come with three examples: Hall, Website, Timetable.
- **A layout for each type**, in the list and on the product's page: software is presented on a landing page, plans stand side by side, files are covers on a shelf, events go by date, ad places show what is free and when the next one is.
- `Date` and `Details` (facts such as `Where: Main hall`) of a product.
- The `payment.unclaimed` event and Orders row: a payment that no order asked for.
- `GET /v1/access` answers for a product when the key holds one of its options.
- `rates_url`: where dollar rates are read.

### Changed
- Stor reads dollar rates from CoinGecko itself, once for all stores. Google is not asked to fetch anything, so there is no **Allow access** to click.
- Pages show their shape while they load, in the light and the dark theme, in place of a spinner.
- A sync writes only what changed.

### Fixed
- The icon of the **View** button beside an order in progress had the colour of the button.
- `no USD rate for …: click Allow access` stayed after access was allowed: Google fetched the rates only while the sheet was open.

## [0.9.1] - 2026-12-28

### Changed
- The container image is published as soon as the checks pass, without waiting for the macOS
  archives. 0.9.0 was tagged but never published: this is the first release with its changes.

## [0.9.0] - 2026-12-28

### Added
- Events can go through a relay, so that sellers' endpoints do not learn the server's IP address. Set `relay` and `STOR_RELAY_TOKEN`. The relay is the one of Payroof 0.13, on Cloudflare Workers or on another machine, and one relay can serve both programs. Without `relay`, events are sent directly as before.

## [0.8.0] - 2026-12-28

### Breaking
- One name everywhere: the command, the configuration and the keys are called `stor`. Rename `STORTOP_MASTER_KEY` and `STORTOP_ALTCHA_KEY` to `STOR_MASTER_KEY` and `STOR_ALTCHA_KEY`. The values and the database stay valid. The crate is still `stortop`, which now installs the command `stor`.
- The container listens on port 8080 and reads `/etc/stor/stor.toml`. Set `bind = "0.0.0.0:8080"` in it.
- The example configuration calls the database `stor.db`. To keep yours, leave `database` as it is or rename the file while Stor is stopped.

## [0.7.2] - 2026-12-27

### Fixed
- A video or audio file from Google Drive plays when its link is opened in a tab of its own. It was a black page: the file's security policy also kept the browser's player from loading it.

## [0.7.1] - 2026-12-27

### Fixed
- The creation page's **Create** button is green again: in the light theme it was white on white.
- The Stats tab says `No sales yet` instead of `#VALUE!` until the first order.
- Text that was too faint in one of the themes: green buttons, marked text, the chosen filter.

### Changed
- **Access** and **Orders** open at once and fill in when the server answers. Dialogs and the bars no longer blur the page behind them, which was slow on large screens.
- The storefront shows its products without waiting for the buyer's orders.
- Stor's own scripts and styles are kept by the browser and only checked for changes (`ETag`), load in parallel, and don't count against `ordinary_per_minute`.

## [0.7.0] - 2026-12-27

Works with Payroof 0.10.0.

### Breaking
- No upgrade from 0.6: start with an empty database and a new sheet (or delete the old tabs and let Stor add the new ones).
- The sheet is laid out anew. **Store** replaces Branding and holds `STATUS`, **Products** replaces Catalog, **Posts** replaces Content, and **Orders** replaces History. The Catalog's `Access` column is `Duration`. `Stock` means one thing, how many you sell in all; how many may hold a product at once is `Seats`. Empty means no limit.
- `GET /v1/library` and `/library` are gone. `GET /v1/posts` and `/posts` replace them.
- `available` in the catalog and cart is `null` when there is no limit. `store.library` is `store.posts`, and `store.layout` is new.

### Added
- **Posts**: a feed mixing text, images, video, audio and files, from a line to a long article. Each is free, for subscribers, for the holders of chosen products, sold by itself, or several of these. A locked post shows its teaser, what is inside and what opens it. Several images are shown as a grid, slider, masonry or stack, and open full screen.
- **Markdown** in posts and product descriptions, with a few HTML tags. Files stand where the text places them.
- **Types**: a product is goods, a download, a license, a subscription, a service, a ticket, a slot or a donation, and the storefront words its button, price, stock and quantity to match. Shoppers filter by type.
- **Layouts**: the front page is a shop, a few plans side by side, or the feed. `auto` picks by what the store has.
- **Your access**: buyers see what their key holds, copy it or a link for another device, enter a key there, and renew. Delivered orders come back with the key (`GET /v1/orders`).
- `devices_per_key` (default 5): in how many browsers one key opens a store at a time.
- `Sold`, `Left` and `Status` columns in Products and `Status` in Posts, written by Stor: a mistake is named in its own row.
- `Show` hides a product without deleting it.
- Tabs are formatted for editing: your columns white, Stor's grey and marked, notes on every header, lists, checkboxes and coloured statuses.
- Rules for AI agents that edit the sheet, in the documentation.

### Changed
- Each tab is published by itself: a mistake in one no longer holds back the others.
- Columns are found by name, so they can be moved and new ones added. Stats finds them by name too.
- Products are listed in the order of the sheet.
- The customer cookie lasts 400 days and comes along on links to the store, so buyers keep their purchases.

## [0.6.0] - 2026-12-27

Requires Payroof 0.10.0.

### Breaking
- No upgrade from 0.5: start with an empty database.
- `URL` in a sheet's Payments tab, and `payments.url` in `POST /v1/stores`, is only the origin of the payment server, such as `https://api.example.com`. The key selects the project, so a URL with a path is refused.
- Payment webhooks must have the body of Payroof 0.10: `project_id`, and `block.height` as a number.

## [0.5.1] - 2026-12-26

Works with Payroof 0.7.0 and later.

### Added
- The container image is published for linux/amd64 and linux/arm64, each built natively.

### Changed
- The documentation and examples name no particular server: run your own, or use one you trust.
- The guide recommends a Wallet project with regular addresses (`bip32`, derived from the account's root key) for stores.

## [0.5.0] - 2026-12-26

Requires Payroof 0.7.0.

### Breaking
- No upgrade from 0.4.0: the schema is rewritten. Start with an empty database.
- Payroof's webhooks are the only source of payment events. The reconciliation worker, its schedule and the config key `reconcile_days` are gone, and a file that still has the key is refused. Payroof must send `index` and `block.time`; a webhook without them is a `400`.
- A buyer has an hour to pay (was 30 minutes). A transfer is in time by its block's timestamp, up to `inclusion_grace_minutes` after that hour. One mined later is never delivered automatically: its order goes to `manual_review`, even while stock remains.
- An order that ends undelivered goes to `manual_review` only when money confirmed. One with only unconfirmed transfers past its deadline is `expired`, and a full payment still unconfirmed `seen_hold_hours` later releases its stock and goes to `manual_review`.
- A webhook counts only at the address the order has on the transfer's chain. The Payments key needs `references` and `webhooks`, no longer `paths`.
- `manual_review` is no longer final against the clock: a timely `seen` or confirmation heard of later brings the order back.

### Added
- A documentation site, <https://payroof.github.io/stor/>, with a guide for getting started.
- Every destination of a reference is kept (`order_addresses`): addresses may differ between networks.
- Config `inclusion_grace_minutes` (0-60, default 5), `seen_hold_hours` (1-720, default 24) and `received_events_days` (30-365, default 30).
- When the payment server takes no new orders (`address_quota_exceeded`, `address_capacity`, `chains_not_ready`, `storage_low`), checkout answers `503 orders_unavailable`, the stock goes back, and the sheet's `STATUS` line says why.
- The order page says when a seen payment is waiting for confirmation after the window, and what a late or reviewed payment means.

### Changed
- One pure function (`commerce::rules::decide`) decides every order status. A worker settles orders whose deadline or hold end passed, 100 at a time.
- A webhook is answered 2xx only after its commit, and every database error, a full disk included, is a 5xx. Commits are synced to disk (`synchronous=FULL`), so a power cut cannot lose an acknowledged payment.
- Unpaid orders are forgotten 30 days after their window.

## [0.4.0] - 2026-12-21

Requires Payroof 0.6.0 or later (transfers and webhooks gain the payer's `from`).

### Added
- Payroof 0.6.0's `from` (the payer's address) on transfers and webhooks: stored with each payment (`payments.payer`, `stray_payments.payer`) and listed in events as `order.payment.payers`. Optional, so an older server still works.
- `retention`: what a long-running server forgets, once a minute in batches of 500. Orders that expired or failed with nothing paid go `reconcile_days` + 30 days after their window (with their stock holds); customers with no order go after 30 days unseen, and ones with no bag, order or key after a day (`customers.seen_at`, refreshed at most daily); received webhooks after 30 days; proofs and rate counters when they expire. Paid orders, payments, codes and access are kept.
- `[limits] webhook_per_minute` (default 6000): signed webhooks from a payment server's address no longer share the 120 a minute of ordinary requests.
- `tests/indexes.rs` asks SQLite for the plan of every hot query (workers, requests, retention) and fails on a table scan or a missing index. `tests/retention.rs` covers what is forgotten and what stays.
- `Cargo.toml` pins reflect the latest crates (chrono 0.4.46, getrandom 0.4.4, serde 1.0.230, serde_json 1.0.157, sha2 0.11.3, tokio 1.55.0, tracing 0.1.45, tracing-subscriber 0.3.24).

### Fixed
- **A wrong payment no longer blocks the order.** A buyer who first paid the wrong token or network and then paid correctly stayed in `manual_review` for good: the order was never delivered. Now an order is paid when its own token and network confirm in full, whatever else reached its address, even after the window while stock lasts. A stray transfer (another token or network) is recorded apart as before, counts toward nothing, and no longer changes the order or takes its held stock back; once confirmed it is flagged to the seller for a refund: a History row (Status `stray payment`, with its transaction; the Stats tab leaves it out) and a new `order.stray_payment` event, one for each stray transfer (the payload carries `order.stray_payment` with what arrived). An order whose window ends with something paid, or only a stray payment, still goes to `manual_review`, and an expired order that receives a stray payment goes there too. The storefront tells the buyer what arrived, and that the order still needs its own payment while it can be paid.
- `stray_payments.transaction_id`, `history_outbox.transfer` and `event_outbox.transfer` are new, with the triggers `history_stray_new`, `history_stray_confirmed`, `event_stray_new` and `event_stray_confirmed` (in `migrations/0001_initial.sql`, changed in place with the rest of 0.4.0).

### Changed
- **Reconciliation scales with what is open, not with what ever existed.** Each order that can still change has a `next_check` (`orders.checked_at` is gone), held in a partial index. A tick asks the 8 connections with the most overdue question about up to 60 orders each, oldest first, so one busy or rate-limited connection never holds back another. An expired order is asked about at half its age, between 15 minutes and a day, instead of every 15 minutes, and not at all after `reconcile_days`. Settled orders have no `next_check` and cost nothing.
- **Events are read by store, not scanned.** `stores.events_after` replaces each event's `next_attempt`: a failing endpoint is tried once per backoff (20 seconds doubling to four hours) however long its queue, instead of once a tick, and a store with a long queue no longer starves the others. Failed events are forgotten after 30 days by `events::prune` (run by `retention`).
- The History, Access and Codes outboxes are served store by store from an index. An order that can't be turned into rows (a corrupt record) is logged and retried in an hour instead of stopping every store's outbox for good; a store whose tab can't be written backs off alone.
- `commerce::inventory::expire` first looks (an indexed read) and takes the writer only when an order's window has ended, instead of a write transaction every second.
- A store's token list is read from the payment server every 15 minutes (`connections.viewed_at`), not at every sync of every store.
- The webhook's order lookup goes through `(store_id, connection_id, reference)` instead of scanning the store's orders.
- Unknown fields in webhooks and in the transfers listing are ignored instead of refused (the contract grows: `from`). Every field Stor uses is still checked, and a listing about another project, reference or address is still refused whole.
- Database: `synchronous=NORMAL` with WAL, a 64 MiB log cap, a 16 MiB page cache, planner statistics refreshed on close, a 10 second connection wait.
- `Dockerfile` builds on `rust:1.100.1-alpine3.25` (pinned by digest); the toolchain is 1.100.1.
- Code: `source::sheet` is split into reading (`read`) and the rows Stor writes (`template`); modules gain overview docs.
- **Start 0.4.0 with a new database**: `migrations/0001_initial.sql` changed in place (new columns `stores.events_after`, `customers.seen_at`, `connections.viewed_at`, `orders.next_check`, `payments.payer`, `stray_payments.payer`; `event_outbox.next_attempt` and `orders.checked_at` removed; indexes `order_due`, `order_window`, `order_mapping`, `order_dead`, `order_customer`, `order_access`, `event_queue`, `event_failed`, `store_events`, `customer_seen`, `received_age`, `altcha_expiry`, `history_due`, `access_outbox_due`, `code_outbox_due`, and `code_sku` now covers `order_id`; trigger `order_settled`).

### Fixed
- Every webhook for a store scanned all of its orders to find the one it was about.
- Any order or store failing in the History, Access or Codes outboxes stopped them for every store.
- `altcha_replay` was scanned whole every second, and a tick of reconciliation walked past every expired order older than `reconcile_days` to find the next one due.
- Customer rows were never removed, so a store eventually refused every new visitor (`customer_quota`).
- `received_events` and failed events grew without bound.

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
