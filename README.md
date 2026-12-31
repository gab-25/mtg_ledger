# MTG Ledger

A Linux desktop app (Tauri 2) for managing a Magic: The Gathering collection. It replaces CardLedger (Django): a Rust
library (`crates/ledger`) with SQLite storage, catalog import from Scryfall and CardTrader and a local axum API, and
a Tauri shell (`app/src-tauri`) that starts the server on `127.0.0.1` and opens the React UI (`ui/`) on it.

## Local development

Building needs the WebKitGTK development libraries, which an immutable host such as Bluefin does not ship. They live
in a [distrobox](https://distrobox.it) defined by `distrobox.ini`: Fedora 45 like the host, with only the system
development packages. Rust (`~/.cargo`) and Node.js (`~/.nvm`) are the host's own, shared through the home folder, so
the box and the host use the same toolchains and caches. Binaries built in the box run on the host.

### Prerequisites on the host

- Rust stable via rustup, Node.js (e.g. via nvm) and distrobox (preinstalled on Bluefin).
- The Tauri CLI, once: `cargo install tauri-cli --version "^2" --locked` (run it inside the box, it needs the system
  libraries to build; it lands in the shared `~/.cargo/bin`).

### First setup

```bash
distrobox assemble create --file distrobox.ini   # creates the box "mtg-ledger"
distrobox enter mtg-ledger                       # a shell inside it, in the same folder
cd ui && npm ci                                  # UI dependencies
```

After changing `distrobox.ini`: `distrobox assemble create --replace --file distrobox.ini`.

### Market agents

The page agent that the backend injects into the Cardmarket window is TypeScript, ported from the CardLedger
extension, in `market-agents/` (CardTrader goes through its official API, no window). Build them with `cd market-agents && npm ci && npm run build` (output in
`market-agents/dist/`; tests with `npm test`). The Tauri build runs this too (`beforeBuildCommand`), but a dev build
(`cargo tauri dev`) does not: run the build once first, otherwise every sync fails with "agent is not loaded".

### Everyday commands (inside the box)

- Development mode with hot reload: `cd app/src-tauri && cargo tauri dev` (Vite on :5173, API on :8765). The box
  shares the host's display, so the window opens on the desktop.
- Rust tests: `cargo test --workspace`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- UI tests and type check: `cd ui && npm test && npm run typecheck`
- Release build: `cd app/src-tauri && cargo tauri build --no-bundle` (also builds the UI into `ui/dist`)
- Package: `cd app/src-tauri && cargo tauri build --bundles rpm` (in `target/release/bundle/rpm/`)

The UI commands and `cargo test -p ledger` need no WebKitGTK and also work directly on the host.

`ui/dist` is git-ignored; when it is missing the build creates an empty placeholder, enough for `cargo build`,
`cargo test` and clippy. A release build that shows the UI needs `cd ui && npm run build` first (the `cargo tauri build`
commands above do it).

### Running the app on the host

The box shares the repository folder with the host, so a release build made in the box runs on the host:

```bash
./target/release/mtg-ledger
```

It prints `mtg-ledger: server on http://127.0.0.1:<port>` and opens its window. The rpm can also be installed on the
host (`rpm-ostree install target/release/bundle/rpm/*.rpm`, then reboot).

Data lives in `$XDG_DATA_HOME/mtg-ledger/` (default `~/.local/share/mtg-ledger/`), the same for every way of running
the app.
