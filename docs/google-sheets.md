---
title: The sheet
description: 'Every tab and column of a Stor sheet: products, posts, prices, codes, tokens, payments, orders and access.'
---

# The sheet

A store is one Google Sheet, and the sheet is its only admin panel. Stor finds each tab by
its header row, never by its name, and adds the ones a sheet lacks when the store is created.
Columns are found by name too: move them, or add your own.

| Tab | Who writes | What it is for |
|---|---|---|
| **Store** | You | The store's name, look and front page, a guide to the tabs, and `STATUS`: how it is doing |
| **Products** | You | What you sell, one row each |
| **Posts** | You | Your feed: free posts, posts for subscribers, posts sold one by one |
| **Payments** | You (or Payroof Wallet) | Where the money goes, and who is told of sales |
| **Codes** | You, then Stor | Optional, never added: a pool of codes, one for each unit sold. See [Codes](#codes) |
| **Orders** | Stor | One row per product line of each paid order |
| **Access** | Stor, then you | Who holds what. See [Access](access.md) |
| **Stats** | Stor | Charts of the Orders |
| **Tokens** | Stor, then you | The tokens you accept and their dollar rates |

**White columns are yours, grey ones are Stor's.** Stor writes only into its own columns, into
an empty post `ID` and into a code's `Order`. Every column header has a note that says what goes in it. Lists
(Type, Layout) and checkboxes (Show, Revoked) are set up for you.

**Mistakes stay where they are.** The `Status` of each product and post says what became of
that row: `On sale`, `Sold out`, `Live`, `Scheduled for …`, `Draft`, or `Fix: …` with what to
change. `STATUS` in the Store tab sums it up: `Live · 12 products · 40 posts`, or the first
thing to fix (`Error: Products row 7: Stock must be a whole number, or empty when there is no
limit (and 2 more)`). A tab with a mistake keeps its last good version online, and the
other tabs go on publishing.

To make the tabs yourself instead, download them from the creation page ("Make the tabs
yourself", or `GET /v1/templates/{Tab}.csv`) and import each in Google Sheets: File →
Import → Upload → Insert new sheet.

## For AI agents

The sheet is plain enough to be edited by a program or an AI agent through the Google Sheets
API. Give it these rules:

- Read a tab's first row and find columns by name. Header cells carry notes that explain them.
- Write only to the columns marked **You** below. Never to `Sold`, `Left`, `Status`, `STATUS`.
- One product or post is one row. Add rows at the end or anywhere; order matters only in Products.
- Dates are `2026-12-31` or `2026-12-31 18:00`, in UTC. Checkboxes are `TRUE` and `FALSE`.
- Several values in a cell go on lines of their own. `Name: value` lines say something for each name.
- A map is a plain tab: write a price, or a name from the product's Price, into every cell that is a place.
- After the next sync (two minutes by default), read the row's `Status`. If it starts with
  `Fix:`, change what it says.

## Store

| Setting | |
|---|---|
| **STATUS** | Stor's report after each sync |
| **Title** | Required |
| **Description** | Shown under the name |
| **Website** | Optional `https://` link |
| **Layout** | The front page, see below |
| **Style** | The theme, then optional CSS |

**Layout** decides what visitors see first:

| Value | Front page | Fits |
|---|---|---|
| `auto` | Picks one of the below from what you have | Most stores |
| `shop` | Your products, a section for each type, laid out its own way | Anything sold, one kind or a mix |
| `feed` | Your posts, with subscriptions and donations beside them | A blog, a studio, a newsletter |

`auto` is `feed` when there are posts and everything you sell is a subscription or a donation,
else `shop`. A store that has both posts and products always has a tab for each.

**Style** starts with a theme:

| Value | Result |
|---|---|
| `auto` | The default. Light or dark follows each visitor's system, and a switch in the header lets them choose |
| `light` or `dark` | Always that one. The switch is hidden |

CSS may follow the theme word, for example `dark .store { --store-accent: #c2410c }`.
Colours, classes and per-theme rules are listed under Store theme and CSS in
[http-api.md](http-api.md).

## Products

Products are listed in the order of the rows.

| Column | Who | |
|---|---|---|
| **SKU** | You | Up to 64 letters, digits, `-` `.` `_` `~`. Unique. It is the address of its page, `/p/<SKU>` |
| **Show** | You | Ticked: in the store. Unticked: hidden, and not checked for mistakes |
| **Title** | You | What buyers read |
| **Type** | You | What you sell, see below |
| **Price** | You | An amount and a unit. Sold in several ways, a line for each: `VIP: 50 USD`. See [Options](#options) |
| **Duration** | You | How long the buyer's access lasts: `1 month`, `30 days`, `1 year` or `lifetime`. May differ by option. Empty: it gives no access, only the Delivery. See [Access](access.md) |
| **Stock** | You | How many you sell in all. Add to it to restock. Empty: no limit. With options, how many of each, or a line for each |
| **Seats** | You | Only with a Duration that ends: how many buyers may hold it at the same time. Empty: no limit. With options, like Stock |
| **Map** | You | The name of a tab that draws the places to choose from. See [Maps](#maps) |
| **Date** | You | When it takes place, by the clock there: no time zone is applied. Tickets are listed by it. It ends no sale, Until does |
| **Sold** | Stor | Units sold, or with a Duration that ends, the buyers who hold it now |
| **Left** | Stor | How many can be bought now: less what is in checkout, and no more than the free [codes](#codes). Empty: no limit |
| **Status** | Stor | Whether it is on sale, or what to fix |
| **Details** | You | Facts in short, `Where: Main hall`, one per line, at most 20. The first ones show in the list too |
| **Description** | You | [Markdown](#writing), for the product's page. Its first sentence shows in the list |
| **Images** | You | Up to 5 [files or links](#media-references), the first is the cover |
| **Delivery** | You | What the buyer gets once the payment confirms: a link, instructions. Kept encrypted. Shown as plain text with clickable links |
| **Ask** | You | Questions for the buyer |
| **From**, **Until** | You | The sale window |
| **Address** | You | `product`: paid to one address of its own. `order`: a new address for each order. Empty: as the store says. See [Addresses](#addresses) |

At most 1000 rows, and 5000 options and places in all of them.

**Type** decides how the store lays the product out, in the list and on its page, and the words it
uses. It changes nothing about how it is paid or delivered, so use whichever fits:

| Type | For | In the list | Its page |
|---|---|---|---|
| `goods` | Anything counted in units | Cards, or a compact list | Photos beside the price |
| `software` | An app, a plugin, a game | A wide card that presents it | A landing page: name, one line, a large picture, your text beside the price |
| `download` | A file to keep: a book, music, a template | Upright covers on a shelf | The cover beside the price |
| `subscription` | A membership or a plan. Needs a Duration that ends | Plans side by side with all they include | What it gives beside its periods |
| `service` | Work done for the buyer, or time with someone | Rows with what is done and for how much | Your text, or a timetable to pick from |
| `ticket` | Entry to an event, with a seat or without | Rows by date, the nearest first | The date, then the seats or the kinds of ticket |
| `slot` | A place held for a while: an ad, a sponsor's spot, a desk. Needs a Duration that ends | Cards with how many are free, and when the next one is | The places drawn where they are |
| `donation` | A gift with nothing owed | A line with the amounts | One column with the amounts |

Left empty, it is `subscription` when Duration ends, `software` when it is `lifetime`, else `goods`.

**Price**
- `25 USD`: worth $25 in every token of the Tokens tab that has a USD rate, rounded up to six
  significant digits (`0.00623053 ETH`).
- `25 USDC`: exactly 25 of every Tokens row named `USDC`, one per network. A token priced
  this way keeps this price even when the product also has a dollar price.

The storefront shows the first price as written (`$25`), or the lowest of several (`from $20`). The
product page lists each token and the network to send it on.

### Options

A product may be sold in several ways: sizes, editions, kinds of ticket, periods. Give each a line
in Price, a name and what it costs:

| Price | Duration | Stock |
|---|---|---|
| `S: 25 USD` ⏎ `M: 25 USD` ⏎ `XL: 28 USD` | | `S: 10` ⏎ `M: 20` ⏎ `XL: 0` |
| `Monthly: 10 USD` ⏎ `Yearly: 100 USD` | `Monthly: 1 month` ⏎ `Yearly: 1 year` | |
| `Personal: 45 USD` ⏎ `Team: 149 USD, 0.05 ETH` | `lifetime` | |

Duration, Stock and Seats say one thing for all options, or have a line for each. An option that has
no line there has no limit, or gives no access. At most 30 options.

Each option has a SKU of its own, the product's, `~` and its name: `t-shirt~XL`. It is what Orders
and Access show. An app that asks about `desktop-app` is told of whoever holds any of its options.
Don't rename an option once sold. The product's [codes](#codes) are shared by its options.

### Maps

When buyers choose a place, draw the places in a tab of their own and write the tab's name in the
product's **Map**. It can be a cinema or a stadium, the ads on a page, a README or a video's timeline,
the hours of a week, tables in a café: whatever stands in a grid.

- **A cell that says a price is a place**: `25 USD`, or a name from the product's Price (`VIP`), or `*`
  for a Price without names. Anything else written there is a label (`STAGE`, `Menu`, `Monday`), and
  an empty cell is a gap.
- **Merged cells are one**: a banner across a page, a box for four.
- **Say more of a place** beside its price, with `|` or on lines of its own: `VIP | Table 4 | By the
  window` is the place *Table 4* with a note.
- A place without a name is called by where it stands: the label its row begins with and its number
  (`A` and the 5th place: `A5`), or both labels when a row of them heads the columns (`10:00 Mon`).
- Each place is sold to one buyer. With a Duration that ends it is held for that long, the map says
  when it is free again, and its holder renews it.

**One map, many products.** What a name costs is said by the product, so the same hall serves every
evening: a row for each, the same Map, its own Date and Price. What is sold is counted for each apart.

| SKU | Map | Date | Price |
|---|---|---|---|
| `hamlet-friday` | `Hall` | `2027-01-15 19:00` | `Standard: 20 USD` ⏎ `Front: 35 USD` |
| `hamlet-sunday` | `Hall` | `2027-01-17 15:00` | `Standard: 15 USD` ⏎ `Front: 25 USD` |

A new sheet has three maps to copy: **Hall** (rows of seats and boxes), **Website** (ads on a page) and
**Timetable** (the hours of a week). To hold a place back, empty its price. A place that was sold stays
sold wherever its cell is moved, since it is known by its name: the SKU of seat A5 is
`hamlet-friday~A5`. A map has at most 2000 places, 300 rows and 104 columns: split a stadium into its
stands, a product for each.

### Addresses

**By default every product has one address**, made with its first order and used for all that follow.
A hundred payments of ten cents are then collected at once, for one network fee. With an address
for each they would cost more to collect than they bring.

Orders waiting at one address are told apart by their **exact amount**. The first asks for the price
itself, and one made while others wait asks for a hair more, a hundredth of the price at most:
`0.1 USDC`, then `0.100001`. The buyer is told to send it to the last digit, and that it is what
names their order. Several products paid together go to the store's common address.

A payment that fits no order (another amount, or sent without ordering) credits nobody. It is a row
in [Orders](#orders-and-stats) with the Status `unclaimed payment`: refund it, or give access in the
Access tab.

Write `order` in a product's **Address**, or in **ADDRESS** of the Payments tab for the whole store,
to give each order an address of its own. Then buyers can't see each other's payments, a payment in
parts adds up, and each address costs a fee to collect.

**Ask**: one question per line, at most 5, each at most 100 characters. A line ending in
` (optional)` may be left unanswered. Answers are plain text, at most 1000 characters each,
kept sealed with the order, shown to the buyer and added to the [Orders](#orders-and-stats) row.
Changing the questions voids the answers in open bags.

**From** and **Until**: before From the product is listed with when it goes on sale and can't be
bought. From Until on it is not listed. An order made inside the window and paid later still
completes. A renewal obeys the window like any other purchase.

## Posts

A post is any mix of text, images, video, audio and files, from one line to a long article. The
newest is first. Each has its own page, `/post/<ID>`.

| Column | Who | |
|---|---|---|
| **ID** | You or Stor | The post's address. Leave it empty and Stor makes one from the title. Don't change it once published |
| **Publish** | You | When it appears (UTC). A later date schedules it. Empty: a draft nobody sees |
| **Title** | You | Optional, at most 200 characters. Required with a Price |
| **Access** | You | Who may read it, see below |
| **Price** | You | Buys this one post for good |
| **Teaser** | You | Shown to everyone above a locked post. At most 2,000 characters |
| **Body** | You | [Markdown](#writing), up to 45,000 characters |
| **Media** | You | Up to 30 [files or links](#media-references), each on its own line |
| **Layout** | You | How several images are shown |
| **Status** | Stor | Whether it is live, or what to fix |

A post needs a Title, a Body or Media. At most 1000 rows.

**Free, for subscribers, sold one by one, or both:**

| Access | Price | Who reads it |
|---|---|---|
| empty or `free` | | Everyone |
| `members` | | Whoever holds any subscription |
| `pro, course` | | Whoever holds one of these SKUs |
| | `3 USD` | Whoever buys the post |
| `members` | `3 USD` | Subscribers, and whoever buys the post |

Access also takes the ID of a paid order (`ord_…`), for a post meant for one buyer. A locked
post shows its title, teaser, what is inside ("3 images · 4 min read") and a button for each
thing that opens it. Its body and media are kept sealed and never sent to who can't read them.

**Layout**, for several images in a row:

| Value | |
|---|---|
| `auto` | Tiles |
| `grid` | Equal tiles. The feed shows six and says how many more there are |
| `slider` | One at a time, swiped |
| `masonry` | Columns, each image whole |
| `stack` | One under another |

Any image opens full screen. Files other than images keep their place in the list: a player for
video and audio, a card for a PDF or a link.

## Writing

`Body`, `Teaser` and a product's `Description` are Markdown:

| Write | For |
|---|---|
| `# Heading`, `## Heading` | Headings |
| `**bold**`, `*italic*`, `~~struck~~`, `` `code` `` | Emphasis |
| `- item`, `1. item`, `- [x] done` | Lists, nested by indenting |
| `> quote` | A quote |
| `[text](https://…)`, `[Buy](/p/pro)` | Links, also to your own products and posts |
| `![](2)` | The 2nd file of *Media*, here in the text |
| `![](1) ![](2) ![](3)` on a line of their own | Several, as the post's Layout says |
| `![what it shows](https://…)` | An image from a link |
| Three backticks around lines | A block of code |
| `\| a \| b \|` and `\| --- \| --- \|` under it | A table |
| `---` | A line across |

A line break in the cell is a line break in the text (Ctrl+Enter, or ⌘+Enter, in a cell). Files
the text doesn't place are shown below it. These HTML tags work as well, without attributes:
`<b> <i> <u> <s> <mark> <small> <sub> <sup> <kbd> <br>` and
`<details><summary>Title</summary> … </details>` for text that opens on a click. Any other
HTML is shown as the characters it is.

## Codes

A pool of per-unit deliveries: a license key, a voucher, a download link, a seat, anything
that is different for each unit sold. The tab is **optional** and the merchant's: Stor
never adds it to a new sheet (download `Codes.csv` or type the header
`Code · SKU · Order`).

| Column | |
|---|---|
| **Code** | What one buyer receives, up to 500 characters. Unique in the tab. |
| **SKU** | The product it belongs to: one of the Products tab's. |
| **Order** | Empty for a free code. Stor writes the order's ID here when the code is delivered. |

Add rows as you get codes. A product with any code in the tab (used or free) delivers
**one code per unit sold**, and its Delivery text, if it has one, is shown beside it.
A product with a Duration that ends is one delivery per purchase, however many periods it
covers, so a renewal takes one code too. What can be bought is the smaller of what
Stock or Seats allows and the **free codes** (those with an empty Order), less the ones held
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
the Store tab's STATUS line, naming the row (`Error: Codes row 7: nope is not a SKU in Products`,
`… this code is already in row 3`, `… Code is longer than 500 characters`, or more than
50,000 rows), and the last good pool stays. Delete the rows of codes already delivered
to stay under the limit: the orders keep their codes. **A deleted tab** is not made again:
the products that had codes can't be sold, because a buyer never gets one without, and
STATUS says so (`Error: no Codes tab, so the 2 products with codes can't be sold`) until
the header row is back. The product's *Left* column counts the free codes.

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
file Stor can't see is named in the row's Status (`Fix: Drive file … is not shared with
Stor`). Stor learns a file's type and name the first time a
row names it, and serves it only while a row still does. Product images use
links valid until the end of the next UTC day; those of posts last
[`content_link_seconds`](configuration.md).

## Tokens

The tokens the store accepts, and their dollar rates. Created from the payment server's
tokens. Delete a row to stop accepting that token.

- **Token**: the name prices use (`USDC`). Several rows may share it, one per network.
- **Network**: for you. Stor shows the payment server's own name.
- **Asset**: what identifies the token exactly, contract included:
  `eip155:<chain>/erc20:<contract>` or `eip155:<chain>/slip44:<coin>` for a network's
  coin. It must be one the payment server offers.
- **CoinGecko**: the token's CoinGecko ID. Filled in, Stor keeps the rate up to date by it. Empty, the
  rate is yours to write.
- **USD rate**: dollars per token. Stor reads it from CoinGecko, about every five minutes and for all
  stores at once, and writes here what it converts dollar prices with. Nothing in the sheet fetches
  anything, so Google asks for no permission. Dollar stablecoins start at `1` with no CoinGecko ID.
  To set a rate by hand, empty the token's CoinGecko cell and type the number. A token without a
  rate takes only prices in itself. While CoinGecko doesn't answer, the last rate is used for two
  hours; after that `STATUS` names the token, and the store goes on with the others.
- **Rate time**: when CoinGecko priced it (UTC).

## Payments

`URL` is the origin of the payment server, such as `https://api.example.com`. `KEY` is a key of
your project there that can only create payment addresses and register webhooks. Payroof Wallet
fills both in when it creates the store. For a store made on Stor's page (or from another
device), Payroof Wallet → Project → Stores → **Connect store** issues the key and shows both, to
paste into the Value column. Anyone who can read the sheet can read the key: it creates
addresses and payment notifications for the project, and cannot move funds. A new URL or KEY
takes effect at the next sync.

When the payment server takes no new orders, the Store tab's `STATUS` ends with why (`Live · 12
products · not taking new orders: the payment server is low on disk space`), until it takes one
again or an hour has passed since it last refused.

`ADDRESS` is `product` (every product is paid to one address of its own) or `order` (each order to a
new one). See [Addresses](#addresses).

`EVENTS` and `EVENTS SECRET` are optional. Put an HTTPS address of yours in `EVENTS` and
Stor writes a new secret into `EVENTS SECRET` (`whsec_…`, from 32 random bytes); from then
on it sends your address a signed request when an order is paid, paid late or needs your
review. Clear `EVENTS` to stop, and `EVENTS SECRET` to get a new secret. See [Events](events.md).

## Access

`Key · SKU · Product · From · Until · Revoked · Order`, one row per grant: Stor appends one for
each paid line that grants access, and you tick **Revoked**, change **From** or **Until**, delete
rows or add your own. Stor reads the whole tab every sync (up to 50,000 rows). A deleted Access
tab is written again with every grant Stor knew. The full model is in [Access](access.md).

## Orders and Stats

Stor appends a row when an order is paid or needs you: `Date · Order · SKU · Product · Quantity ·
Amount · Token · Network · Status · Transaction · Answers`.

| Status | |
|---|---|
| `delivered` | Done |
| `late payment` | Paid, with nothing left to deliver: refund or replace it |
| `manual review` | Money confirmed but not the whole amount in time, or a timely payment is still unconfirmed `seen_hold_hours` after the deadline |
| `unclaimed payment` | A payment to a product's [address](#addresses) that no order asked for: another amount, or no order at all. Refund it, or give access. SKU is the product whose address it reached |
| `stray payment` | A transfer in another token or network than the order asked for. Its Amount, Token, Network and Transaction are what arrived, to refund. It doesn't stop the order from being paid |

An order that is reviewed and later paid has a row for each. Stor never edits or removes rows. A
deleted Orders tab is created again, empty. Values are written as data, never as formulas.

The Stats tab is formulas over Orders, found by column name, with a chart beside each table:
sales per day, by token, by network, and top products. It leaves out what isn't a sale. Edit or delete
it freely.

## Sharing the sheet with Stor

Share the sheet with Stor's service account (`GET /v1/info` → `share_with`) as **Editor**. Share
the Drive files and folders your media come from with the same account as **Viewer** (see
[Media references](#media-references)). Stor reads the first 1001 rows and 40 columns of each tab
(Access and Codes in pages, as far as they go), at most 30 tabs, every `sync_seconds`. A sheet
Stor can't read (deleted, or no longer shared) for `deactivate_after_days` ends its store for
good. Its address is never reused.
