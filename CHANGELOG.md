# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.2.0] - 2026-11-29

### Added
- Access: a Catalog `Access` column (`lifetime`, or a period such as `1 month`) makes a product grant the buyer's key access. Apps, sites and scripts check it with `GET /v1/access` (`Authorization: Bearer <key>`, open CORS, no cookie).
- Keys chosen by the seller's app or site, passed in the product link's `#access=` fragment, or issued by Stor at checkout and shown with the delivery. `PATCH /v1/cart` sets the bag's key.
- Subscriptions and slots: quantity counts periods, renewing extends from the current end, and the Stock of a product with a period is how many keys may hold it at once.
- An Access tab, the record of who holds what: Stor appends each paid grant, and the merchant revokes, extends or adds rows. Changes take effect at the next sync. A deleted Access tab is written again with every known grant.
- The Stats tab's stock-left table counts the keys holding a product with a period.
- [docs/access.md](docs/access.md) with recipes for an app, an ad block and a README sponsor line.

### Changed
- The Catalog header is `SKU · Title · Description · Price · Stock · Access · Images · Delivery`.
- Dates are read as serial numbers, whatever the sheet's locale.
- A sheet whose tabs can't be told apart no longer gets new History tabs, and its STATUS line reports why.
- Rust 1.100.0 and updated dependencies (altcha 1.1, jsonwebtoken 12, sqlx 0.9.1, tokio 1.54, toml 1.2 and others).
- The database schema changed. Start 0.2.0 with a new database.

## [0.1.0] - 2026-10-25

First public release.

### Added
- Storefronts kept in Google Sheets: one request maps a subdomain to a sheet, and Stor prepares the Catalog, Branding, Payments, History and Stats tabs.
- Exact cryptocurrency checkout through Payroof, with QR codes, payment windows and partial payments that add up.
- Delivery of encrypted product text only after the payment is confirmed.
- Stock reservation at checkout, released when a payment window expires.
- Paid orders appended to the History tab, with a Stats tab for sales charts.
- Light, dark and automatic themes with optional custom CSS.
- Single static binary with embedded web UI and SQLite, a hardened Docker image, health endpoints and graceful shutdown.
