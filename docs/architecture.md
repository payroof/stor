# How Stor works

Customers pay the merchant's own address directly. Stor never holds a blockchain key,
only a Payroof key that creates payment addresses.

```text
POST /v1/stores {subdomain, source} --> sheet prepared (Catalog, Branding, Payments, Access, Content, History, Stats; Codes is optional and never added)
                                                        |
Google Sheet --> validated catalog --> cart --> reserved order --> Payroof payment address
                                                        |
             signed webhook / reconciliation poll --> one payment path --> order paid
                                                        |
                       delivery shown, row added to History, event sent to the seller
```

## Features in detail

- **One request**: a store is `subdomain = Google Sheet`, for good. Stor adds the tabs
  the sheet lacks, with sample products. Everything after that is edited in the sheet.
  Stor issues no keys and has no admin pages. Payroof Wallet creates a store in one
  click and fills in its Payments tab.
- **Exact checkout**: prices like `25 USDC, 0.01 ETH`, converted exactly to each token's
  smallest unit on every network the [Payroof](https://github.com/payroof/payroof)
  server offers it on, a QR code and a payment window. Partial payments add up across
  transfers.
- **Two sources of truth for payments**: a signed `seen`, `confirmed` or `orphaned` webhook,
  and a reconciliation worker that asks the payment server what an open order's address
  received (every minute; for an expired order at half its age, 15 minutes to a day, until
  `reconcile_days` after it expired, so a late payment is found). Both become the same transfers and go
  through one function, `commerce::payment::apply`, in one transaction: exact integer
  totals, confirmed-only fulfilment, stock, codes and access taken atomically, and
  idempotence per transfer, so a webhook and a poll racing over a transfer change nothing
  twice. An orphaned transfer is taken back unless it is confirmed (then it is refused).
  A transfer to the address in another token or network is a stray: recorded apart, it
  counts toward nothing and never blocks the order (a correct payment still delivers it,
  even after a wrong one). Once confirmed it is flagged to the seller for a refund
  (a History row and an `order.stray_payment` event); an order that expires with one goes
  to `manual_review`, like one that expires part-paid.
- **Events for the seller's own systems**: the Payments tab's `EVENTS` URL gets a signed
  JSON request when an order is paid, late, in review or has a stray payment to refund. The event is queued by a trigger
  in the status change's transaction (only for a store with a URL then), built when it is
  sent, and retried with backoff for a day; stores are delivered to independently, over
  pinned public addresses only. See [Events](events.md).
- **Light and dark**: the Branding tab's `Style` cell fixes a theme (`light` or `dark`)
  or leaves it to each visitor (`auto`), with optional CSS after it.
- **Sales in the sheet**: paid orders are appended to History. A Stats tab charts sales
  per day, token, network and product.
- **Delivery on confirmation**: each product's encrypted delivery text (a code, a
  link, instructions) is revealed to the buyer only after the payment confirms.
- **Inventory**: stock is reserved at checkout and released when a window expires.
- **Codes**: a product listed in the optional Codes tab delivers one code per unit.
  Codes are sealed and found by a keyed hash. Checkout holds them as it holds stock
  (what can be bought is the smaller of both); the payment's confirmation assigns the
  actual codes in the same transaction that takes the stock, or leaves the order
  `late_payment` when too few are left. An outbox writes each order into its code's
  Order cell, finding the row by its code at that time, and the assignment stays
  authoritative until a read of the tab that began after the write, as Access does.
- **Questions and sale windows**: a product's `Ask` questions are answered on the bag
  line (sealed, void when the questions change) and again checked at checkout; the
  answers are sealed with the order and go to History. `From` and `Until` gate listing,
  the bag and checkout, never an order already made.
- **Access**: a product can grant a key access for good or for a period, so an app, a
  site or a script can ask `GET /v1/access` whether its buyer paid. The sheet's Access
  tab is the record: Stor appends what payments grant, the merchant revokes, extends or
  adds there, and Stor answers from what it last read. See [Access](access.md).
- **Content**: a Content tab holds notes, files and links, each public or requiring
  SKUs and paid orders. A row is stored sealed (its words and media, bound to the store
  and the item), with its date and requirements in the clear to filter on. Its ID is a
  hash of its content, so it survives the row moving. `GET /v1/library` answers from
  the viewer's holdings: the same coverage the access check uses, plus their paid orders.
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
  integration/Project/order matching and idempotent event storage. Exact integer
  payment totals determine fulfillment, not display values or token symbols. A
  reconciliation answer is accepted only when its project, reference and address are the
  order's and every transfer is well formed (fields Stor doesn't know are ignored).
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
- Media links and library cursors are signed with keys derived from the master key (one
  label per purpose), so one can't stand for the other. A media link names a store, a
  file and an expiry, and opens nothing else: not another store's file, not a file
  no tab names, not a type Stor doesn't serve (files are served with `nosniff`, a sandboxing
  CSP and `inline` disposition). The library never shows what a row requires.
- Inventory reservation, expiration and delivery transitions are transactional.
  Remote calls run outside SQLite write transactions. Pending payment addresses and
  History rows persist across restarts and retry without exposing secrets.

## Operations

- `GET /healthz` reports liveness and `GET /readyz` readiness. The binary's
  `healthcheck [URL]` command probes readiness and the image uses it.
- `SIGTERM` drains HTTP requests, then stops the background workers.
- Pending payment addresses, History rows, Access grants, Codes orders and events persist
  and retry across restarts. Four workers run: commerce (expiry, payment addresses,
  retention), sync (sheets and their outboxes), reconcile (payment servers) and events (the
  sellers' endpoints).
- The schema is one file in [`migrations/`](../migrations), applied at startup.

## Running for years

Nothing a worker does grows with the number of rows it ignores, and nothing grows for good.
`tests/indexes.rs` asks SQLite for the plan of every hot query and fails on a table scan.

- **Reconciliation** keeps a `next_check` on each order that can still change (an index
  holds only those). A tick takes the 8 connections whose oldest question is the most
  overdue and asks 60 orders of each, oldest first; the next question is scheduled from
  the order's status and age. A payment server that answers `429` is skipped until it
  allows more. An order stops being asked about `reconcile_days` after it expired.
- **Events** are read by store and sequence. Each store has one `events_after`: a failing
  endpoint is tried once per backoff (20 seconds doubling to four hours) however long its
  queue, and never delays another store. After a day an event is failed, and failed events
  are forgotten after 30 days.
- **Outboxes** (History, Access, Codes) are served store by store, 100 rows a batch. A
  store whose sheet can't be written, or an order that can't be turned into rows, is
  retried later and delays only itself.
- **Retention** (once a minute, in batches of 500): unpaid orders that expired or failed
  go `reconcile_days` + 30 days after their window, with their stock holds; customers with
  no order go after 30 days unseen, and ones with nothing at all (no bag, order or key) after
  a day; received webhooks after 30 days; anti-abuse records when they expire. Paid orders,
  payments, codes and access are the records and stay.
- **Payment server load**: a store's token list is read again every 15 minutes, not at every
  sync, and webhooks have their own per-address limit (`webhook_per_minute`).
- **SQLite**: WAL, `synchronous=NORMAL`, a 5 second `busy_timeout`, 8 connections, the log
  capped at 64 MiB after a checkpoint, planner statistics refreshed when a connection closes.
  One writer at a time: every write that reads first begins with `BEGIN IMMEDIATE`.
- **Google's quota** is the real ceiling on how many stores one Stor serves: each sync reads
  a sheet. Raise `sync_seconds` before adding stores.
