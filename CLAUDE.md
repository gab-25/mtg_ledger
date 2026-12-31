# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

MTG Ledger is a Linux-only Tauri 2 desktop app for a Magic: The Gathering collection, a rewrite of CardLedger (Django +
React + browser extension). `README.md` covers setup and the everyday commands in full; this file adds what the
README does not.

## Where commands run

The host is immutable (Bluefin) and lacks WebKitGTK headers, so anything that builds `app/src-tauri` runs inside the
distrobox `mtg-ledger` (from `distrobox.ini`); Rust and Node come from the shared home, so the box and the host use the
same toolchains. From the host, wrap such commands:

```bash
distrobox enter mtg-ledger -- bash -lc 'cd /var/home/gab25/Projects/mtg_ledger && cargo test --workspace'
```

`cargo test -p ledger`, `cargo clippy -p ledger`, and everything under `ui/` and `market-agents/` work directly on the
host. Run the built app on the host: `./target/release/mtg-ledger`. Stop only processes you started, by PID.

## Checks (what CI runs, `.github/workflows/ci.yml`)

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`
- In `ui/` and in `market-agents/`: `npm run typecheck && npm test && npm run build`

Single tests: `cargo test -p ledger --test sync_cardmarket <name_filter>` (integration tests are one file per area in
`crates/ledger/tests/`, shared harness in `tests/common/`); `cd ui && npx vitest run src/pages/OrdersPage.test.tsx`.

The test profile builds `ledger` at `opt-level = 2` because `vision` runs tight pixel loops; the first test build is
slow, plain `cargo build` stays in the dev profile.

Release: pushing a `v*` tag runs `release.yml`, which reruns CI and publishes an AppImage. The version lives once in the
root `Cargo.toml` (`[workspace.package]`).

## Architecture

Three build units plus a TypeScript agent bundle:

- **`crates/ledger`**: all the domain logic and storage, no Tauri dependency. `Db` is one SQLite connection behind
  `Arc<Mutex<_>>`; schema changes are new files in `src/db/migrations/` appended to the list in `src/db/mod.rs` (never
  edit a shipped migration). `src/api/` is an axum server, one module per area, mirroring the old Django/DRF API: a
  session cookie, a Django-style `csrftoken` cookie checked against `X-CSRFToken`, DRF-shaped error bodies
  (`api/errors.rs`). The UI was written against that Django API and still speaks it, so keep the wire format DRF-like.
- **`app/src-tauri`** (binary `mtg-ledger`): a thin shell. `main.rs` opens the DB in `$XDG_DATA_HOME/mtg-ledger/`,
  starts the axum server on `127.0.0.1` (random port in release, 8765 in dev), and opens the main window on
  `/launch?ticket=…`, a one-shot ticket exchanged for the session cookie. In dev the window loads Vite on :5173, and
  `ui/proxy.ts` forwards `/api`, `/launch` and `/media` to :8765. In release the axum server serves `ui/dist` itself.
- **`ui/`**: React + TanStack Router (file routes in `src/routes/`, `routeTree.gen.ts` is generated) + TanStack
  Query; API clients per area in `src/api/`, all going through `src/api/client.ts`.
- **`market-agents/`**: the page agent injected into the Cardmarket site. It only parses and fetches inside
  the page; all sync orchestration is Rust.

### Market sync

The sync and the order-shipping jobs (`ledger::sync`, `ledger::orders::ship`) reach each market differently.
CardTrader goes through its official API (`ledger::cardtrader`, `CtApiAgent`): the personal token lives in
`<data dir>/cardtrader-token` and is set in Settings; there is no CardTrader window or page agent. Cardmarket has no API
and is driven through the `MarketDriver` trait (`sync/driver.rs`). `app/src-tauri/src/market.rs` implements it with
hidden webview windows: it `eval`s the agent from `market-agents/dist/` (embedded with `include_str!`) and receives
answers through the single IPC command `agent_result`; `create(MarketCode::Ct, …)` is an error. Tests use `FakeDriver`
(`sync/fake.rs`, enabled for integration tests by the `fake-driver` feature that the crate's dev-dependency on itself
turns on). Each market has one lock shared by sync and shipping. `cookies.rs` saves and restores Cardmarket's session
cookies in plain text in the data dir, because WebKitGTK drops them on close; this is a deliberate user decision, not a
bug to fix with a keyring.

`ui/dist` and `market-agents/dist` are git-ignored; `app/src-tauri/build.rs` writes placeholders so cargo builds without
npm. `cargo tauri dev` does not build the agent: run `cd market-agents && npm run build` first, or every Cardmarket sync
fails with "agent is not loaded".

### Card scan

`ledger::vision` is pure-Rust recognition (no OpenCV): card detection, pHash, and an index built under
`<data dir>/vision/` by the catalog update job (`catalog/job.rs`). `ledger::scan` holds scan sessions; the UI camera code
lives in `ui/src/camera` and `ui/src/autoscan`. The main window grants only camera permission, and only to its own
origin.

## Porting from CardLedger

Much code is a port of CardLedger, whose sources no longer exist: the code and its tests are now the only reference
(ported tests keep the original test names in their header comment).
