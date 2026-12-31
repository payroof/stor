---
title: Development
description: Build Stor, run the checks that CI runs, and release.
---

# Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
for f in web/*.js web/*/*.js; do node --check "$f"; done
node --test tests/*.test.mjs          # browser code: pages, posts, player, proof of work, QR codes
cargo build --locked --release
docker build -t stor:dev .
```

The browser code has no build step. What a page needs is served as it is in `web/`: shared modules
and stylesheets, and in `web/storefront/` the storefront's own pages (`state.js` is what they
share). A new file is added to `src/http/assets.rs` and to the page's `<head>`.

## Documentation

This site is built from `docs/` with [VitePress](https://vitepress.dev) and published to GitHub
Pages when `main` changes.

```sh
cd docs && npm ci
npm run dev      # preview while writing
npm run build    # what CI runs; fails on a dead link
```

## Release

Versions follow [SemVer](https://semver.org). Changes are listed in
[CHANGELOG.md](../CHANGELOG.md). Pushing a tag `vX.Y.Z` that
matches `Cargo.toml` runs the release workflow. After the checks, two things go on side by side:
the image `ghcr.io/payroof/stor:X.Y.Z` (and `latest`) for amd64 and arm64, and four archives of
the binary, then a GitHub release with them and the changelog section, then the crate
[`stortop`](https://crates.io/crates/stortop). Nothing is deployed automatically.
