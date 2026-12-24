# MTG Ledger

A Linux desktop app (Tauri 2) for managing a Magic: The Gathering collection. It replaces CardLedger (Django): a Rust
library (`crates/ledger`) with SQLite storage, catalog import from Scryfall and CardTrader and a local axum API, and
a Tauri shell (`app/src-tauri`) that starts the server on `127.0.0.1` and opens the React UI (`ui/`) on it.

## Local development

Building needs the WebKitGTK development libraries, which an immutable host such as Bluefin does not ship. The build
environment is a dev container (`.devcontainer/`): Fedora 45 like the host, with Rust, Node.js, the Tauri CLI and the
Tauri system libraries. Running the app needs only the runtime libraries, which the host already has: build in the
container, run on the host.

### First setup

1. Install the VS Code extension "Dev Containers" (`ms-vscode-remote.remote-containers`). Docker must be running.
2. Open the repository in VS Code and run **Dev Containers: Reopen in Container**. The first build of the image takes
   a few minutes (it installs Rust and compiles the Tauri CLI); `npm ci` for the UI runs once the container is created.

Without VS Code, the [devcontainer CLI](https://github.com/devcontainers/cli) does the same:

```bash
devcontainer up --workspace-folder .
devcontainer exec --workspace-folder . bash        # a shell inside the container
```

### Everyday commands (inside the container)

- Rust tests: `cargo test --workspace`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- UI tests and type check: `cd ui && npm test && npm run typecheck`
- Release build of the app: `cd app/src-tauri && cargo tauri build --no-bundle` (also builds the UI into `ui/dist`)
- Package: `cd app/src-tauri && cargo tauri build --bundles rpm` (in `target/release/bundle/rpm/`)

`ui/dist` is git-ignored; when it is missing the build creates an empty placeholder, enough for `cargo build`,
`cargo test` and clippy. A release build that shows the UI needs `cd ui && npm run build` first (the `cargo tauri build`
commands above do it).

### Running the app (on the host)

The app always runs on the host; the container only builds. The container shares the repository folder with the
host, so what it builds is on the host too.

**Development** (UI hot reload):

1. In the container, start Vite and leave it running: `cd ui && npm run dev`
2. In the container, build the debug binary: `cargo build -p mtg-ledger`
3. On the host, from the repository folder: `./target/debug/mtg-ledger`

The debug binary starts the API on `127.0.0.1:8765` and opens its window on Vite (`http://localhost:5173`). The
container uses the host network, so the window reaches Vite and Vite's `/api` proxy reaches the app. UI changes
reload in the window by themselves; after a Rust change, rebuild (step 2) and restart the app (step 3).

**Release** (the UI bundled in the binary, no Vite):

1. In the container: `cd app/src-tauri && cargo tauri build --no-bundle`
2. On the host: `./target/release/mtg-ledger`

It prints `mtg-ledger: server on http://127.0.0.1:<port>` and opens its window. The rpm
(`cargo tauri build --bundles rpm`) can be installed on the host with
`rpm-ostree install target/release/bundle/rpm/*.rpm`, then reboot.

Data lives in `$XDG_DATA_HOME/mtg-ledger/` (default `~/.local/share/mtg-ledger/`), the same for every way of running
the app.
