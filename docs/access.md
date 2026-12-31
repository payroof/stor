---
title: 'Access: licenses, subscriptions and slots'
description: 'Sell access with Stor and let your app, site or script ask who holds it.'
---

# Access: licenses, subscriptions and slots

A product can grant **access** instead of, or as well as, a delivery. Your app, site or
script then asks Stor whether a key holds it: one HTTP request. Stor decides nothing
else for you: what "active" unlocks, and what you show when it isn't, is yours.

The same building blocks fit many cases:

| You sell | Duration | Stock or Seats | What checks it |
|---|---|---|---|
| A macOS or iOS app, paid once | `lifetime` | Stock: how many you sell, or empty | the app, at launch |
| A monthly plan for a web service | `1 month` | Seats: the most subscribers you take, or empty | your server |
| The third ad block on your site | `1 month` | Seats `1` (one advertiser at a time) | your site |
| A sponsor line in a GitHub README | `1 month` | Seats `1` | a scheduled GitHub Action |
| A day pass | `1 day` | empty: no limit | a door, a bot, anything |

## The model

- **Duration** is a column of Products: empty (the product grants nothing),
  `lifetime`, or a period: `<n> hour|day|week|month|year` (`1 month`, `30 days`,
  `12 hours`). Months and years follow the calendar. A period is at most 10 years.
- **A key** names who holds access. It is 16–128 letters, digits, `-` `.` `_` `~`, and
  it is a bearer secret: whoever has it can check it. Either **you** choose it (your
  app makes a random UUID per install, your site one per advertiser or campaign) and
  put it in the buyer's link, or **Stor issues one** (`key_…`) at checkout and shows
  it to the buyer with their delivery.
- **Quantity counts periods.** Three of a `1 month` product are three months.
- **Renewing extends.** Buying a product with a period again with the same key adds
  its periods from when the current access ends, so renewing early loses nothing.
  Lifetime access can't be bought twice for one key (`409 access_held`).
- **Seats is how many keys may hold a product with a period at once.** A slot
  with Seats `1` is sold to one key, and only that key can buy it again (renew) while
  its access lasts. When the access ends or is revoked, the slot is for sale again.
  A product sold for good counts its sales against Stock instead. Either left empty is no limit.

## The sheet decides

The **Access** tab is the record of who holds what:

```text
Key · SKU · Product · From · Until · Revoked · Order
```

- Stor appends one row per product line of each paid order. `Until` is empty for
  lifetime access. `Revoked` is a checkbox.
- **You can change it.** Tick `Revoked` to revoke a row, change `Until` to shorten or
  extend it, delete a row, or add one by hand (a gift, a refund settled outside, a
  payment Stor flagged as late): a key, a SKU, and dates if they matter. An empty
  `From` means "already started", an empty `Until` means "for good". Dates are UTC.
- Stor reads the tab every `sync_seconds` and answers checks from what it read. A
  change takes effect at the next read. A mistake in a row is reported on the
  Store tab's STATUS line (`Error: Access row 7: Until must be a date, like
  2026-12-31`), and
  the last good reading stays in effect meanwhile.
- A sale is never lost between Stor's write and its next read. A grant Stor appended
  counts from Stor's own record until a read that *began after* the append has seen
  the tab. From then on, only the tab decides.
- Deleting the whole tab revokes nothing: Stor writes it again with every row it knew.
  To revoke everything, clear the rows and keep the header.

- **A sale window ends renewals too.** A product's `From` and `Until` decide
  when it can be bought, renewals included: before `From` or from `Until` on, the key
  can't renew it (`409 not_on_sale`). Access already granted is not touched, and an
  order created inside the window and paid after it still grants its access. A product
  with [Codes](google-sheets.md#codes) delivers one code per purchase, so a renewal
  takes a code too, and is refused (`inventory_unavailable`) when the pool has none free.

Revoking access does not refund a payment. That, like everything about the buyer, is
between you and them.

## Sending buyers to buy

Link to the product page, with the key after `#access=` when you chose it:

```text
https://shop.example.com/membership/pro#access=6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b
```

The fragment never reaches a server or a log. The storefront hands it to Stor as
the bag's key (`PATCH /v1/cart`) and removes it from the address bar. A link without
one works too: Stor issues a key at checkout, and later purchases from the same bag
use that key.

## Checking

```sh
curl -s https://shop.example.com/v1/access?sku=pro \
  -H "Authorization: Bearer 6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b"
```

```json
{
  "sku": "pro",
  "title": "Pro",
  "options": [],
  "active": true,
  "since": "2026-11-29T10:00:00Z",
  "until": "2026-12-29T10:00:00Z",
  "checked_at": "2026-11-29T12:00:00Z"
}
```

- `active`: the key holds the product now. `until` is when that access ends (`null`:
  never, or not active) and `since` when it began. Back-to-back renewals are one
  stretch. The answer is always `200`, `active: false` for a key Stor never saw.
- An option or a place of a product (`app~Team`, `ads~Banner`) is held as the product too: ask for
  `app` and `options` lists which of them the key holds now, or ask for one of them alone.
- Without `sku`, the answer lists every product the key has a grant for:
  `{"checked_at":"…","access":[{…},{…}]}`.
- No cookie, no Origin: apps, servers, scripts and other sites' pages may ask (CORS is
  open, the key travels in a header, never in the URL). Requests are rate limited per
  client address (`ordinary_per_minute`), so cache answers: an active one is good
  until `until`, or for a few minutes when you want revocations to take effect fast.
- Errors: `401 unauthorized` (no `Authorization: Bearer`), `400 invalid_access_key`,
  `400 invalid_sku`.

## What access unlocks: posts

Holding access can open **posts** without any code of yours. A row of the sheet's
[Posts tab](google-sheets.md#posts) names who may read it: `members` (any subscription), SKUs, or
whoever pays its own Price. A buyer's page opens them at once, and apps and sites ask for the
same feed:

```sh
curl -s https://shop.example.com/v1/posts \
  -H "Authorization: Bearer 6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b"
```

A post opens for a reader who **holds access now** to something it names (exactly what
`GET /v1/access` says, so a revoked or ended key loses it at the next sync, and a fresh payment
opens it at once). A post bought by itself is access for good, to the post's ID. See
[HTTP API](http-api.md#posts) for the answer's shape.

## The buyer's key, without an account

Buyers never register. What they bought is theirs in two ways:

- **This browser** remembers them with a cookie for as long as browsers allow (400 days from
  their first visit), with their orders and everything these opened.
- **The access key** they get with an order that grants access brings it all back anywhere else.
  In the store, **Access** shows the key, what it holds and until when, copies it, or makes a
  link that opens the store with it on another device. There the key is typed (or the link
  opened) once: posts, access, renewals and the delivered orders bought with it are back.
  Answers the buyer gave (an address, say) stay with the browser that gave them.

An order that grants no access has no key, and opens only in the browser that placed it. To
make a download recoverable, give it the Duration `lifetime`.

**A key passed around.** Whoever has the key has what it holds, like a password. Two things
keep it from being worth publishing. A key works in the store in a few browsers at a time
([`devices_per_key`](configuration.md), 5 by default): entering it in one more signs out the
one that entered it first, so a published key keeps throwing its readers out. The buyer keeps
reading, because what they paid for in their own browser is theirs without the key. And you can
tick `Revoked` in the Access tab, which ends the key's access everywhere at the next sync, then
add a row with a new key for the buyer. An app or site that checks keys can count installs its
own way: Stor answers any number of checks.

## Recipes

To act the moment someone pays (welcome a buyer, invite them to a group), have Stor
tell your own systems: see [Events](events.md).

**A Mac app.** On first launch make a UUID, keep it in the Keychain, and open
`https://shop.example.com/membership/pro#access=<uuid>` for "Buy". At launch, and every few hours,
ask `GET /v1/access?sku=pro` with that UUID and unlock while `active`. Keep the last
answer to work offline until its `until`. A buyer moving to a new Mac pastes the
key from their order (or you let them export it).

```swift
var request = URLRequest(url: URL(string: "https://shop.example.com/v1/access?sku=pro")!)
request.setValue("Bearer \(installKey)", forHTTPHeaderField: "Authorization")
let (data, _) = try await URLSession.shared.data(for: request)
struct Access: Decodable { let active: Bool; let until: Date? }
let decoder = JSONDecoder(); decoder.dateDecodingStrategy = .iso8601
let access = try decoder.decode(Access.self, from: data)
```

**An ad block on your site.** Make the slot a product with Type `slot`, Seats `1` and Duration
`1 month`. Your site generates a key per advertiser and links them to
`/advertise/ad-3#access=<key>`. When rendering the page, your server checks that key: active
shows the advertiser's banner, inactive shows "Advertise here" linking to the slot.
`GET /v1/catalog` shows whether the slot is free (`available` is `1`).

**A sponsor line in a GitHub README.** A scheduled workflow checks the sponsor's key
and rewrites the README section between two comments, committing only on change.
The README never runs code, and no key appears in it:

```yaml
on: {schedule: [{cron: "17 * * * *"}], workflow_dispatch: {}}
jobs:
  sponsor:
    runs-on: ubuntu-latest
    permissions: {contents: write}
    steps:
      - uses: actions/checkout@v7
      - env: {KEY: "${{ secrets.SPONSOR_KEY }}"}
        run: |
          active=$(curl -fs https://shop.example.com/v1/access?sku=readme-top \
            -H "Authorization: Bearer $KEY" | jq -r .active)
          # Replace the block between <!-- sponsor --> and <!-- /sponsor --> here,
          # then commit when it changed.
```
