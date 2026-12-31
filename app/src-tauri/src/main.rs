use std::error::Error;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ledger::api::{auth::LaunchTicket, serve, AppState};
use ledger::cardtrader::client::API_BASE;
use ledger::catalog::job::{CatalogJob, VisionConfig};
use ledger::catalog::{http, Sources};
use ledger::images::ImageCache;
use ledger::orders::ship::ShipState;
use ledger::sync::job::{CtConfig, SyncJobs, SyncState};
use ledger::sync::price_guide::{HttpPriceGuide, CACHE_FILE, CM_PRICE_GUIDE_URL};
use ledger::sync::types::MarketCode;
use ledger::Db;
mod cookies;
mod fonts;
mod market;

use market::{CallRegistry, TauriDriver};
use percent_encoding::percent_decode_str;
use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

const DEV_API_PORT: u16 = 8765;
const DEV_UI_URL: &str = "http://localhost:5173";

/// What the main window answers to a WebKit permission request: only the camera, and only for a page on the app's
/// own `origin`; everything else (microphone, screen capture, geolocation, notifications, other origins) is denied.
fn media_permission(origin: &str, page_url: &str, kind: PermissionKind) -> PermissionResponse {
    let same_origin = match (tauri::Url::parse(origin), tauri::Url::parse(page_url)) {
        (Ok(own), Ok(page)) => page.origin() == own.origin(),
        _ => false,
    };
    if same_origin && kind == PermissionKind::Camera {
        PermissionResponse::Allow
    } else {
        PermissionResponse::Deny
    }
}

/// The file an attachment link points at: a URL on the app's own `origin` whose path is `/media/<file>`, resolved
/// inside `media_dir` like the `/media` route does. None for any other URL or an unsafe or missing path.
fn attachment_path(origin: &str, media_dir: &Path, url: &str) -> Option<PathBuf> {
    let url = tauri::Url::parse(url).ok()?;
    let own = tauri::Url::parse(origin).ok()?;
    if url.origin() != own.origin() {
        return None;
    }
    let rel = url.path().strip_prefix("/media/")?;
    let rel = percent_decode_str(rel).decode_utf8().ok()?;
    let path = ledger::api::media::resolve(media_dir, &rel)?;
    path.is_file().then_some(path)
}

/// The origins a link may open in the system browser from the main window (the token page, "Open on <market>").
const MARKET_ORIGINS: [&str; 2] = ["https://www.cardtrader.com", "https://www.cardmarket.com"];

/// The URL of a link to a market site, to open in the system browser: https on exactly one of `MARKET_ORIGINS`
/// (default port, no credentials). None for any other URL.
fn market_link(url: &str) -> Option<tauri::Url> {
    let url = tauri::Url::parse(url).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let origin = url.origin().ascii_serialization();
    MARKET_ORIGINS.contains(&origin.as_str()).then_some(url)
}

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

const CLOSE_WARNING: &str = "A sync or a shipment is running. Closing now can leave listings or orders on the market that the app doesn't know about. Close anyway?";

/// Closing the app while a market sync or a shipment runs loses what the run confirmed but has not reported yet:
/// the user is asked.
fn close_needs_confirmation(cm: SyncState, ct: SyncState, ship: ShipState) -> bool {
    cm == SyncState::Running || ct == SyncState::Running || ship == ShipState::Running
}

fn main() {
    // Before GTK starts: the web processes inherit the environment.
    if let Ok(data_dir) = data_dir() {
        let config = fonts::appimage_config(
            std::env::var("APPIMAGE").ok().as_deref(),
            std::env::var("FONTCONFIG_FILE").ok().as_deref(),
            &data_dir,
        );
        if let Some(config) = config {
            std::env::set_var("FONTCONFIG_FILE", config);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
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
            )
            .with_vision(VisionConfig::new(data_dir.clone()));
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
            let price_guide = HttpPriceGuide::new(
                http::client(),
                CM_PRICE_GUIDE_URL.into(),
                data_dir.join("cache").join(CACHE_FILE),
            );
            let sync_jobs = SyncJobs::new(db.clone(), Arc::new(driver))
                .with_price_guide(Arc::new(price_guide))
                .with_cardtrader(CtConfig {
                    api_base: API_BASE.into(),
                    data_dir: data_dir.clone(),
                    job_poll: None,
                });
            let state = AppState {
                sync_jobs: sync_jobs.clone(),
                db,
                catalog_job: job,
                launch,
                images: ImageCache::new(data_dir.join("images"), http::client()),
                media_dir: data_dir.join("media"),
                data_dir: data_dir.clone(),
                ui_dir,
                ct_api_base: API_BASE.to_string(),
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
            let media_dir = data_dir.join("media");
            let own_origin = origin.clone();
            let permission_origin = origin.clone();
            let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("MTG Ledger")
                .inner_size(1400.0, 900.0)
                // An attachment link (target=_blank) opens in the system viewer, a link to a market site in the system
                // browser; no new window is ever allowed.
                .on_new_window(move |url, _features| {
                    if let Some(path) = attachment_path(&own_origin, &media_dir, url.as_str()) {
                        if let Err(e) = std::process::Command::new("xdg-open").arg(&path).spawn() {
                            eprintln!("mtg-ledger: cannot open {}: {e}", path.display());
                        }
                    } else if let Some(link) = market_link(url.as_str()) {
                        if let Err(e) = std::process::Command::new("xdg-open")
                            .arg(link.as_str())
                            .spawn()
                        {
                            eprintln!(
                                "mtg-ledger: cannot open {}: {e}",
                                link.origin().ascii_serialization()
                            );
                        }
                    }
                    NewWindowResponse::Deny
                })
                // Only the main window has this handler (market windows have none). WebKit does not tell which page
                // asks, so the webview's current URL stands in for it.
                .on_permission_request(move |webview, kind| {
                    let page = webview.url().map(|u| u.to_string()).unwrap_or_default();
                    media_permission(&permission_origin, &page, kind)
                })
                .build()?;
            // wry leaves WebKitGTK's `enable-media-stream` off, so getUserMedia would not exist at all.
            #[cfg(target_os = "linux")]
            main.with_webview(|w| {
                use webkit2gtk::{SettingsExt, WebViewExt};
                if let Some(settings) = WebViewExt::settings(&w.inner()) {
                    settings.set_enable_media_stream(true);
                }
            })?;
            // Closing the app interrupts a running sync: market windows (even hidden ones) must not keep it alive.
            let handle = app.handle().clone();
            let window = main.clone();
            let asking = Arc::new(AtomicBool::new(false));
            main.on_window_event(move |event| match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let running = close_needs_confirmation(
                        sync_jobs.status(MarketCode::Cm).state,
                        sync_jobs.status(MarketCode::Ct).state,
                        sync_jobs.ship().status().state,
                    );
                    if !running {
                        // Too late to read the webview cookies once the window is destroyed: save the session now.
                        market::save_open_cardmarket_session(&handle, &data_dir);
                        return;
                    }
                    api.prevent_close();
                    // one dialog at a time: a second close request while it is showing is ignored
                    if asking.swap(true, Ordering::SeqCst) {
                        return;
                    }
                    let asking = asking.clone();
                    let (handle, window, data_dir) =
                        (handle.clone(), window.clone(), data_dir.clone());
                    handle
                        .dialog()
                        .message(CLOSE_WARNING)
                        .parent(&window)
                        .title("Sync or shipment running")
                        .kind(MessageDialogKind::Warning)
                        .buttons(MessageDialogButtons::OkCancelCustom(
                            "Close anyway".into(),
                            "Wait".into(),
                        ))
                        .show(move |close| {
                            asking.store(false, Ordering::SeqCst);
                            if close {
                                market::save_open_cardmarket_session(&handle, &data_dir);
                                let _ = window.destroy();
                            }
                        });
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
    fn attachment_links_open_only_own_media_files() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("media");
        std::fs::create_dir_all(media.join("purchases")).unwrap();
        std::fs::write(media.join("purchases/x y.pdf"), b"%PDF").unwrap();
        std::fs::write(dir.path().join("x"), b"secret").unwrap();
        let origin = "http://127.0.0.1:4000";
        let at = |url: &str| attachment_path(origin, &media, url);
        assert_eq!(
            at("http://127.0.0.1:4000/media/purchases/x%20y.pdf"),
            Some(media.join("purchases/x y.pdf"))
        );
        assert_eq!(at("http://127.0.0.1:4001/media/purchases/x%20y.pdf"), None);
        assert_eq!(at("http://evil.example/media/purchases/x%20y.pdf"), None);
        assert_eq!(at("http://127.0.0.1:4000/media/../x"), None);
        assert_eq!(at("http://127.0.0.1:4000/media/%2e%2e/x"), None);
        assert_eq!(
            at("http://127.0.0.1:4000/media/purchases/missing.pdf"),
            None
        );
        assert_eq!(at("http://127.0.0.1:4000/media/purchases"), None);
        assert_eq!(at("http://127.0.0.1:4000/api/purchases/1/"), None);
        assert_eq!(at("not a url"), None);
    }

    #[test]
    fn market_links_open_only_on_the_markets_own_https_origins() {
        let open = |url: &str| market_link(url).map(|u| u.to_string());
        for url in [
            "https://www.cardtrader.com/en/profile/manage_api_token",
            "https://www.cardtrader.com/",
            "https://www.cardmarket.com/en/Magic/Products/Singles/x",
        ] {
            assert_eq!(open(url).as_deref(), Some(url), "{url}");
        }
        for url in [
            "http://www.cardtrader.com/",
            "https://cardtrader.com/",
            "https://api.cardtrader.com/api/v2/info",
            "https://www.cardtrader.com:8443/",
            "https://www.cardtrader.com.evil.example/",
            "https://user:pw@www.cardmarket.com/",
            "https://evil.example/?www.cardmarket.com",
            "http://127.0.0.1:4000/media/x.pdf",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "not a url",
            "",
        ] {
            assert_eq!(open(url), None, "{url}");
        }
    }

    #[test]
    fn camera_is_allowed_only_to_the_app_origin() {
        use PermissionResponse::{Allow, Deny};
        let origin = "http://127.0.0.1:4000";
        let ask = |page: &str| media_permission(origin, page, PermissionKind::Camera);
        assert!(matches!(ask("http://127.0.0.1:4000/scan"), Allow));
        assert!(matches!(
            ask("http://127.0.0.1:4000/launch?ticket=x"),
            Allow
        ));
        assert!(matches!(ask("http://127.0.0.1:4001/scan"), Deny));
        assert!(matches!(ask("https://evil.example/"), Deny));
        assert!(matches!(ask("not a url"), Deny));
        assert!(matches!(ask(""), Deny));
        assert!(matches!(
            media_permission("bad", "http://127.0.0.1:4000/", PermissionKind::Camera),
            Deny
        ));
    }

    #[test]
    fn microphone_and_screen_are_denied() {
        use PermissionResponse::Deny;
        let origin = "http://127.0.0.1:4000";
        for kind in [
            PermissionKind::Microphone,
            PermissionKind::DisplayCapture,
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::Other,
        ] {
            assert!(matches!(
                media_permission(origin, "http://127.0.0.1:4000/scan", kind),
                Deny
            ));
        }
    }

    #[test]
    fn closing_asks_only_while_a_sync_or_a_shipment_runs() {
        use SyncState::*;
        let idle = ShipState::Idle;
        assert!(close_needs_confirmation(Running, Idle, idle));
        assert!(close_needs_confirmation(Done, Running, idle));
        assert!(close_needs_confirmation(Running, Running, idle));
        assert!(close_needs_confirmation(Idle, Idle, ShipState::Running));
        assert!(!close_needs_confirmation(Idle, Idle, idle));
        assert!(!close_needs_confirmation(Done, Failed, ShipState::Done));
        assert!(!close_needs_confirmation(Done, Failed, ShipState::Failed));
    }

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
