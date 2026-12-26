---
title: 'Access: licenses, subscriptions and slots'
description: 'Sell access with Stor and let your app, site or script ask who holds it.'
---

# Access: licenses, subscriptions and slots

A product can grant **access** instead of, or as well as, a delivery. Your app, site or
script then asks Stor whether a key holds it: one HTTP request. Stor decides nothing
else for you: what "active" unlocks, and what you show when it isn't, is yours.

The same building blocks fit many cases:

| You sell | Catalog `Access` | Stock | What checks it |
|---|---|---|---|
| A macOS or iOS app, paid once | `lifetime` | how many licenses you sell | the app, at launch |
| A monthly plan for a web service | `1 month` | as many subscribers as you take | your server |
| The third ad block on your site | `1 month` | `1` (one advertiser at a time) | your site |
| A sponsor line in a GitHub README | `1 month` | `1` | a scheduled GitHub Action |
| A day pass | `1 day` | as many as you like | a door, a bot, anything |

## The model

- **Access** is a Catalog column: empty (the product grants nothing, as before),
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
- **Stock of a product with a period is how many keys may hold it at once.** A slot
  with Stock `1` is sold to one key, and only that key can buy it again (renew) while
  its access lasts. When the access ends or is revoked, the slot is for sale again.
  A product sold for good counts its sales against Stock, as always.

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
  Payments tab's STATUS line (`Error: Access row 7: Until must be a date`), and
  the last good reading stays in effect meanwhile.
- A sale is never lost between Stor's write and its next read. A grant Stor appended
  counts from Stor's own record until a read that *began after* the append has seen
  the tab. From then on, only the tab decides.
- Deleting the whole tab revokes nothing: Stor writes it again with every row it knew.
  To revoke everything, clear the rows and keep the header.

- **A sale window ends renewals too.** A product's Catalog `From` and `Until` decide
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
https://shop.example.com/p/pro#access=6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b
```

The fragment never reaches a server or a log. The storefront hands it to Stor as
the bag's key (`PATCH /v1/cart`) and removes it from the address bar. A link without
one works too: Stor issues a key at checkout, and later purchases from the same bag
use that key. The buyer can copy the key from their order, which also offers
**Renew** for products with a period.

## Checking

```sh
curl -s https://shop.example.com/v1/access?sku=pro \
  -H "Authorization: Bearer 6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b"
```

```json
{
  "sku": "pro",
  "title": "Pro",
  "active": true,
  "since": "2026-11-29T10:00:00Z",
  "until": "2026-12-29T10:00:00Z",
  "checked_at": "2026-11-29T12:00:00Z"
}
```

- `active`: the key holds the product now. `until` is when that access ends (`null`:
  never, or not active) and `since` when it began. Back-to-back renewals are one
  stretch. The answer is always `200`, `active: false` for a key Stor never saw.
- Without `sku`, the answer lists every product the key has a grant for:
  `{"checked_at":"…","access":[{…},{…}]}`.
- No cookie, no Origin: apps, servers, scripts and other sites' pages may ask (CORS is
  open, the key travels in a header, never in the URL). Requests are rate limited per
  client address (`ordinary_per_minute`), so cache answers: an active one is good
  until `until`, or for a few minutes when you want revocations to take effect fast.
- Errors: `401 unauthorized` (no `Authorization: Bearer`), `400 invalid_access_key`,
  `400 invalid_sku`.

## What access unlocks: content

Holding access can unlock **content** without any code of yours. A row of the sheet's
[Content tab](google-sheets.md#content) names the SKUs (and/or paid orders) whose
holders may open it: a members' video, a download, a note for the sponsors. The store's
**Library** page shows a buyer what their bag's key and their orders unlock, and apps
and sites ask for the same list:

```sh
curl -s https://shop.example.com/v1/library \
  -H "Authorization: Bearer 6f1c2b0e-8d4a-4f7e-9a3b-2c5d7e9f1a2b"
```

A row is visible to a viewer who **holds access now** to one of its SKUs (exactly what
`GET /v1/access` says, so a revoked or ended key loses it at the next sync, and a fresh
payment opens it at once) or **owns one of its orders**, once paid (an order that grants
no access, like a one-off download, unlocks by being the buyer's). Rows with a later Date
appear on that date, and a row with nothing in Requires is for everyone. The same building
blocks make a subscription's posts, a course's lessons or a pay-per-post article:
a product, a row that requires it, and a Date. Nothing in Stor knows which one it is.
See [HTTP API](http-api.md#library) for the answer's shape.

## Recipes

To act the moment someone pays (welcome a buyer, invite them to a group), have Stor
tell your own systems: see [Events](events.md).

**A Mac app.** On first launch make a UUID, keep it in the Keychain, and open
`https://shop.example.com/p/pro#access=<uuid>` for "Buy". At launch, and every few hours,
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

**An ad block on your site.** Make the slot a product with Stock `1` and `Access`
`1 month`. Your site generates a key per advertiser and links them to
`/p/ad-3#access=<key>`. When rendering the page, your server checks that key: active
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
