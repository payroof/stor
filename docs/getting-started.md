---
title: Getting started
description: Open a store from an empty Google Sheet, connect your payments and make a first sale.
---

# Getting started

You need a Google account, [Payroof Wallet](https://payroof.github.io/wallet/), where the money
arrives, and a Stor server: [run your own](configuration.md) or use one you trust. Your store will
live at a subdomain of that server, such as `your-name.example.com`.

## 1. Share a sheet

[Create an empty sheet](https://docs.google.com/spreadsheets/create), or use one you have. Then share
it as **Editor** with the address shown on the server's home page.

## 2. Create the store

Paste the sheet's link on the server's home page and choose a name. Stor adds the tabs your sheet
lacks, with sample products to edit.

> [!IMPORTANT]
> The name and the sheet stay linked for good. A name is never given out again.

## 3. Connect payments

1. In Payroof Wallet, connect an account to your Payroof server with **Regular addresses**, the default
   for stores: buyers pay addresses derived from the account's root key, and you spend it with an
   ordinary transfer.
2. Open **Project → Stores → Connect store**.
3. Copy its `URL` and `KEY` into the sheet's **Payments** tab.

The key can create payment addresses and nothing more. It cannot move money.

You can also create the store from the Wallet. It then fills in both values for you.

## 4. Look around, then add your products

Open your store: it has a page of every kind, filled with samples. The button beside its name switches
between them. Keep the ones that fit in the [**Sections**](google-sheets.md#sections) tab, untick or delete the rest, and name your front
page in **Home** of the Store tab.

Replace the samples in the **Products** tab. White columns are yours, grey ones are Stor's. A first
product needs only a SKU, a title, a price and what the buyer receives, with **Show** ticked:

| SKU | Show | Title | Type | Price | Delivery |
|---|---|---|---|---|---|
| `guide` | ☑ | Field guide (PDF) | `download` | `12 USD` | The link or text shown after payment |

`12 USD` accepts every token of the Tokens tab at its dollar rate. `12 USDC` asks for exactly that token.

If you write, draw or record, use the **Posts** tab too: each row is a post, free, for subscribers or
sold by itself. Otherwise delete it.

## 5. Check the status

Stor reads the sheet every two minutes and writes the result into `STATUS` on the Store tab:

- `Live · 12 products · 4 posts`: everything is online.
- `Error: Products row 7: …`: fix that row. Its own Status cell says the same. Until then, the last
  good version stays online.

## 6. Make a test purchase

Buy something cheap in your own store. The money goes to your own wallet, and a paid order appears in
the **Orders** tab.

## Next

- [Every tab and column](google-sheets.md), with posts, questions, sale windows, codes and media
- [Licenses, subscriptions, ad slots and the buyer's key](access.md)
- [Tell your own systems about orders](events.md)
- [Run your own server](configuration.md)
