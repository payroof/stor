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
node --test tests/*.test.mjs          # browser code: UI, proof of work, QR codes
cargo build --locked --release
docker build -t stor:dev .
```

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
[CHANGELOG.md](../CHANGELOG.md). Pushing a tag `vX.Y.Z` that matches `Cargo.toml` runs
the release workflow: checks, then crates.io
[`stortop`](https://crates.io/crates/stortop), then `ghcr.io/payroof/stor:X.Y.Z`, then
a GitHub release with the changelog section and prebuilt binaries. Nothing is deployed
automatically.
