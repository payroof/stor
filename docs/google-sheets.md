---
title: The sheet
description: 'Every tab and column of a Stor sheet: catalog, prices, codes, content, tokens, payments, access and history.'
---

# The sheet

A store is one Google Sheet. Stor finds each tab by what is in it, never by its
name, and adds the ones a sheet lacks when the store is created.

| Tab | Who edits it | Content |
|---|---|---|
| Catalog | Merchant | Header `SKU · Title · Description · Price · Stock · Access · From · Until · Ask · Images · Delivery`, one product per row |
| Tokens | Merchant | Header `Token · Network · Asset · CoinGecko · USD rate · Rate time`, one row per token and network |
| Branding | Merchant | Header `Setting · Value`, rows `Title`, `Description`, `Website`, `Style`. A third column is free notes |
| Payments | Wallet, then merchant | Header `Setting · Value`, rows `URL`, `KEY`, `STATUS` (which Stor writes) and, optionally, `EVENTS` and `EVENTS SECRET` |
| Access | Stor, then merchant | Header `Key · SKU · Product · From · Until · Revoked · Order`: who holds access. See [Access](access.md) |
| Content | Merchant | Header `Date · Requires · Title · Text · Media`, one item per row: what holding something unlocks |
| Codes | Merchant, then Stor | Optional. Header `Code · SKU · Order`, one code per row: a pool delivered one to each unit sold. See [Codes](#codes) |
| History | Stor | One row per product line of each paid order |
| Stats | Formulas | Sales per day, by token, by network, top products (each with a chart), and the stock left per product |

To make the tabs yourself instead, download them from the creation page ("Make the tabs
yourself", or `GET /v1/templates/{Tab}.csv`) and import each in Google Sheets: File →
Import → Upload → Insert new sheet. Each file is what Stor would add: Catalog with its
sample products, Tokens with its header only (Stor lists the payment server's tokens
in it), Branding, Payments with an empty URL and KEY, Access with its header, Content
with its two sample rows, and History's header. Codes is offered too, with its header
only, though Stor never adds it itself: it is optional. Stats is
not offered: Stor adds it, with its charts, when it adds History.

## Branding

Rows are `Title`, `Description`, `Website` (an HTTPS link) and `Style`. Stor writes
`auto` into `Style` with a note.

**Style** sets the look of the storefront, starting with its theme:

| Value | Result |
|---|---|
| `auto` | The default. Light or dark follows each visitor's system, and a switch in the header lets them choose |
| `light` | Always light. The switch is hidden |
| `dark` | Always dark. The switch is hidden |

CSS may follow the theme word, for example `dark .store { --store-accent: #c2410c }`.
A cell that holds only CSS keeps working and counts as `auto`. The theme is applied
before the page paints, so there is no flash. Colours, classes and per-theme rules are
listed under Store theme and CSS in [http-api.md](http-api.md).

## Catalog

- **SKU**: up to 64 letters, digits, `-` `.` `_` `~`. Unique, at most 1000 products. It names the product's page, `/p/<SKU>`.
- **Price**: an amount and a unit, one per line (or separated by commas).
  - `25 USD`: worth $25 in every token of the Tokens tab that has a USD rate, rounded
    up to six significant digits (`0.00623053 ETH`).
  - `25 USDC`: exactly 25 of every Tokens row named `USDC`, one per network. A token
    priced this way keeps this price even when the product also has a dollar price.
  The storefront shows the first price as written (`$25`). The product page lists each
  token and the network to send it on.
- **Stock**: how many can be sold in total. Stor never changes this cell: paid and
  reserved units count against it, so the number stays as you typed it after a sale.
  Add to it to restock. The storefront shows what is left, and so does the Stats tab's
  *Stock left* table (Stock − units delivered, or − keys holding it for a product with a
  period, per SKU).
- **Access**: what buying it grants the buyer's key: empty (nothing), `lifetime`, or a
  period like `1 month`, `30 days`, `1 year`. With a period, Stock is how many keys may
  hold it at once (`1` for an ad slot), and the quantity counts periods. See
  [Access](access.md).
- **From**, **Until**: the product's sale window. Optional dates, read as UTC like the
  Access tab's (`2026-12-24`, `2026-12-24 18:00`, or a date cell). Until must be after
  From. Before **From** the product is listed with when it goes on sale ("On sale from
  2026-12-24") and can't be added to a bag or checked out. From **Until** on it is not
  listed and can't be bought. An order made inside the window and paid later still
  completes. A renewal obeys the window like any other purchase.
- **Ask**: what the buyer is asked before the product goes in their bag, one question
  per line, at most 5, each at most 100 characters. A line ending in ` (optional)` may
  be left unanswered, and is shown without that mark. The storefront asks on the
  product's page. Answers are plain text, at most 1000 characters each, kept sealed with
  the bag line and then with the order, and shown to the buyer in their order. They are
  added to the product's row in [History](#history-and-stats) as `Question: answer`
  lines. A required question without an answer is `409 answers_required`, at the bag
  and at checkout. Changing a product's questions voids the answers already given to it.
- **Images**: up to five [media references](#media-references): Google Drive files or
  HTTPS links, separated by spaces, commas or new lines. Drive files and links to
  images, video and audio are shown on the product's page, and the first image on its card.
- **Delivery**: shown to the buyer once the payment confirms (a code, a link,
  instructions). Stor keeps it encrypted. For a product with [codes](#codes), it is shown
  beside each code.

## Codes

A pool of per-unit deliveries: a license key, a voucher, a download link, a seat, anything
that is different for each unit sold. The tab is **optional** and the merchant's: Stor
never adds it to a new sheet (download `Codes.csv` or type the header
`Code · SKU · Order`).

| Column | |
|---|---|
| **Code** | What one buyer receives, up to 500 characters. Unique in the tab. |
| **SKU** | The product it belongs to: one of the Catalog's. |
| **Order** | Empty for a free code. Stor writes the order's ID here when the code is delivered. |

Add rows as you get codes. A product with any code in the tab (used or free) delivers
**one code per unit sold**, and its Delivery text, if it has one, is shown beside it.
A product with an access period is one delivery per purchase, however many periods it
covers, so a renewal takes one code too. What can be bought is the smaller of what
Stock allows and the **free codes** (those with an empty Order), less the ones held
for orders in checkout and the ones Stor assigned that the tab doesn't show yet. Codes
are reserved at checkout, as stock is, and handed out in the order of the rows when the
payment confirms, so a paid order finds them. If rows were deleted (or their Order filled
in by hand) in the meantime and too few are left, the order becomes a `late_payment`, left
to you, like one whose stock is gone.

Stor writes the order into each assigned code's row a moment later, finding the row by
its code at that time, since rows move. A code Stor assigned counts as taken from Stor's
own record until a read of the tab that began after that write has seen it, and from then
on the tab decides: clear a code's Order and it is free again, delete the row and it is
gone. The one thing Stor can't see is a row inserted between its reading the tab and
writing the cell, a matter of milliseconds.

Stor reads the tab at every sync, up to 50,000 rows (a header and 50,000 codes, read on in
pages like Access), and keeps the codes sealed, found by a keyed hash. A mistake is on
the STATUS line, naming the row (`Error: Codes row 7: nope is not a SKU in the Catalog`,
`… this code is already in row 3`, `… Code is longer than 500 characters`, or more than
50,000 rows), and the last good pool stays. Delete the rows of codes already delivered
to stay under the limit: the orders keep their codes. **A deleted tab** is not made again:
the products that had codes can't be sold, because a buyer never gets one without, and
STATUS says so (`Error: no Codes tab, so the 2 products with codes can't be sold`) until
the header row is back. The Stats tab's *Stock left* follows Stock only.

## Content

What holding something unlocks: notes, downloads, videos, a members' area. One row per
item, shown in the store's **Library** (`/library`) and through `GET /v1/library` to
apps and sites. See [Access](access.md) and [HTTP API](http-api.md).

| Column | |
|---|---|
| **Date** | When the row appears (UTC, like Access dates). Empty: already. A later date schedules it. Rows without a date come last. |
| **Requires** | Who sees it. Empty: everyone (announcements, free samples). Otherwise SKUs and/or order IDs (`ord_…`), up to 20, separated by spaces, commas or new lines. A viewer sees the row when they **hold access** to one of the SKUs right now (as `GET /v1/access` finds it, including a grant Stor appended and hasn't read back), or **own one of the orders** once it is paid (delivered). |
| **Title** | Up to 200 characters. |
| **Text** | Up to 20,000 characters. Line breaks are kept, `https://` links are clickable. Never HTML. |
| **Media** | Up to 10 [media references](#media-references). |

A row needs a Title, Text or Media. A SKU must be one of the Catalog's. An order ID is
taken as it is. At most 1000 rows. The library never shows a row's Requires: it may hold
other buyers' orders.

Stor reads the tab at every sync and replaces what it holds when the whole tab is good.
A mistake is on the STATUS line (`Error: Content row 4: …`) and the last good reading
stays; a Catalog that is wrong is reported first. A row's ID, which apps use to tell
what they have seen, is made from its content: it stays when rows move, and changes
when the row is edited. A new store's Content tab has two sample rows: a note for
everyone and, if the Catalog has a product with an access period, one for its holders.
Replacing the sample products? Edit or delete the sample rows too: a row that
requires a SKU the Catalog lacks is an error. Stor never makes the tab again once it is deleted: with no Content tab the store has no
content.

## Media references

An `Images` or `Media` cell lists files and links separated by spaces, commas or new
lines:

- **A Google Drive file**: its sharing link (`https://drive.google.com/file/d/<ID>/view`,
  `…/open?id=<ID>`, `…/uc?export=view&id=<ID>`) or `drive:<ID>`.
- **Any other `https://` link** (up to 2048 characters, no credentials), used as it is.
  Its extension tells what it is: `.png .jpg .gif .webp .avif .svg` an image,
  `.mp4 .webm .mov` video, `.mp3 .wav .ogg .m4a` audio, else a link.

Stor never copies or keeps a Drive file. It streams it from Drive when someone opens it,
through short-lived links of its own, so **share the file with Stor's account**: in
Drive, Share → add `share_with` from `GET /v1/info` as **Viewer**. Sharing a folder
shares every file in it, including those added later. The file must be an image, a
video, an audio file or a PDF (not a Google Doc, Sheet or Slide: export it first). A
file Stor can't see is on the STATUS line, naming the row (`Error: Content row 4: Drive
file … is not shared with Stor`). Stor learns a file's type and name the first time a
row names it, and serves it only while a row still does. Public catalog images use
links valid until the end of the next UTC day; the library's last
[`content_link_seconds`](configuration.md).

## Tokens

The tokens the store accepts, and their dollar rates. Created from the payment server's
tokens. Delete a row to stop accepting that token.

- **Token**: the name prices use (`USDC`). Several rows may share it, one per network.
- **Network**: for you. Stor shows the payment server's own name.
- **Asset**: what identifies the token exactly, contract included:
  `eip155:<chain>/erc20:<contract>` or `eip155:<chain>/slip44:<coin>` for a network's
  coin. It must be one the payment server offers.
- **CoinGecko**: the token's CoinGecko ID, used by the rate formula.
- **USD rate**: dollars per token. Dollar stablecoins start at `1`. Others have a formula
  that reads CoinGecko's price through the cell in column N (Google refreshes it about
  hourly). Type a number over it to set a rate by hand. A token without a rate takes
  only prices in itself. Stor never calls CoinGecko. It reads the number in the cell.
  Google fetches again only while the sheet is open, or when the fetching cell is
  written, so Stor rewrites that cell once a rate is 45 minutes old (at most every 45
  minutes per store) and converts dollar prices only with rates under two hours old.
  Older ones are named on the STATUS line. Google asks once per sheet to **Allow access**
  to external data before the formula can fetch (the warning reads "Some formulas are
  trying to send and receive data from external parties". The creation page says so
  too). Until an editor clicks it, those rates stay empty and STATUS names the tokens
  waiting. Google offers no way to grant it from outside (the Sheets API can't).
  A Google Workspace admin can change the default for an organization.
- **Rate time**: when CoinGecko priced the token (Unix seconds), filled by formula. Empty
  for a rate typed in.

## Payments

`URL` is the origin of the payment server, such as `https://api.example.com`. `KEY` is a key of
your project there that can only create payment addresses and register webhooks. Payroof Wallet fills both in when it creates the store. For a store
made on Stor's page (or from another device), Payroof Wallet → Project → Stores →
**Connect store** issues the key and shows both, to paste into the Value column. Anyone who
can read the sheet can read the key: it creates addresses and payment notifications for
the project, and cannot move funds. A new URL or KEY takes effect at the next sync.

`STATUS` is Stor's report after each sync: `Live · 12 products`, or the first thing
to fix (`Error: Catalog row 7: Stock must be a whole number`). While something is
wrong, the last good catalog stays live. When the payment server takes no new orders,
the line ends with why (`Live · 12 products · not taking new orders: the payment server is
low on disk space`), until it takes one again or an hour has passed since it last refused.

`EVENTS` and `EVENTS SECRET` are optional. Put an HTTPS address of yours in `EVENTS` and
Stor writes a new secret into `EVENTS SECRET` (`whsec_…`, from 32 random bytes); from then
on it sends your address a signed request when an order is paid, paid late or needs your
review. Clear `EVENTS` to stop, and `EVENTS SECRET` to get a new secret. A mistake names its
row on the `STATUS` line (`Error: Payments row 5: EVENTS must use port 443`) and the last
good settings stay. See [Events](events.md).

## Access

One row per grant: Stor appends one for each paid product line that grants access, and
you tick **Revoked**, change **From**/**Until**, delete rows or add your own. Stor reads
the whole tab every sync (up to 50,000 rows) and answers access checks from it. A
deleted Access tab is written again with every grant Stor knew. Dates are UTC. The
full model is in [Access](access.md).

## History and Stats

Stor appends a row when an order is paid or needs you: `Date · Order · SKU · Product · Quantity ·
Amount · Token · Network · Status · Transaction · Answers`. Status is `delivered`, `late
payment` (paid, with nothing left to deliver), `manual review` (the order needs you: its
money confirmed but not the whole amount in time, or a timely payment is still unconfirmed
`seen_hold_hours` after the deadline) or `stray payment` (one row for
each transfer in another token or network than the order asked for: its Amount, Token and
Network are what arrived, its Transaction is the one to refund, and the product columns are
empty). An order that is reviewed and later paid has a row for each, and a stray payment does
not stop the order from being paid; the Stats tab leaves out `manual review` and `stray payment` rows.
Answers holds the buyer's
answers to the product's `Ask` questions, as `Question: answer` lines, and is empty for
a product that asks nothing. It never edits or removes rows. A
deleted History tab is created again (empty). Values are written as data, never as
formulas.

The Stats tab is formulas over History's first ten columns (`QUERY`) with a chart beside each table, so it
follows every new sale without Stor touching it. Its *Stock left* table lists each
Catalog SKU with its Stock, what is taken (the units History shows as delivered, or for a
product with a period the keys in Access whose access hasn't ended), and what is left. It is a separate tab so History
stays a plain table to sort, filter and export. Edit or delete Stats freely.

## Sharing the sheet with Stor

Share the sheet with Stor's service account (`GET /v1/info` → `share_with`) as
**Editor**. Share the Drive files and folders your media come from with the same account
as **Viewer** (see [Media references](#media-references)). Stor reads every tab's first 1001 rows and 12 columns (the Access and Codes tabs on in
pages, as far as they go), at most 30 tabs, every `sync_seconds`. A sheet Stor can't read (deleted, or no longer shared) for
`deactivate_after_days` ends its store for good. Its address is never reused.
