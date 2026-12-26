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
   for stores: every order pays an address derived from the account's root key, and you spend it with an
   ordinary transfer.
2. Open **Project → Stores → Connect store**.
3. Copy its `URL` and `KEY` into the sheet's **Payments** tab.
4. When Google asks whether the sheet may fetch external data, click **Allow access**: the Tokens
   tab reads its dollar rates that way.

The key can create payment addresses and nothing more. It cannot move money.

You can also create the store from the Wallet. It then fills in both values for you.

## 4. Add your products

Replace the samples in the **Catalog** tab. A first product needs only a SKU, a title, a price, a
stock and what the buyer receives:

| SKU | Title | Price | Stock | Delivery |
|---|---|---|---|---|
| `guide` | Field guide (PDF) | `12 USD` | `100` | The link or text shown after payment |

`12 USD` accepts every token of the Tokens tab at its dollar rate. `12 USDC` asks for exactly that token.

## 5. Check the status

Stor reads the sheet every two minutes and writes the result into `STATUS` on the Payments tab:

- `Live · 12 products`: everything is online.
- `Error: Catalog row 7: Stock must be a whole number`: fix that row. Until then, the last good
  version stays online.

## 6. Make a test purchase

Buy something cheap in your own store. The money goes to your own wallet, and a paid order appears in
the **History** tab.

## Next

- [Every tab and column](google-sheets.md), with questions, sale windows, codes and media
- [Licenses, subscriptions and ad slots](access.md)
- [Tell your own systems about orders](events.md)
- [Run your own server](configuration.md)
