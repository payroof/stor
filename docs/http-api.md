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
| Public | `GET /v1/templates/{Tab}.csv` | A new store's tab as Stor would add it, for making it by hand: `Store`, `Sections`, `Products`, `Posts`, `Payments`, `Orders`, `Access`, `Tokens`, `Codes`, or an example of a map: `Hall`, `Stadium`, `Arena`, `Plane`, `Train`, `Bus`, `Website`, `Workspace` (Stor's own host only. Else `404`) |
| Public | `GET /v1/altcha?purpose=store` | Store-creation proof challenge |
| Proof | `POST /v1/stores` | `subdomain`, `source`, optional `payments`, `altcha` → `201` |
| Public | `GET /v1/altcha?purpose=checkout` | Store-bound checkout challenge |
| Public | `GET /` · `/{section}` · `/{section}/{slug}` | Storefront page, one document for all (store hosts only). A malformed `section` or `slug` is `404`. An address a product or post had before is `307` to the one it has now |
| Public | `GET /v1/pages/{section}/{slug}` | What stands at an address: `{"kind":"product","id":"mug","path":"/shop/mug"}`, `kind` `product` (`id` is its SKU) or `post`, `path` where it is now. Nothing: `404` |
| Cookie | `GET /v1/catalog` · `GET /v1/cart` | Catalog / current cart |
| Cookie | `GET /v1/products/{sku}/map` | The [places or times](#options-and-places) of a product sold by them |
| Cookie | `GET /v1/products/{sku}/map/{block}` | The [seats](#blocks-of-seats) of a block that are not simply free |
| Cookie | `POST /v1/cart` | `{"skus":["show~A5","show~A6"],"answers":["Ada"]}`: one of each, all of them or none |
| Cookie | `PUT /v1/cart/{sku}` | `{"quantity":2}` → **set**, not increment. With questions: `{"quantity":2,"answers":["Ada",""]}` ([answers](#questions-and-sale-windows)) |
| Cookie | `DELETE /v1/cart/{sku}` · `DELETE /v1/cart` | Remove item / clear cart |
| Cookie | `PATCH /v1/cart` | `{"access":"<key>"}` or `{"access":null}`: the access key the bag buys for |
| Cookie + proof | `POST /v1/checkout` | `asset`, `skus`, `altcha` → order for one payment group |
| Cookie | `GET /v1/orders` | The customer's orders, newest first, at most 50. See [Orders](#orders) |
| Cookie | `GET /v1/orders/{id}` | One of them, with its confirmed delivery |
| Cookie | `PUT /v1/orders/{id}/payment` | [Another token or network](#changing-the-token) for an order nobody has paid yet |
| Access key | `GET /v1/access[?sku=]` | `Authorization: Bearer <key>` → what the key holds. No cookie, open CORS. See [Access](access.md) |
| Access key, or cookie | `GET /v1/posts[?limit=&cursor=&unlocked=&section=&outline=]` · `GET /v1/posts/{id}` | The feed, or one post, as this reader sees it. With `Authorization: Bearer <key>`: no cookie, open CORS, read-only. Without: the customer cookie. See [Posts](#posts) |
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
empty tab, such as a new sheet's `Sheet1`, is reused): **Store**, **Sections**, **Products** with a sample of
each type, the sample maps (**Hall**, **Stadium**, **Arena**, **Plane**, **Train**, **Bus**, **Website**, **Workspace**), **Posts** with a few samples, **Orders** with a **Stats** tab charting it, **Access**,
**Payments** and **Tokens** (the payment server's tokens with USD rates).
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
| `422 source_invalid` | Two tabs look like the same role, or more than 60 tabs |
| `502 source_unavailable` | Google failed. Try again |
| `503 source_unavailable` | Stor has no Google credentials configured |
| `429 rate_limited` | Per-minute and per-day creation limits per client |

## Stores after creation

Every `sync_seconds` Stor reads the sheet: Store, Sections, Payments, Tokens, Products and their maps, Posts, Access and,
when the sheet has it, Codes (the pool of per-unit deliveries; Stor never adds it). A changed URL or KEY registers Stor's
webhook with the payment server, which proves the key works. Prices resolve
against the payment server's tokens. Each tab is published in one transaction, and one with a
mistake keeps its last good version live while the others go on. Stor writes the outcome in
each product's and post's Status and sums it up in the Store tab's STATUS (`Live · 12 products ·
40 posts`, or what to fix). Paid orders are appended to Orders. A sheet that can't be read (deleted, or no longer shared) for
`deactivate_after_days` deactivates the store for good.

## Storefront

A store is made of [sections](google-sheets.md#sections), each at `/{section}` and laid out by its
`view`. One of them, `store.home`, is the front page `/`. With several, a button in the header opens a
menu of them. A card opens the page of a product or a post at `/{section}/{slug}`, its `path`, both parts the merchant's (History API
navigation: Back/Forward, reloads and shared links work, an unknown one shows a not-found
state). A product's `kind` decides how its page looks, its button, how
its stock is worded and whether a quantity is asked. While a page is on its way its shape is shown. The product page has a gallery of up to 5
photos, payment options, the product's questions (if it asks any), quantity and add to
bag, a sold-out state, "On sale from …" before a sale window opens, and the
description, in Markdown. Checkout offers shared-asset payment
choices, then a reserved order with address QR/copy, payment window, progress and
confirmed-only delivery. **Access** shows the buyer's key and what it holds, and takes a key from
another device. **Orders** lists `GET /v1/orders`.

`/ui.js` provides dependency-free, tested exact amount, request, toast, empty-state
and safe DOM helpers. `/markdown.js` builds a merchant's Markdown as DOM nodes from an allowlist of
elements and checked links. Merchant content never becomes `innerHTML`. CSP is self-only except
`img-src https:` for product photos (loaded without a referrer) and `media-src https:`
for the posts' video and audio: no external fonts,
scripts, connections, injected styles, or widened script permissions.
Public catalog `assets` contains only symbol/decimal/identity display metadata.
Orders use their own connection's `asset_display`, not a newer provider's metadata.
Unknown decimals are explicitly shown as atomic units, never guessed.

## Store theme and CSS

The first word of `Style` on the sheet's Store tab is the theme (any case):

| Style begins with | Behaviour |
|---|---|
| `light` or `dark` | The theme is fixed for every visitor and the visitor's switch is hidden |
| `auto`, or anything else | The default. The page follows the visitor's system, and the switch in the header lets them choose (kept on their device) |

Whatever follows the theme word is the store's CSS. A `Style` that does not begin
with one of the three words is all CSS and the theme is `auto`.
The theme is `store.theme` in `GET /v1/catalog` (`auto`, `light` or `dark`). A fixed
theme is applied before the first paint by `/store-theme.js`, a same-origin script
that the CSP allows and that is empty for `auto`. It sets `data-lock` on `<html>`,
and `/theme.js` then sets `data-theme` (`light` or `dark`). To style one theme, scope
a rule with `:root[data-theme="dark"] .store { … }`.

The rest of `Style` is served as `/store.css` **after** the
standard stylesheets, only on that store's public host. CSS is not HTML. CSP blocks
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
`.section-switch`, `.section-tile`, `.section-title`, `.product-grid`, `.product-card`, `.showcase`, `.book`, `.row-card`,
`.board`, `.support`, `.campaign`, `.wall-tile`, `.library-row`, `.media-card`, `.lesson`, `.player`, `.paywall`, `.unlock`, `.times`, `.option`, `.map-grid`, `.map-place`, `.stands`, `.bowl`, `.stay`, `.product-title`, `.product-description`,
`.product-price`, `.product-buybox`, `.product-action`, `.plan`, `.post`, `.post-title`, `.cart`, `.cart-item`, `.cart-summary`,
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
the scripts and stylesheets it names, `/favicon.svg` and `/favicon.ico`. `/store.css` and `/store-theme.js` are a store's own style and theme. They contain no credentials.
ALTCHA returns the challenge object. Solve it and submit
`{"challenge":{…},"solution":{…}}` with the purpose-bound operation.

On a store's host, the first request to `/` or `/v1/…` without a customer cookie (other than an
access check) sets one, host-only. `GET /v1/catalog` answers (`status` is `draft` until the
store can take payments):

```json
{
  "store": {
    "title": "My store",
    "description": "Digital goods",
    "website": null,
    "theme": "auto",
    "home": "books",
    "sections": [
      {
        "slug": "books",
        "title": "Books",
        "description": "",
        "view": "shelf",
        "icon": "book",
        "products": ["guide"],
        "posts": 0
      }
    ]
  },
  "status": {
    "status": "active"
  },
  "products": [
    {
      "sku": "guide",
      "path": "/books/guide",
      "kind": "download",
      "opens": 0,
      "tags": ["Books"],
      "campaign": null,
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

A cart item and an order's item carry the `path` of their product or post too, `null` once the store
no longer lists it.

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

An empty cart is `{"items":[],"groups":[]}`. Quantities are 1–100, of a `donation` or a `campaign`
1–10,000. Any products can
share a cart. An order is paid with one asset, so `groups` splits the cart into as
few payments as a greedy cover finds: each group takes the asset most remaining
items accept (ties: first asset in order) and lists every asset its items share,
with totals. A cart whose items share an asset is one group.
DELETE removes, while PUT sets rather than increments. Browser mutations require
the exact tenant Origin and customer cookie.

## Questions and sale windows

A product's `questions` (from the Products tab's `Ask`) are `[{"text","required"}]`, at most 5.
Its answers belong to the bag line: send them with `PUT /v1/cart/{sku}` as `answers`, one
string per question in order, each trimmed, at most 1000 characters of plain text (an
optional question may be `""`). Left out, the line keeps the answers it has. A product that
asks nothing takes `[]` or none. A cart item shows its `questions`, its `answers` and
`answered` (every required question has an answer). The answers are kept sealed, bound
to the questions they answer: when the `Ask` changes they are void, and
`answered` goes `false` until the buyer answers again.

| Code | Meaning |
|---|---|
| `400 invalid_answers` | Not one answer per question, longer than 1000 characters, or not plain text |
| `409 answers_required` | A required question has no answer: on `PUT`, and again at checkout |
| `409 not_on_sale` | The product's window isn't open: before `From`, or from `Until` on. At `PUT` and at checkout. An order already made is paid whatever happens to the window |

A catalog product carries its window: `on_sale` (open now, by the server's clock),
`on_sale_from` and `on_sale_until` (RFC 3339, or `null`). A product before its `From` is
listed with `on_sale: false`; from its `Until` on it is not listed, except a campaign. A bag line outside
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
GET `/v1/orders/{id}` return the customer-owned order. What was bought never changes:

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
  "exact": true,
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
  "payment_options": [{"asset": "eip155:1/slip44:60", "amount": "2000", "asset_display": {}}],
  "stray": []
}
```

Each item of an order whose product asked questions carries `answers`:
`[{"question":"Name on the receipt","answer":"Ada"}]`, from the order's sealed copy.

With `exact`, other orders are paid to the same address and this one is told by its `amount`, to the
last digit: it may be a hair over the sum of the lines (a hundredth at most). One transfer of exactly
that amount pays it. Any other is the seller's to settle (`payment.unclaimed`), and `partial` and
`stray` never occur. Without it, the address is the order's own. See
[Addresses](google-sheets.md#addresses).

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
it: an Orders row (Status `stray payment`, with the transaction) and an `order.stray_payment`
[event](events.md), one for each stray transfer.

### Changing the token

Until something is paid, the buyer may pay with another token or on another network. The order stays
the same one: its address, its window, its stock, and what its lines cost, which was fixed for every
token when the order was made. `payment_options` lists what it can be paid with (`[]` once a payment
is under way or the window has ended), and

```json
PUT /v1/orders/{id}/payment
{"asset":"eip155:42161/erc20:0x..."}
```

answers the order with its new `asset`, `chain` and `amount`. It is `409 payment_started` when there is
nothing to change any more, `400 unsupported_asset` for a token not among the options, and
`409 amount_unavailable` when too many orders wait for that amount at a shared address.

Every amount an order has asked for stays its own. A payment sent just before the buyer changed their
mind still pays the order, which then goes back to that token. The first payment settles it: what
arrives in another token after that is a `stray` payment, or an unclaimed one at a shared address.

### Orders

`GET /v1/orders` answers `{"orders":[…]}`: the orders the customer placed, and the **delivered**
ones that granted the access key their bag names, so a buyer who entered their key on another
device finds what they bought. Each has `id`, `status`, `created_at`, `expires_at`, `asset`,
`amount`, `asset_display` and `items`. `GET /v1/orders/{id}` opens the same orders and no others.
Through a key, an order's `answers` are left out. There is no cross-tenant order lookup.


`kind` is the product's Type (`goods`, `software`, `download`, `subscription`, `service`, `booking`,
`ticket`, `slot`, `donation`, `campaign`), or `post` for a post sold by itself, which is in carts and orders and never
in the catalog: put it in the cart by the post's ID. `opens` is how many posts a product opens.
`available` is how many can be bought now, `null` when there is no limit. `description` is
Markdown, `date` a wall clock's time (`2027-01-15T19:00`, no time zone, or `null`) and `details` a list
of `{"name","value"}`. `price_from` says that `price` is the lowest of several. `free_at` is when a
product that is taken for a while is free again.

`store.sections` are the pages of the store in order, those with something in them: `view` is one of `grid`,
`list`, `shelf`, `gallery`, `showcase`, `plans`, `agenda`, `places`, `support`, `campaigns`, `feed`, `library`, `media`
and `course`, `products` the SKUs in it and `posts` how many posts it has. `store.home` is the slug of the front page, or `null` in
an empty store. A `campaign` is `{"goal":"6500","unit":"USD","raised":3050,"backers":12}`: what its delivered
orders bought at the listed prices, in the unit of its goal, and how many orders those are.

An item of a delivered order carries the `files` of its product, as [media](#media-objects), while the key
holds what gives access to them. They are the product's current ones.

### Options and places

`choice` is `""` for a product sold one way, `options`, `map`, `hours` or `nights`. One with choices is bought by the SKU
of one of them, never by its own (`400 choice_required`). `choices` counts them, `open_choices` those
that can be bought now, and `available` what they have left together.

`options` lists the options: `{"sku","name","price","payment_options","available","access","renewal",
"free_at"}`. Places are many, and are read by themselves, `GET /v1/products/{sku}/map`:

```json
{"rows": 9, "columns": 14, "oval": false,
 "cells": [{"r":0,"c":3,"h":1,"w":11,"text":"STAGE"}, {"r":2,"c":3,"h":1,"w":1,"sku":"show~A1"}],
 "tiers": [{"name":"Front","price":"$35","payment_options":[…]}],
 "places": [{"sku":"show~A1","name":"A1","tier":"Front","note":"","available":1,
             "access":null,"renewal":false,"free_at":null}],
 "blocks": []}
```

A cell is a label (`text`) or a place (`sku`), `r` and `c` where it begins and `h` and `w` how far it
reaches. A product booked by its [hours](google-sheets.md#hours) answers the same with `minutes` (how long each
time is) and `zone` in place of `rows`, `columns` and `cells`: its places are times by the clock there, named
`2027-01-15 14:00`, and those that have come are left out. For `nights` they are the days of arrival,
`2027-01-15`, and `nights` holds the hours of arrival and leaving: `{"from":"15:00","to":"11:00"}`. A bag line and an order's item name their product in `parent`.

#### Blocks of seats

A map may hold [blocks](google-sheets.md#stadiums): a cell with a `block`, which `blocks` tells of:

```json
{"code":"101","name":"101","note":"","tier":"Lower","access":null,
 "rows":14,"groups":[8,8],"free":212,"seats":"cup-final~101."}
```

`groups` are the seats of a row by the aisles between them, and a seat's SKU is `seats`, its row, a dot
and its number: `cup-final~101.5.12`. Put it in the cart like any place.
`GET /v1/products/{sku}/map/{block}` answers `{"seats":[…]}`, in the shape of `places`: those that are taken,
or the reader's own to renew. Every other seat is free. With `oval`, the rows and columns around the
middle of the map are the rings of a stadium.

Catalog products and cart items carry `access` and `renewal` (the bag's key holds the
product already, so buying it again extends it and takes no stock). The cart carries
`access`, the bag's key. For a product with a period, `available` is how many more keys
may hold it now (`null`: any number) and the quantity counts periods.

The Payroof server sends POST `/v1/webhooks/{hook}` with `Payroof-Id`,
`Payroof-Timestamp`, and `Payroof-Signature`. Webhooks are the only source of payment
events.

```json
{
  "id": "evt_...",
  "event": "confirmed",
  "project_id": "prj_...",
  "reference": "shop.guide",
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
- `reference` names the address: an order's own ID, or an address many orders share: `shop.sku` for a
  product of the store `shop`, `shop` for its common one (`shop~2…` for a further one, once every
  amount at the first is waited for). At an order's own address the transfer counts for that order.
  At a shared one it counts for the order that asked for exactly this amount of this asset there, and
  stays with it whatever is reported later; one that fits none is kept as unclaimed. Anything else (another address, a chain the order has no address on, an unknown
  reference) is logged, remembered and answered 204: sending it again couldn't help.
- **204 means stored**: it is answered only after the commit. A database that can't be
  written, a full disk included, is a 5xx with nothing applied, and the server sends the
  event again. `503 order_initializing` asks the same while the order's address is being
  recorded. A body that can never be valid is a 4xx.
- Received events are remembered for `received_events_days` (30 at least).

`images` (and an order item's `image`, its first
image, or `null`) are [media](#media-objects).

## Media objects

Every response that holds media gives each one as `{"url", "type", "name"?}`. `type` is
`image`, `video`, `audio`, `file` or `link`. For a Google Drive file the type comes from
its MIME type (`file` for a PDF, an archive, a program and the like), `name` is its name in Drive and `url` is a link on the
store's own host (`https://shop.example.com/media/<token>`). For any other link, `url` is the
link as written and `type` comes from its extension (`link` otherwise).

## Posts

`GET /v1/posts` returns the published posts, newest first, as the reader sees them:

```json
{
  "checked_at": "2026-11-01T10:00:00Z",
  "posts": [
    {
      "id": "episode-3",
      "section": "blog",
      "path": "/blog/episode-3",
      "chapter": "",
      "published_at": "2026-10-30T00:00:00Z",
      "updated_at": "2026-10-30T00:01:12Z",
      "title": "Episode 3",
      "teaser": "",
      "preview": [],
      "layout": "auto",
      "contains": {"video": 1},
      "words": 4,
      "free": false,
      "locked": false,
      "body": "New **this** week.",
      "media": [
        {"url": "https://shop.example.com/media/…", "type": "video", "name": "ep3.mp4"}
      ]
    },
    {
      "id": "field-notes",
      "section": "blog",
      "path": "/blog/field-notes",
      "chapter": "",
      "published_at": "2026-10-28T00:00:00Z",
      "updated_at": "2026-10-28T00:00:40Z",
      "title": "Field notes",
      "teaser": "How it was made.",
      "preview": [{"url": "https://cdn.example/cover.jpg", "type": "image"}],
      "layout": "slider",
      "contains": {"image": 3},
      "words": 850,
      "free": false,
      "locked": true,
      "unlock": [
        {"sku": "field-notes", "kind": "post", "title": "Field notes", "price": "$3", "access": "lifetime", "path": "/blog/field-notes"},
        {"sku": "club", "kind": "subscription", "title": "The club", "price": "$10", "access": "1 month", "path": "/membership/club"}
      ]
    }
  ],
  "next": null
}
```

A post the reader can open has `body` (Markdown) and `media`, one entry per file in the order
of the sheet: `![](2)` in the body is the second (`null` for a file that is gone). A **locked** one
has neither, only what everyone sees (`teaser`, `preview`), what is inside (`contains`, `words`) and `unlock`, the products on sale that
open it. A post that nothing on sale would open is not listed to who can't read it.

Who is the reader:

- **`Authorization: Bearer <access key>`** (`400 invalid_access_key` when malformed): the
  key's holdings, and the orders that granted that key. No cookie is read or set, no
  Origin is needed, CORS is open, so apps, servers and other sites may ask.
- **Without it**, the customer cookie (the storefront): the bag's key and the keys of the
  customer's own orders, and those orders.

`limit` is 1–100 (default 20), `cursor` the `next` of the page before (opaque, signed by Stor: an
edited or foreign one is `400 invalid_cursor`), `section` keeps to one section, and `unlocked=true` leaves out what is locked.
`outline=true` answers all of them at once in the order of the sheet and without `body` and `media`: the contents of
a course. It takes no `limit` and no `cursor`.
`next` is `null` on the last page. Media links last `content_link_seconds` (default 1 hour): read
the post again for fresh ones. `GET /v1/posts/{id}` returns one post in the same shape, or `404`.

## Media

`GET /media/{token}` on a store's host streams a Google Drive file the merchant shared
with Stor. Stor keeps no copy: the file comes from Drive as it is read, with `Range`
passed through (`206` with `Content-Range`, `416` when the range lies outside the file), so
video seeks and resumes. The token is an HMAC capability for one file of one store until
a time, made under a key derived from the master key for this purpose alone. Links to
product images and previews last until the end of the next UTC day (the same all day, so
browsers keep the file), those of posts and bought files for `content_link_seconds`. It is `404
not_found`, whatever the reason, when the signature or the host's store doesn't match, the
link has ended, no tab names the file any more, it is a Google Doc (which has no bytes), or Drive no longer shows it. A `502 media_unavailable` is
Drive failing.

The response carries `Accept-Ranges: bytes`, `Content-Length`, `Cache-Control: private,
max-age=<seconds the link has left>`, `X-Content-Type-Options: nosniff`,
`Content-Security-Policy: default-src 'none'; sandbox` (video and audio may load themselves
instead, so that their link opens in a tab), `Content-Disposition: inline` for `image/*`, `video/*`, `audio/*` and
PDF, and
`Cross-Origin-Resource-Policy: cross-origin` (the link is the credential, and sellers'
sites and apps embed it). Any other type is never shown: it is sent as `application/octet-stream` with
`Content-Disposition: attachment` and its name. Media has its own rate limit (`media_per_minute`), and the
request deadline covers the headers only: the body is streamed for as long as it is read.

## Errors

Errors are `{"error":"invalid_quantity","message":"invalid quantity","request_id":"req_..."}`.
Use codes/status, not message wording. No error exposes credentials or SQL.

| HTTP | Meaning |
|---|---|
| 400 | Invalid input: `invalid_json`, `invalid_quantity`, `invalid_items`, `invalid_limit`, `invalid_cursor`, `invalid_cookie`, `unsupported_asset`, … A proof that doesn't hold: `invalid_altcha`, `invalid_purpose` |
| 401 | Invalid webhook signature, customer cookie, or missing access key |
| 403 | A write from another site's page (`origin_mismatch`), or without an Origin (`origin_required`) |
| 404 | Unknown store, product, post, order or media link |
| 405 | Method mismatch |
| 408 | The request took too long (`request_timeout`) |
| 409 | Taken subdomain or sheet. Of a bag or an order: too little stock (`inventory_unavailable`), not on sale (`not_on_sale`), more lines than a bag holds (`cart_limit`), nothing in it (`empty_cart`), a required question unanswered (`answers_required`), no payment server connected (`payment_unavailable`), another checkout under way (`checkout_in_progress`). A proof used twice (`altcha_replayed`), or as many customers as a store may have (`customer_quota`) |
| 413 | Body too large (`body_too_large`) |
| 416 | A media range outside the file (`range_not_satisfiable`) |
| 422 | Sheet unreachable, read-only or ambiguous |
| 429 | Too many requests (`rate_limited`), with `Retry-After` |
| 500 | Unexpected or corrupt persisted state |
| 502 | Source or payment server failed (`source_unavailable`, `mapping_unavailable`, `media_unavailable`) |
| 503 | Local database unavailable (`database_unavailable`), no source configured, the payment server takes no new orders (`orders_unavailable`), or the order's payment address is still being created (`order_initializing`) |
