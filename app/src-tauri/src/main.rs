use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use ledger::api::{auth::LaunchTicket, serve, AppState};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::images::ImageCache;
use ledger::sync::job::SyncJobs;
use ledger::Db;
mod cookies;
mod market;

use market::{CallRegistry, TauriDriver};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const DEV_API_PORT: u16 = 8765;
const DEV_UI_URL: &str = "http://localhost:5173";

/// `$XDG_DATA_HOME/mtg-ledger`, falling back to `$HOME/.local/share/mtg-ledger`.
fn data_dir_from(xdg: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = match xdg.filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => PathBuf::from(home.filter(|v| !v.is_empty())?).join(".local/share"),
    };
    Some(base.join("mtg-ledger"))
}

fn data_dir() -> Result<PathBuf, Box<dyn Error>> {
    data_dir_from(
        std::env::var("XDG_DATA_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
    .ok_or_else(|| "cannot locate the data directory: neither XDG_DATA_HOME nor HOME is set".into())
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![market::agent_result])
        .setup(|app| {
            let data_dir = data_dir()?;
            std::fs::create_dir_all(&data_dir)
                .map_err(|e| format!("failed to create {}: {e}", data_dir.display()))?;
            let db_path = data_dir.join("ledger.sqlite3");
            let db = Db::open(&db_path)
                .map_err(|e| format!("failed to open database at {}: {e}", db_path.display()))?;
            let job = CatalogJob::new(
                db.clone(),
                http::client(),
                Sources::default(),
                data_dir.join("cache"),
            );
            let registry = Arc::new(CallRegistry::default());
            app.manage(registry.clone());
            let driver = TauriDriver::new(app.handle().clone(), data_dir.clone(), registry);
            let (launch, ticket) = LaunchTicket::new();
            let dev = cfg!(debug_assertions);
            let ui_dir = if dev {
                None
            } else {
                Some(app.path().resource_dir()?.join("ui/dist"))
            };
            let state = AppState {
                sync_jobs: SyncJobs::new(db.clone(), Arc::new(driver)),
                db,
                catalog_job: job,
                launch,
                images: ImageCache::new(data_dir.join("images"), http::client()),
                ui_dir,
            };
            let port = if dev { DEV_API_PORT } else { 0 };
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            // The server must be listening before the window navigates to it.
            let (bound, _handle) = tauri::async_runtime::block_on(serve(state, addr))
                .map_err(|e| format!("failed to start the local server on {addr}: {e}"))?;
            eprintln!("mtg-ledger: server on http://{bound}");
            let origin = if dev {
                DEV_UI_URL.to_string()
            } else {
                format!("http://{bound}")
            };
            let url = format!("{origin}/launch?ticket={ticket}").parse()?;
            let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("MTG Ledger")
                .inner_size(1400.0, 900.0)
                .build()?;
            // Closing the app interrupts a running sync: market windows (even hidden ones) must not keep it alive.
            let handle = app.handle().clone();
            main.on_window_event(move |event| match event {
                // Too late to read the webview cookies once the window is destroyed: save the Cardmarket session now.
                WindowEvent::CloseRequested { .. } => {
                    market::save_open_cardmarket_session(&handle, &data_dir);
                }
                WindowEvent::Destroyed => handle.exit(0),
                _ => {}
            });
            Ok::<(), Box<dyn Error>>(())
        })
        .run(tauri::generate_context!())
        .expect("error while running MTG Ledger");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_prefers_xdg_data_home() {
        assert_eq!(
            data_dir_from(Some("/x/data"), Some("/home/u")),
            Some(PathBuf::from("/x/data/mtg-ledger"))
        );
    }

    #[test]
    fn data_dir_falls_back_to_home() {
        let expected = Some(PathBuf::from("/home/u/.local/share/mtg-ledger"));
        assert_eq!(data_dir_from(None, Some("/home/u")), expected);
        assert_eq!(data_dir_from(Some(""), Some("/home/u")), expected);
        assert_eq!(data_dir_from(None, None), None);
    }
}
