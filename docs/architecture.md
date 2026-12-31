---
title: How Stor works
description: The payment path, security rules and what keeps a Stor server small for years.
---

# How Stor works

Customers pay the merchant's own address directly. Stor never holds a blockchain key,
only a Payroof key that creates payment addresses.

```text
POST /v1/stores {subdomain, source} --> sheet prepared (Store, Sections, Products, sample maps, Posts, Orders, Access, Stats, Payments, Tokens; Codes is optional and never added)
                                                        |
Google Sheet --> validated products --> cart --> reserved order --> Payroof payment address
                                                        |
             signed webhook --> one payment path --> state rules --> order paid
                                                        |
                       delivery shown, row added to Orders, event sent to the seller
```

## The payment path

Payroof's signed webhooks are the only source of payment events. One function,
`commerce::payment::apply`, records a transfer (`payments`, or `stray_payments` for another
token or network) at the address the order has on its chain (`order_addresses`), and the
order then becomes what one pure function, `commerce::rules::decide`, says from the timely
and confirmed totals, the time and the stock. The same function runs when the order's
deadline or hold end passes. A transfer is timely by its block's timestamp, never by when
the webhook arrived. See [the statuses](http-api.md) in the HTTP reference.

## Features in detail

- **One request**: a store is `subdomain = Google Sheet`, for good. Stor adds the tabs
  the sheet lacks, with sample products. Everything after that is edited in the sheet.
  Stor issues no keys and has no admin pages. Payroof Wallet creates a store in one
  click and fills in its Payments tab.
- **Exact checkout**: prices like `25 USDC, 0.01 ETH`, converted exactly to each token's
  smallest unit on every network the [Payroof](https://github.com/payroof/payroof)
  server offers it on, a QR code and a payment window. Partial payments add up across
  transfers.
- **One address, many orders** (`commerce::address`): a product's orders are paid to one address, so
  that small payments are collected for one fee. Under a write lock each order takes the first
  amount no open order waits for there: the price, or up to a hundredth more. A unique index makes
  two open orders of one amount impossible, an amount is used again only once no payment for its
  last order can be under way, and when a thousand are waited for a further address is used. A
  transfer goes to the order that asked for exactly its amount, one transfer an order, and stays
  with it. What fits none is an unclaimed payment (`unclaimed_payments`): an Orders row and a
  `payment.unclaimed` event, and nobody is credited.
- **Another token** (`order_quotes`): until something is paid, the buyer may change the token or network
  of an order. Its lines keep their price in every token from when it was made, and each amount it asks
  for is a quote of its own that stays payable, so a payment already on its way pays the order whatever
  its page shows. The first payment settles the token, which a trigger then holds fast.
- **Options and places** (`products.parent`): each is a product row of its own, with its stock, bag
  line, access and orders. What they share (text, questions, delivery, codes, address) stays on the
  product's row, and prices in a table of their own, so a new rate rewrites a few rows and not a
  hall of seats. Rows that didn't change are not written.
- **Blocks of seats** (`blocks`, `commerce::seats`): a stadium is a row for each of its blocks. A seat is
  told by its SKU, and becomes a product row when a buyer first takes it, in the same transaction. One
  that nobody has is forgotten. So fifty thousand seats cost what is sold of them, and the page loads the
  blocks first and the taken seats of one when it is opened.
- **Dollar rates** (`rates`): Stor asks CoinGecko once for all stores and tokens and keeps the answer
  for five minutes. A rate older than two hours prices nothing.
- **Strays**: a transfer to an order's own address in another token or network is recorded
  apart, counts toward nothing and never blocks the order (a correct payment still delivers
  it). Once confirmed it is flagged to the seller for a refund (an Orders row and an
  `order.stray_payment` event); an order that ends undelivered with one goes to
  `manual_review`.
- **Events for the seller's own systems**: the Payments tab's `EVENTS` URL gets a signed
  JSON request when an order is paid, late, in review or has a stray payment to refund. The event is queued by a trigger
  in the status change's transaction (only for a store with a URL then), built when it is
  sent, and retried with backoff for a day; stores are delivered to independently, over
  pinned public addresses only. See [Events](events.md).
- **Light and dark**: the Store tab's `Style` cell fixes a theme (`light` or `dark`)
  or leaves it to each visitor (`auto`), with optional CSS after it.
- **Sales in the sheet**: paid orders are appended to Orders. A Stats tab charts sales
  per day, token, network and product.
- **Delivery on confirmation**: each product's encrypted delivery text (a code, a
  link, instructions) is revealed to the buyer only after the payment confirms.
- **Inventory**: stock is reserved at checkout and released when an order ends unpaid, and
  reserved again, if still there, for a timely payment heard of late.
- **Codes**: a product listed in the optional Codes tab delivers one code per unit.
  Codes are sealed and found by a keyed hash. Checkout holds them as it holds stock
  (what can be bought is the smaller of both); the payment's confirmation assigns the
  actual codes in the same transaction that takes the stock, or leaves the order
  `late_payment` when too few are left. An outbox writes each order into its code's
  Order cell, finding the row by its code at that time, and the assignment stays
  authoritative until a read of the tab that began after the write, as Access does.
- **Questions and sale windows**: a product's `Ask` questions are answered on the bag
  line (sealed, void when the questions change) and again checked at checkout; the
  answers are sealed with the order and go to Orders. `From` and `Until` gate listing,
  the bag and checkout, never an order already made.
- **Access**: a product can grant a key access for good or for a period, so an app, a
  site or a script can ask `GET /v1/access` whether its buyer paid. The sheet's Access
  tab is the record: Stor appends what payments grant, the merchant revokes, extends or
  adds there, and Stor answers from what it last read. See [Access](access.md).
- **Mistakes are local**: each tab is read and published by itself. A wrong row is named in its
  own Status cell and on STATUS, and its tab's last good version stays live. Stor writes a
  cell only after reading the tab again and finding the row as it was, so a row moved or edited
  meanwhile is never overwritten.
- **Posts**: a row of the Posts tab is a post, free or opened by SKUs, any subscription, an order
  or its own price (a product of kind `post`, whose SKU is the post's ID, bought for good). Its body and media are sealed, bound to the store
  and the ID; its summary, dates and requirements are in the clear to filter on. `GET /v1/posts`
  answers from the reader's holdings: the same coverage the access check uses, plus their paid
  orders.
- **Recovery without accounts**: a buyer is a long-lived cookie, and the access key their order
  granted is what they carry to another device. Named there it opens what it holds and its
  delivered orders. A key is named by at most `devices_per_key` browsers, the newest: that bounds
  what a published key is worth, and never touches what a browser bought itself.
- **Media is never stored**: a sheet names Google Drive files (shared with Stor's service
  account) and links. Stor learns a Drive file's type and name once and keeps only that.
  A file is **streamed** from Drive when asked for, `Range` included, through
  `/media/{token}`, so the request deadline covers its headers and the body flows for as
  long as the viewer reads it. The token is a **capability**: an HMAC (under a key
  derived from the master key for this one purpose) over the store, the file and an
  expiry, checked in constant time, and honoured only while a tab still names the file
  and the file is an image, video, audio or PDF.
- **No build step on the web side**: dependency-free HTML, CSS and JavaScript,
  embedded into one static binary with SQLite.

## Security

- There are no merchant credentials: creation is proof-of-work plus per-client limits,
  and a store is changed only through its sheet. Customer host-only, HttpOnly,
  SameSite cookies isolate stores and customers. Browser mutations require same-origin
  headers.
- Payment servers are allowlisted (`payroof_origins`). Redirects/proxies are disabled.
  Google is called only at fixed origins with validated sheet IDs. Values Stor writes
  into a sheet are data, never formulas. Keep production HTTPS and narrowly configured
  trusted proxies. Never enable development in production.
- Payment keys, webhook secrets and delivery snapshots use tenant/connection-bound
  encryption. Back up SQLite **and** the master key securely. Do not log either.
- Webhooks verify HMAC over the exact raw body with timestamp/replay checks,
  integration/Project/order/chain/address matching and idempotent event storage. Exact
  integer payment totals determine fulfillment, not display values or token symbols.
- Outgoing events go only where a merchant's sheet says, so they are treated as a request
  to an untrusted address: HTTPS on port 443, every resolved address public (DNS is
  resolved and pinned per attempt), no redirects, no proxy, short timeouts, the response
  body never read. The signing secret is sealed in the database like the payment keys.
  Events never carry what is the buyer's alone (codes, delivery text).
- Access keys are bearer secrets: checks take them in a header, never a URL, and the
  storefront takes a seller's key from the URL fragment, which no server sees. Stor
  stores keys hashed for lookup and sealed for writing back. The check endpoint sets
  no cookie, needs no Origin and changes nothing, so its CORS is open.
- A grant from a payment stays in effect from Stor's own record until a sheet read that
  began after its append, so neither a slow sheet nor a revocation race loses a sale or
  keeps revoked access longer than one sync.
- Media links and feed cursors are signed with keys derived from the master key (one
  label per purpose), so one can't stand for the other. A media link names a store, a
  file and an expiry, and opens nothing else: not another store's file, not a file
  no tab names, not a type Stor doesn't serve (files are served with `nosniff`, a CSP
  that lets them do nothing but play, and `inline` disposition). A locked post is described by a summary kept
  apart from its sealed body, so its content can't leak through a view of the feed.
- Inventory reservation, settlement and delivery transitions are transactional.
  Remote calls run outside SQLite write transactions. Pending payment addresses and
  Orders rows persist across restarts and retry without exposing secrets.

## Operations

- `GET /healthz` reports liveness and `GET /readyz` readiness. The binary's
  `healthcheck [URL]` command probes readiness and the image uses it.
- `SIGTERM` drains HTTP requests, then stops the background workers.
- Pending payment addresses, Orders rows, Access grants, Codes orders and events persist
  and retry across restarts. Three workers run: commerce (deadlines and hold ends, payment
  addresses, retention), sync (sheets and their outboxes) and events (the sellers'
  endpoints).
- The schema is one file in [`migrations/`](../migrations), applied at startup.

## Running for years

Nothing a worker does grows with the number of rows it ignores, and nothing grows for good.
`tests/indexes.rs` asks SQLite for the plan of every hot query and fails on a table scan.

- **Deadlines**: an order only a webhook can change costs nothing. One still to be looked
  at has a `due_at` (just after its deadline, then at its hold end), in an index that holds
  only those; each second the 100 longest due are settled, each in its own transaction.
- **Events** are read by store and sequence. Each store has one `events_after`: a failing
  endpoint is tried once per backoff (20 seconds doubling to four hours) however long its
  queue, and never delays another store. After a day an event is failed, and failed events
  are forgotten after 30 days.
- **Outboxes** (Orders, Access, Codes) are served store by store, 100 rows a batch. A
  store whose sheet can't be written, or an order that can't be turned into rows, is
  retried later and delays only itself.
- **Retention** (once a minute, in batches of 500): unpaid orders that expired or failed
  go 30 days after their window, with their addresses and stock holds; customers with
  no order go after 30 days unseen, and ones with nothing at all (no bag, order or key) after
  a day; received webhooks after `received_events_days`; anti-abuse records when they expire. Paid orders,
  payments, codes and access are the records and stay.
- **Payment server load**: a store's token list is read again every 15 minutes, not at every
  sync, and webhooks have their own per-address limit (`webhook_per_minute`).
- **SQLite**: WAL, `synchronous=FULL`, a 5 second `busy_timeout`, 8 connections, the log
  capped at 64 MiB after a checkpoint, planner statistics refreshed when a connection closes.
  One writer at a time: every write that reads first begins with `BEGIN IMMEDIATE`.
- **Google's quota** is the real ceiling on how many stores one Stor serves: each sync reads
  a sheet. Raise `sync_seconds` before adding stores.
