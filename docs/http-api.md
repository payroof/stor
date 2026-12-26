---
title: HTTP API
description: Every route, status and error code of Stor, with store creation and store CSS.
---

# HTTP API

Routes, store creation, the storefront, store CSS, requests, responses and errors. To run a server,
see [Configuration](configuration.md).

## HTTP routes

Store creation goes to the configured Stor origin (or one of its `origin_aliases`).
Storefront requests go to `{store}.{store_suffix}`. Host identity is part of tenant
isolation.

| Auth | Method · route | Body / result |
|---|---|---|
| Public | `GET /v1/info` | `share_with` (the account to share a sheet with), `store_suffix` |
| Public | `GET /v1/templates/{Tab}.csv` | A new store's tab as Stor would add it, for making it by hand: `Catalog`, `Tokens`, `Branding`, `Payments`, `Access`, `Content`, `Codes` or `History` (Stor's own host only. Else `404`) |
| Public | `GET /v1/altcha?purpose=store` | Store-creation proof challenge |
| Proof | `POST /v1/stores` | `subdomain`, `source`, optional `payments`, `altcha` → `201` |
| Public | `GET /v1/altcha?purpose=checkout` | Store-bound checkout challenge |
| Public | `GET /` · `GET /p/{sku}` · `GET /library` | Storefront page. `/p/{sku}` is a product's own URL (same page, same headers, `sku` follows the catalog rules, else `404`). `/library` is the library view (store hosts only) |
| Cookie | `GET /v1/catalog` · `GET /v1/cart` | Catalog / current cart |
| Cookie | `PUT /v1/cart/{sku}` | `{"quantity":2}` → **set**, not increment. With questions: `{"quantity":2,"answers":["Ada",""]}` ([answers](#questions-and-sale-windows)) |
| Cookie | `DELETE /v1/cart/{sku}` · `DELETE /v1/cart` | Remove item / clear cart |
| Cookie | `PATCH /v1/cart` | `{"access":"<key>"}` or `{"access":null}`: the access key the bag buys for |
| Cookie + proof | `POST /v1/checkout` | `asset`, `skus`, `altcha` → order for one payment group |
| Cookie | `GET /v1/orders/{id}` | Customer-scoped order and confirmed delivery |
| Access key | `GET /v1/access[?sku=]` | `Authorization: Bearer <key>` → what the key holds. No cookie, open CORS. See [Access](access.md) |
| Access key, or cookie | `GET /v1/library[?limit=&cursor=]` | What the viewer can open now, from the Content tab. With `Authorization: Bearer <key>`: no cookie, open CORS, read-only. Without: the customer cookie. See [Library](#library) |
| Link | `GET /media/{token}` | A Drive file, streamed. The link is the credential. See [Media](#media) |
| HMAC | `POST /v1/webhooks/{hook}` | Raw signed payment event |

There is nothing else: no store keys, sessions, admin pages or edit routes. A store is
edited only in its Google Sheet. `/healthz` and `/readyz` are process and readiness
probes. Stor's origin serves a one-form creation page at `/`.

## Create: one request

```json
{"subdomain":"my-store","source":"https://docs.google.com/spreadsheets/d/1bEH…B88g/edit?gid=0#gid=0",
 "payments":{"url":"https://api.example.com","key":"prf_…"},
 "altcha":{"challenge":{},"solution":{}}}
```

→ `201 {"store":"my-store","url":"https://my-store.example.com","aliases":[]}`, `aliases` lists the store's addresses under `store_suffix_aliases`.

`source` is the sheet's link or bare ID. Share the sheet with `share_with` as
**Editor** first: Stor proves edit access while it prepares the sheet, and a store
exists only once that succeeded. The mapping `subdomain = sheet` is permanent. A
subdomain is never reused, and a sheet has one active store.

`payments` is optional. Payroof Wallet sends it: the payment server's origin and a key of
the project that can
only create payment addresses and register webhooks (`references`, `webhooks`). Stor writes both
into the sheet's Payments tab and keeps nothing else from the request. On the web page
the merchant fills in Payments later.

Preparing the sheet adds what it lacks, by content, whatever the tabs are named (an
empty tab, such as a new sheet's `Sheet1`, is reused): **Catalog** with 32 sample
products, **Tokens** (the payment server's tokens with USD rates), **Branding**,
**Payments**, and **History** with a **Stats** tab charting it.
Tabs already there and filled in are kept. See [Google Sheets](google-sheets.md).

| Code | Meaning |
|---|---|
| `400 invalid_subdomain` | 3–40 lowercase letters, digits or inner hyphens (not first or last) |
| `400 subdomain_reserved` | A name kept back for technical or ethical reasons (`www`, `login`, brands, `reserved_names`, `blocked_words`) |
| `400 invalid_source` | Not a Google Sheets link or ID |
| `400 invalid_payments` | URL not the origin of an allowed payment server, or an invalid key |
| `409 subdomain_taken` · `409 source_in_use` | Address taken (ever) · sheet already has a store |
| `422 source_unreachable` | Sheet missing or not shared with `share_with` |
| `422 source_read_only` | Shared without edit access |
| `422 source_invalid` | Two tabs look like the same role, or more than 30 tabs |
| `502 source_unavailable` | Google failed. Try again |
| `503 source_unavailable` | Stor has no Google credentials configured |
| `429 rate_limited` | Per-minute and per-day creation limits per client |

## Stores after creation

Every `sync_seconds` Stor reads the sheet: Branding (title, description, website,
style), Payments (URL, KEY), Tokens and the Catalog, then Content and, when the sheet has
it, Codes (the pool of per-unit deliveries; Stor never adds it). A changed URL or KEY registers Stor's
webhook with the payment server, which proves the key works. Catalog prices resolve
against the payment server's tokens. All of it is published in one transaction. A sheet
with a mistake keeps the last good catalog live, and Stor writes the outcome on the
Payments tab's STATUS line (`Live · 12 products`, or what to fix). Paid orders are
appended to History. A sheet that can't be read (deleted, or no longer shared) for
`deactivate_after_days` deactivates the store for good.

## Storefront

Storefronts show a product grid, each card opens that product's page at
`/p/{sku}` (History API navigation: Back/Forward, reloads and shared links work, an
unknown sku shows a not-found state). The product page has a gallery of up to 5
photos, payment options, the product's questions (if it asks any), quantity and add to
bag, a sold-out state, "On sale from …" before a sale window opens, and the
description with its line breaks preserved. Checkout offers shared-asset payment
choices, then a reserved order with address QR/copy, payment window, progress and
confirmed-only delivery. Recent public order IDs may be retained in sessionStorage.
Customer cookies still authorize every lookup.

`/ui.js` provides dependency-free, tested exact amount, request, toast, empty-state
and safe DOM helpers. Merchant content never becomes `innerHTML`. CSP is self-only except
`img-src https:` for product photos (loaded without a referrer) and `media-src https:`
for the library's video and audio: no external fonts,
scripts, connections, injected styles, or widened script permissions.
Public catalog `assets` contains only symbol/decimal/identity display metadata.
Orders use their own connection's `asset_display`, not a newer provider's metadata.
Unknown decimals are explicitly shown as atomic units, never guessed.

## Store theme and CSS · v1

The first word of `Style` on the sheet's Branding tab is the theme (any case):

| Style begins with | Behaviour |
|---|---|
| `light` or `dark` | The theme is fixed for every visitor and the visitor's switch is hidden |
| `auto`, or anything else | The default. The page follows the visitor's system, and the switch in the header lets them choose (kept on their device) |

Whatever follows the theme word is the store's CSS. A `Style` that does not begin
with one of the three words is all CSS and the theme is `auto`, as it always was.
The theme is `store.theme` in `GET /v1/catalog` (`auto`, `light` or `dark`). A fixed
theme is applied before the first paint by `/store-theme.js`, a same-origin script
that the CSP allows and that is empty for `auto`. It sets `data-lock` on `<html>`,
and `/theme.js` then sets `data-theme` (`light` or `dark`). To style one theme, scope
a rule with `:root[data-theme="dark"] .store { … }`.

The rest of `Style` is served as `/store.css` **after** the
standard stylesheet, only on that store's public host. CSS is not HTML. CSP blocks
external scripts, fonts and imports. Merchant CSS never reaches Stor's own page or
the Wallet.

| Semantic variable | Purpose |
|---|---|
| `--store-accent` | Primary actions and links |
| `--store-background` | Page canvas |
| `--store-surface` | Cards and sheets |
| `--store-text` | Main text |
| `--store-muted` | Secondary text |
| `--store-border` | Dividers and card outlines |
| `--store-radius` | Cards and sheets |
| `--store-font` | Local/system font stack |

Stable classes: `.store`, `.store-header`, `.store-brand`, `.store-hero` (title intro),
`.product-grid`, `.product-card`, `.product-title`, `.product-description`,
`.product-price`, `.product-action`, `.cart`, `.cart-item`, `.cart-summary`,
`.checkout`, `.payment`, `.delivery`. Other DOM details are internal.

```css
.store {
  --store-accent: #8062ce;
  --store-radius: 12px;
}
.product-title { letter-spacing: -.02em; }
:root[data-theme="dark"] .store { --store-accent: #f5a15c; }
```

Written in the cell as `dark` followed by the CSS, the first rule fixes the dark theme.

## Requests and responses

Health endpoints accept no body: `/healthz` returns `{"alive":true}`.
`/readyz` returns `{"ready":true}`, or an error when the database can't answer. Static browser resources are `/`,
`/app.js`, `/proof.js`, `/ui.js`, `/qr.js`, `/theme.js`, `/style.css` and `/favicon.svg`. `/store.css` and `/store-theme.js` are a store's own style and theme. They contain no credentials.
ALTCHA returns the challenge object. Solve it and submit
`{"challenge":{…},"solution":{…}}` with the purpose-bound operation.

On the tenant host, GET catalog establishes a host-only customer cookie:

```json
{
  "store": {
    "title": "My store",
    "description": "Digital goods",
    "website": null,
    "theme": "auto",
    "library": false
  },
  "status": {
    "status": "active"
  },
  "products": [
    {
      "sku": "guide",
      "title": "Guide",
      "description": "Download",
      "price": "$12",
      "images": [
        {
          "url": "https://cdn.example/guide.jpg",
          "type": "image"
        }
      ],
      "payment_options": [
        {
          "asset": "eip155:1/slip44:60",
          "amount": "1000"
        }
      ],
      "available": 10,
      "on_sale": true,
      "on_sale_from": null,
      "on_sale_until": null,
      "questions": [
        {
          "text": "Name on the receipt",
          "required": true
        }
      ]
    }
  ],
  "assets": [
    {
      "id": "eip155:1/slip44:60",
      "chain": "eip155:1",
      "network": "Ethereum",
      "symbol": "ETH",
      "decimals": 18
    }
  ]
}
```

GET cart, PUT `cart/guide` with `{"quantity":2}`, DELETE `cart/guide`, and
DELETE cart all return the resulting cart (200):

```json
{
  "items": [
    {
      "id": "guide",
      "sku": "guide",
      "title": "Guide",
      "quantity": 2,
      "on_sale": true,
      "on_sale_from": null,
      "questions": [],
      "answers": [],
      "answered": true,
      "payment_options": [
        {
          "asset": "eip155:1/slip44:60",
          "unit_amount": "1000",
          "line_total": "2000"
        }
      ]
    }
  ],
  "groups": [
    {
      "skus": [
        "guide"
      ],
      "payment_options": [
        {
          "asset": "eip155:1/slip44:60",
          "amount": "2000"
        }
      ]
    }
  ]
}
```

An empty cart is `{"items":[],"groups":[]}`. Quantities are 1–100. Any products can
share a cart. An order is paid with one asset, so `groups` splits the cart into as
few payments as a greedy cover finds: each group takes the asset most remaining
items accept (ties: first asset in order) and lists every asset its items share,
with totals. A cart whose items share an asset is one group.
DELETE removes, while PUT sets rather than increments. Browser mutations require
the exact tenant Origin and customer cookie.

## Questions and sale windows

A product's `questions` (from the Catalog's `Ask`) are `[{"text","required"}]`, at most 5.
Its answers belong to the bag line: send them with `PUT /v1/cart/{sku}` as `answers`, one
string per question in order, each trimmed, at most 1000 characters of plain text (an
optional question may be `""`). Left out, the line keeps the answers it has. A product that
asks nothing takes `[]` or none. A cart item shows its `questions`, its `answers` and
`answered` (every required question has an answer). The answers are kept sealed, bound
to the questions they answer: when the Catalog's `Ask` changes they are void, and
`answered` goes `false` until the buyer answers again.

| Code | Meaning |
|---|---|
| `400 invalid_answers` | Not one answer per question, longer than 1000 characters, or not plain text |
| `409 answers_required` | A required question has no answer: on `PUT`, and again at checkout |
| `409 not_on_sale` | The product's window isn't open: before `From`, or from `Until` on. At `PUT` and at checkout. An order already made is paid whatever happens to the window |

A catalog product carries its window: `on_sale` (open now, by the server's clock),
`on_sale_from` and `on_sale_until` (RFC 3339, or `null`). A product before its `From` is
listed with `on_sale: false`; from its `Until` on it is not listed. A bag line outside
its window stays in the bag, marked `on_sale: false` (with `on_sale_from` while it has
not opened), and joins no payment `group`.

POST checkout input:

```json
{"asset":"eip155:1/slip44:60","skus":["guide"],"altcha":{"challenge":{},"solution":{}}}
```

The proof placeholders must be replaced by real solved objects. `skus` names the
cart items the order pays for (normally one group). They must all be in the cart
(`409 cart_changed`) and accept `asset` (`409 incompatible_payment_options`). When the
payment server takes no new orders (its address quota or capacity is reached, it is short
of disk space, or it is still starting), checkout answers `503 orders_unavailable`, holds
no stock, leaves the bag, and the sheet's `STATUS` line says why. Any other failure to get
an address is `502 mapping_unavailable`. Once
the order has its address, only those items leave the cart. Checkout and
GET `/v1/orders/{id}` return the customer-owned immutable order:

```json
{
  "id": "ord_...",
  "status": "awaiting_payment",
  "chain": "eip155:1",
  "asset": "eip155:1/slip44:60",
  "amount": "2000",
  "paid": "0",
  "remaining": "2000",
  "address": "0x...",
  "asset_display": {
    "id": "eip155:1/slip44:60",
    "chain": "eip155:1",
    "network": "Ethereum",
    "symbol": "ETH",
    "decimals": 18
  },
  "items": [
    {
      "sku": "guide",
      "title": "Guide",
      "quantity": 2,
      "unit_amount": "1000",
      "image": null
    }
  ],
  "expires_at": "2026-10-08T12:30:00Z",
  "transaction": null,
  "stray": []
}
```

Each item of an order whose product asked questions carries `answers`:
`[{"question":"Name on the receipt","answer":"Ada"}]`, from the order's sealed copy.

An order has one payment address on each network the payment server watches for it; they
may differ, and `address` is the one on the order's own network. The buyer has an hour
(`expires_at`). Several payments count together, and each counts as **timely** when its
block's timestamp is no later than the **deadline**: `expires_at` plus
`inclusion_grace_minutes`. When its webhook arrives never matters.

| Status | Meaning |
|---|---|
| `awaiting_payment`, `partial` | Nothing, or only part, has been seen. `partial` goes back down when a reorganisation takes a transfer back (`orphaned`) |
| `seen` | The whole amount was seen in time and waits for confirmation. Stock stays reserved, also past the deadline, for `seen_hold_hours`. Nothing is delivered |
| `delivered` | The timely confirmed transfers reach `amount`, however late Stor hears of them. Final |
| `late_payment` | The same, but nothing is left to deliver (stock or codes). Final |
| `manual_review` | The merchant's to settle: confirmed transfers reach `amount` only with late ones; or a timely payment was still unconfirmed `seen_hold_hours` after the deadline; or the deadline passed with less than `amount` while something (part of it, or a stray transfer) confirmed. A timely confirmation still delivers it |
| `expired` | The deadline passed with nothing confirmed. A timely transfer heard of later brings it back (`seen`, if its stock is still there, or `delivered`) |
| `failed` | The order got no payment address |

A matching `confirmed` that completes the order changes the status to `delivered`,
sets `transaction`, and adds `"delivery":["Secret instructions","Secret instructions"]`
(one unit per unit bought; the periods of a product with a period are delivered once).
For a product with [codes](google-sheets.md#codes) each unit is a code taken from its pool
when the payment confirmed, and its Delivery text, if any, is the item's `instructions`.
An order whose pool ran short (rows deleted since checkout) is a `late_payment` instead,
with no delivery.
An order with a line that grants access also adds `"access":"<key>"`, the key it
granted (the bag's, or one Stor issued at checkout), and each item carries its
`access` (`null`, `lifetime` or a period). A key that already holds lifetime access to
a line's product is refused at checkout with `409 access_held`. A renewal whose access
ended and whose product has no unit left when the payment confirms is a `late_payment`.
What reaches the address in another token, or on another network, than the order asked
for counts toward nothing. The order lists it as `stray`, exactly as `paid` is, with the
token's display metadata when the connection knows it:
`[{"chain":"eip155:8453","asset":"eip155:8453/erc20:0x...","amount":"2500000","confirmed":true,"asset_display":{...}|null}]`
(`[]` when none). A stray transfer never blocks the order: it stays payable, and a correct
payment confirmed in time delivers it. Once a stray transfer is confirmed the storefront tells
the buyer what arrived and that the seller will sort it out, and the seller is told to refund
it: a History row (Status `stray payment`, with the transaction) and an `order.stray_payment`
[event](events.md), one for each stray transfer.
There is no cross-customer or cross-tenant order lookup.

Catalog products and cart items carry `access` and `renewal` (the bag's key holds the
product already, so buying it again extends it and takes no stock). The cart carries
`access`, the bag's key. For a product with a period, `available` is how many more keys
may hold it now and the quantity counts periods.

The Payroof server sends POST `/v1/webhooks/{hook}` with `Payroof-Id`,
`Payroof-Timestamp`, and `Payroof-Signature`. Webhooks are the only source of payment
events.

```json
{
  "id": "evt_...",
  "event": "confirmed",
  "project_id": "prj_...",
  "reference": "ord_...",
  "chain": "eip155:1",
  "asset": "eip155:1/slip44:60",
  "address": "0x...",
  "from": "0x...",
  "transfer": "tr_...",
  "transaction": "0x...",
  "amount": "2000",
  "index": 17,
  "block": {
    "height": 123,
    "hash": "0x...",
    "time": "2026-12-26T12:00:00Z"
  }
}
```

The signature is HMAC-SHA256 over `timestamp + "." + exact_raw_body` using the
subscription secret. It and the timestamp (±300 seconds) are checked before the body is
parsed. `from` (the payer) is optional; every other field shown is required, and unknown
fields are ignored.

- `event` is `seen`, `confirmed` or `orphaned` (a reorganisation removed a transfer). An
  `orphaned` event takes back a transfer that isn't confirmed; for one never heard of it
  does nothing. For a confirmed one it is refused (`400 invalid_event`): a payment server
  halts instead of orphaning what it confirmed.
- A transfer is one however often it is reported, by event `id` and by `transfer`. A
  confirmed one never goes back to `seen`, and one mined again after a reorganisation
  takes its new block's time.
- It counts for the order whose ID is `reference`, at the address that order has on
  `chain`. Anything else (another address, a chain the order has no address on, an unknown
  reference) is logged, remembered and answered 204: sending it again couldn't help.
- **204 means stored**: it is answered only after the commit. A database that can't be
  written, a full disk included, is a 5xx with nothing applied, and the server sends the
  event again. `503 order_initializing` asks the same while the order's address is being
  recorded. A body that can never be valid is a 4xx.
- Received events are remembered for `received_events_days` (30 at least).

`store.library` tells whether the store has any content, so a client can offer the
library only when it makes sense. `images` (and an order item's `image`, its first
image, or `null`) are [media](#media-objects).

## Media objects

Every response that holds media gives each one as `{"url", "type", "name"?}`. `type` is
`image`, `video`, `audio`, `file` or `link`. For a Google Drive file the type comes from
its MIME type (`file` for a PDF), `name` is its name in Drive and `url` is a link on the
store's own host (`https://shop.example.com/media/<token>`). For any other link, `url` is the
link as written and `type` comes from its extension (`link` otherwise).

## Library

`GET /v1/library` returns everything the viewer can open now, newest first:

```json
{
  "checked_at": "2026-11-01T10:00:00Z",
  "items": [
    {
      "id": "itm_4kQ1…",
      "date": "2026-10-30T00:00:00Z",
      "title": "Episode 3",
      "text": "New this week.",
      "media": [
        {
          "url": "https://shop.example.com/media/…",
          "type": "video",
          "name": "ep3.mp4"
        }
      ]
    }
  ],
  "next": null
}
```

An item is visible when its Date has come and its `Requires` are met: empty, or the
viewer holds one of its SKUs now (the same coverage as `GET /v1/access`, including grants
Stor appended and hasn't read back), or owns one of its orders, paid. Who is the viewer:

- **`Authorization: Bearer <access key>`** (`400 invalid_access_key` when malformed): the
  key's holdings, and the orders that granted that key. No cookie is read or set, no
  Origin is needed, CORS is open, so apps, servers and other sites may ask.
- **Without it**, the customer cookie (the storefront): the bag's key and the keys of the
  customer's own orders, and those orders.

`Requires` is never shown. `date` is `null` for an item without one (those come last).
`id` is stable while the row's content is: an app polling for news compares IDs.
Pages: `limit` (1–200, default 50) and `cursor`, the `next` of the page before (opaque,
signed by Stor: an edited or foreign one is `400 invalid_cursor`). `next` is `null` on the
last page. The media links of an item last `content_link_seconds` (default 1 hour): read
the library again for fresh ones.

## Media

`GET /media/{token}` on a store's host streams a Google Drive file the merchant shared
with Stor. Stor keeps no copy: the file comes from Drive as it is read, with `Range`
passed through (`206` with `Content-Range`, `416` when the range lies outside the file), so
video seeks and resumes. The token is an HMAC capability for one file of one store until
a time, made under a key derived from the master key for this purpose alone. Links to
public catalog images last until the end of the next UTC day (the same all day, so
browsers keep the file), those of the library for `content_link_seconds`. It is `404
not_found`, whatever the reason, when the signature or the host's store doesn't match, the
link has ended, no tab names the file any more, the type is not `image/*`, `video/*`,
`audio/*` or `application/pdf`, or Drive no longer shows it. A `502 media_unavailable` is
Drive failing.

The response carries `Accept-Ranges: bytes`, `Content-Length`, `Cache-Control: private,
max-age=<seconds the link has left>`, `X-Content-Type-Options: nosniff`,
`Content-Security-Policy: default-src 'none'; sandbox`, `Content-Disposition: inline` and
`Cross-Origin-Resource-Policy: cross-origin` (the link is the credential, and sellers'
sites and apps embed it). Media has its own rate limit (`media_per_minute`), and the
request deadline covers the headers only: the body is streamed for as long as it is read.

## Errors

Errors are `{"error":"invalid_quantity","message":"invalid quantity","request_id":"req_..."}`.
Use codes/status, not message wording. No error exposes credentials or SQL.

| HTTP | Meaning |
|---|---|
| 400 | Invalid input or proof |
| 401 | Invalid webhook signature, customer cookie, or missing access key |
| 403 | Origin or permission violation |
| 404 | Unknown tenant, order or media link |
| 405 | Method mismatch |
| 502 | Source or payment server failed (`source_unavailable`, `mapping_unavailable`, `media_unavailable`) |
| 408 | Request timeout |
| 409 | Taken subdomain or sheet, inventory or payment conflict, a product not on sale (`not_on_sale`) or a required question unanswered (`answers_required`) |
| 422 | Sheet unreachable, read-only or ambiguous |
| 413 | Body too large |
| 416 | A media range outside the file (`range_not_satisfiable`) |
| 429 | Rate limited |
| 500 | Unexpected or corrupt persisted state |
| 503 | Local database unavailable, no source configured, the payment server takes no new orders (`orders_unavailable`), or the order's payment address is still being created (`order_initializing`) |
