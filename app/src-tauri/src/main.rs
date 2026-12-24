// Hides the console window on Windows release builds; harmless elsewhere.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;
use std::net::SocketAddr;

use ledger::api::{auth::LaunchTicket, serve, AppState};
use ledger::catalog::job::CatalogJob;
use ledger::catalog::{http, Sources};
use ledger::images::ImageCache;
use ledger::Db;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

const DEV_API_PORT: u16 = 8765;
const DEV_UI_URL: &str = "http://localhost:5173";

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db = Db::open(&data_dir.join("ledger.sqlite3"))?;
            let job = CatalogJob::new(
                db.clone(),
                http::client(),
                Sources::default(),
                data_dir.join("cache"),
            );
            let (launch, ticket) = LaunchTicket::new();
            let dev = cfg!(debug_assertions);
            let ui_dir = if dev {
                None
            } else {
                Some(app.path().resource_dir()?.join("ui/dist"))
            };
            let state = AppState {
                db,
                catalog_job: job,
                launch,
                images: ImageCache::new(data_dir.join("images"), http::client()),
                ui_dir,
            };
            let port = if dev { DEV_API_PORT } else { 0 };
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            // The server must be listening before the window navigates to it.
            let (bound, _handle) = tauri::async_runtime::block_on(serve(state, addr))?;
            eprintln!("mtg-ledger: server on http://{bound}");
            let origin = if dev {
                DEV_UI_URL.to_string()
            } else {
                format!("http://{bound}")
            };
            let url = format!("{origin}/launch?ticket={ticket}").parse()?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("MTG Ledger")
                .inner_size(1400.0, 900.0)
                .build()?;
            Ok::<(), Box<dyn Error>>(())
        })
        .run(tauri::generate_context!())
        .expect("error while running MTG Ledger");
}
