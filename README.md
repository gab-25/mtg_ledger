# MTG Ledger

A Linux desktop app (Tauri 2) for managing a Magic: The Gathering collection. It replaces CardLedger (Django): a Rust
library (`crates/ledger`) with SQLite storage, catalog import from Scryfall and CardTrader and a local axum API, and
a Tauri shell (`app/src-tauri`) that starts the server on `127.0.0.1` and opens the React UI (`ui/`) on it.

Data lives in `$XDG_DATA_HOME/mtg-ledger/` (default `~/.local/share/mtg-ledger/`).

## Prerequisites (Linux)

- Rust stable, Node.js and npm. Run `cd ui && npm run build` once, or the build creates an empty `ui/dist` placeholder (enough for `cargo build`, `cargo test` and clippy).
- WebKitGTK and the usual Tauri system libraries (on Fedora: `webkit2gtk4.1-devel`, `gtk3-devel`,
  `libappindicator-gtk3-devel`, `librsvg2-devel`, `openssl-devel`). On an immutable host, use a toolbox container.
- The Tauri CLI: `cargo install tauri-cli --version "^2"`.
- UI dependencies: `cd ui && npm install`.

## Commands

- Run the app in development (Vite on :5173, API on :8765): `cd app/src-tauri && cargo tauri dev`
- Rust tests: `cargo test --workspace` (lint: `cargo clippy --workspace --all-targets -- -D warnings`)
- UI tests: `cd ui && npm test`
- Package: `cd app/src-tauri && cargo tauri build --bundles rpm`
