//! The Tauri `MarketDriver`: one webview window per market tab, driven by the Rust backend. The windows load the real
//! market site; the backend `eval`s the page agents (TypeScript, built into `market-agents/dist/`) into them and
//! gets each answer back through the single IPC command a market window may call, `agent_result`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::cookies;
use async_trait::async_trait;
use ledger::sync::driver::{MarketDriver, TabId, TabState};
use ledger::sync::session::site;
use ledger::sync::types::MarketCode;
use ledger::{Error, Result};
use serde_json::{json, Value};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use tokio::time::timeout;

/// How long an agent call may take (a page of the market can be slow; the agents pace themselves).
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a page gets to say whether it is a Cloudflare check: a page that can't be scripted never answers.
const CHALLENGE_TIMEOUT: Duration = Duration::from_secs(5);

const CARDMARKET_AGENT: &str = include_str!("../../../market-agents/dist/cardmarket-agent.js");

// Same markers as the extension's `isChallenge` (background.ts).
const CHALLENGE_MARKERS: &str = "#challenge-running, #challenge-form, #challenge-stage";
const CHALLENGE_SCRIPT: &str = "_cf_chl_opt";

fn short(market: MarketCode) -> &'static str {
    match market {
        MarketCode::Cm => "cm",
        MarketCode::Ct => "ct",
    }
}

/// The window label of the `n`-th tab: `market-cm-3`. Matches the `market-*` capability.
pub fn window_label(market: MarketCode, n: u64) -> String {
    format!("market-{}-{n}", short(market))
}

/// The webview profile of a market: shared by all its windows, separate between markets (cookies, storage).
pub fn webview_data_dir(data_dir: &Path, market: MarketCode) -> PathBuf {
    data_dir
        .join("webview")
        .join(format!("market-{}", short(market)))
}

/// Where the Cardmarket session cookies are kept.
pub fn session_path(data_dir: &Path) -> PathBuf {
    data_dir.join(cookies::FILE_NAME)
}

/// Saves the Cardmarket session cookies of `window`'s webview. Nothing to save (no session cookies, or the webview
/// can't tell) leaves the file as it is: an empty read must not wipe a session that may still be valid.
fn save_session_from(window: &WebviewWindow, data_dir: &Path) {
    let session = match window.cookies() {
        Ok(all) => {
            delete_stale_copies(&all, |c| window.delete_cookie(c));
            cookies::session_cookies(&all)
        }
        Err(e) => {
            eprintln!("mtg-ledger: cannot read the Cardmarket cookies: {e}");
            return;
        }
    };
    if session.is_empty() {
        return;
    }
    if let Err(e) = cookies::save(&session_path(data_dir), &session) {
        eprintln!("mtg-ledger: cannot save the Cardmarket session: {e}");
    }
}

/// Deletes the restored host-only copies the server has replaced with domain-wide cookies.
fn delete_stale_copies(
    all: &[tauri::webview::cookie::Cookie<'_>],
    delete: impl Fn(tauri::webview::cookie::Cookie<'static>) -> tauri::Result<()>,
) {
    for stale in cookies::stale_host_copies(all) {
        if let Err(e) = delete(stale) {
            eprintln!("mtg-ledger: cannot delete a stale Cardmarket cookie: {e}");
        }
    }
}

/// Saves the session from any open Cardmarket window (the app is closing).
pub fn save_open_cardmarket_session(app: &AppHandle, data_dir: &Path) {
    let prefix = format!("market-{}-", short(MarketCode::Cm));
    let windows = app.webview_windows();
    if let Some(window) = windows.values().find(|w| w.label().starts_with(&prefix)) {
        save_session_from(window, data_dir);
    }
}

fn is_blank(url: &tauri::Url) -> bool {
    url.as_str() == "about:blank"
}

fn did_not_answer(market: MarketCode) -> String {
    format!(
        "The {} tab did not answer (was it closed or reloaded?).",
        site(market).name
    )
}

fn not_loaded(market: MarketCode) -> String {
    format!(
        "The MTG Ledger agent is not loaded in the {} tab.",
        site(market).name
    )
}

fn agent_global(market: MarketCode) -> &'static str {
    match market {
        MarketCode::Cm => "__cardledgerAgent",
        // No window, no agent: `no_window` stops CardTrader before anything gets here.
        MarketCode::Ct => "",
    }
}

/// CardTrader goes through its API (`ledger::cardtrader`); only Cardmarket has a market window.
fn no_window(market: MarketCode) -> Result<()> {
    match market {
        MarketCode::Cm => Ok(()),
        MarketCode::Ct => Err(Error::Source(
            "CardTrader does not use a market window.".into(),
        )),
    }
}

/// An unguessable call id (a page frame can't forge an answer to a call it didn't see). Kept under 2^53: it travels
/// through JavaScript numbers.
fn random_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
        & ((1 << 53) - 1)
}

/// An agent's `{ok, value|error}` answer as a result.
fn parse_response(response: &Value) -> Result<Value> {
    if response.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(response.get("value").cloned().unwrap_or(Value::Null));
    }
    let error = response
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("The agent returned an unreadable answer");
    Err(Error::Source(error.to_string()))
}

struct Pending {
    tab: TabId,
    label: String,
    tx: oneshot::Sender<Value>,
}

/// The calls waiting for their window's answer.
#[derive(Default)]
pub struct CallRegistry {
    pending: Mutex<HashMap<u64, Pending>>,
}

impl CallRegistry {
    fn register(&self, tab: TabId, label: &str) -> (u64, oneshot::Receiver<Value>) {
        let (tx, rx) = oneshot::channel();
        let mut pending = self.pending.lock().unwrap();
        let id = loop {
            let id = random_id();
            if !pending.contains_key(&id) {
                break id;
            }
        };
        pending.insert(
            id,
            Pending {
                tab,
                label: label.to_string(),
                tx,
            },
        );
        (id, rx)
    }

    /// Delivers a window's answer; an unknown id, or one of another window, is ignored.
    pub fn resolve(&self, call_id: u64, label: &str, response: Value) -> bool {
        let mut pending = self.pending.lock().unwrap();
        match pending.get(&call_id) {
            Some(p) if p.label == label => {
                let p = pending.remove(&call_id).expect("checked above");
                p.tx.send(response).is_ok()
            }
            _ => false,
        }
    }

    /// The window is gone: its waiting calls end without an answer.
    pub fn fail_tab(&self, tab: TabId) {
        self.pending.lock().unwrap().retain(|_, p| p.tab != tab);
    }

    fn forget(&self, call_id: u64) {
        self.pending.lock().unwrap().remove(&call_id);
    }

    /// Waits for the answer to a registered call: no answer in time, or a window closed meanwhile, is `None`.
    async fn wait(
        &self,
        call_id: u64,
        rx: oneshot::Receiver<Value>,
        limit: Duration,
    ) -> Option<Value> {
        let answer = timeout(limit, rx).await;
        self.forget(call_id);
        answer.ok().and_then(|r| r.ok())
    }
}

/// The only IPC command a market window may call.
#[tauri::command]
pub fn agent_result(
    window: WebviewWindow,
    call_id: u64,
    response: Value,
    registry: tauri::State<'_, Arc<CallRegistry>>,
) {
    registry.resolve(call_id, window.label(), response);
}

struct Tab {
    market: MarketCode,
    label: String,
    loading: Arc<AtomicBool>,
}

pub struct TauriDriver {
    app: AppHandle,
    data_dir: PathBuf,
    registry: Arc<CallRegistry>,
    /// Every tab ever opened (a closed one stays: its market names the error of a call on it).
    tabs: Arc<Mutex<HashMap<TabId, Tab>>>,
    next_tab: AtomicU64,
}

impl TauriDriver {
    pub fn new(app: AppHandle, data_dir: PathBuf, registry: Arc<CallRegistry>) -> Self {
        Self {
            app,
            data_dir,
            registry,
            tabs: Arc::default(),
            next_tab: AtomicU64::new(1),
        }
    }

    fn tab(&self, tab: TabId) -> Option<(MarketCode, String, Arc<AtomicBool>)> {
        let tabs = self.tabs.lock().unwrap();
        tabs.get(&tab)
            .map(|t| (t.market, t.label.clone(), t.loading.clone()))
    }

    /// The tab's window, if it is still open.
    fn window(&self, tab: TabId) -> Option<(MarketCode, WebviewWindow)> {
        let (market, label, _) = self.tab(tab)?;
        self.app.get_webview_window(&label).map(|w| (market, w))
    }

    /// Runs `expr` (an expression giving an agent-style `{ok, value|error}`, possibly a promise) in the page and
    /// waits for the page to send it back. `None`: no window, or no answer.
    async fn run(&self, tab: TabId, expr: &str, limit: Duration) -> Option<Value> {
        let (_, window) = self.window(tab)?;
        let (call_id, rx) = self.registry.register(tab, window.label());
        let script = format!(
            "(async () => {{ let response; try {{ response = await ({expr}); }} \
             catch (e) {{ response = {{ ok: false, error: String((e && e.message) || e) }}; }} \
             try {{ await window.__TAURI_INTERNALS__.invoke('agent_result', {{ callId: {call_id}, response }}); }} \
             catch (e) {{}} }})();"
        );
        if window.eval(script).is_err() {
            self.registry.forget(call_id);
            return None;
        }
        self.registry.wait(call_id, rx, limit).await
    }
}

fn tauri_err(e: tauri::Error) -> Error {
    Error::Source(e.to_string())
}

#[async_trait]
impl MarketDriver for TauriDriver {
    async fn create(&self, market: MarketCode, url: &str) -> Result<TabId> {
        no_window(market)?;
        let n = self.next_tab.fetch_add(1, Ordering::Relaxed);
        let tab = TabId(n);
        let label = window_label(market, n);
        let dir = webview_data_dir(&self.data_dir, market);
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::Source(format!("failed to create {}: {e}", dir.display())))?;
        let target: tauri::Url = url
            .parse()
            .map_err(|e| Error::Source(format!("invalid market url {url}: {e}")))?;
        // Cardmarket opens on a blank page: the saved session cookies go in before the first request to the site.
        let first = if market == MarketCode::Cm {
            "about:blank".parse().expect("valid url")
        } else {
            target.clone()
        };
        let loading = Arc::new(AtomicBool::new(true));
        let on_load = loading.clone();
        let on_load_registry = self.registry.clone();
        let window = WebviewWindowBuilder::new(&self.app, &label, WebviewUrl::External(first))
            .title(format!("{} - MTG Ledger", site(market).name))
            .inner_size(1100.0, 800.0)
            .visible(false)
            .data_directory(dir)
            .on_page_load(move |webview, payload| {
                // The blank page Cardmarket opens on is not the page the callers wait for.
                if is_blank(payload.url()) {
                    return;
                }
                let started = matches!(payload.event(), PageLoadEvent::Started);
                // Record the state first: the cookie cleanup below spins the GTK loop and can run a nested `Started`.
                on_load.store(started, Ordering::SeqCst);
                if started {
                    // A reload or navigation drops the page a call was waiting on: fail it now, not after 120 s.
                    on_load_registry.fail_tab(tab);
                }
                if market == MarketCode::Cm && !started {
                    if let Ok(all) = webview.cookies() {
                        delete_stale_copies(&all, |c| webview.delete_cookie(c));
                    }
                }
            })
            .build()
            .map_err(tauri_err)?;
        self.tabs.lock().unwrap().insert(
            tab,
            Tab {
                market,
                label,
                loading,
            },
        );
        let registry = self.registry.clone();
        let app = self.app.clone();
        let data_dir = self.data_dir.clone();
        let window_label = window.label().to_string();
        window.on_window_event(move |event| match event {
            // The user closes the window: the webview is still alive, so its cookies can be read.
            WindowEvent::CloseRequested { .. } if market == MarketCode::Cm => {
                if let Some(w) = app.get_webview_window(&window_label) {
                    save_session_from(&w, &data_dir);
                }
            }
            WindowEvent::Destroyed => registry.fail_tab(tab),
            _ => {}
        });
        if market == MarketCode::Cm {
            // All Cardmarket windows share one cookie jar: a session it already holds (a login made since the file
            // was written) is newer than the file, so it is kept and saved instead of being overwritten.
            // A read error is not an empty jar: restoring over a possibly fresh login is worse than not restoring.
            let jar = window.cookies().map(|all| cookies::session_cookies(&all));
            let read_ok = jar.is_ok();
            if let Err(e) = &jar {
                eprintln!("mtg-ledger: cannot read the Cardmarket cookies, not restoring the session: {e}");
            }
            let jar = jar.unwrap_or_default();
            if read_ok && cookies::should_restore(&jar) {
                for saved in cookies::load(&session_path(&self.data_dir)) {
                    if let Err(e) = window.set_cookie(cookies::to_cookie(&saved)) {
                        eprintln!("mtg-ledger: cannot restore a Cardmarket cookie: {e}");
                    }
                }
                // `set_cookie` returns before the webview has stored the cookie; a read goes through the same cookie
                // manager, so waiting for one makes sure the cookies are in before the first navigation.
                let _ = window.cookies();
            } else if read_ok && !jar.is_empty() {
                if let Err(e) = cookies::save(&session_path(&self.data_dir), &jar) {
                    eprintln!("mtg-ledger: cannot save the Cardmarket session: {e}");
                }
            }
            if let Some((_, _, loading)) = self.tab(tab) {
                loading.store(true, Ordering::SeqCst);
            }
            window.navigate(target).map_err(tauri_err)?;
        }
        Ok(tab)
    }

    async fn navigate(&self, tab: TabId, url: &str) -> Result<()> {
        let Some((_, window)) = self.window(tab) else {
            return Ok(());
        };
        let url = url
            .parse()
            .map_err(|e| Error::Source(format!("invalid market url {url}: {e}")))?;
        if let Some((_, _, loading)) = self.tab(tab) {
            loading.store(true, Ordering::SeqCst);
        }
        window.navigate(url).map_err(tauri_err)
    }

    async fn get(&self, tab: TabId) -> Result<Option<TabState>> {
        let Some((_, _, loading)) = self.tab(tab) else {
            return Ok(None);
        };
        Ok(self.window(tab).map(|_| TabState {
            loading: loading.load(Ordering::SeqCst),
        }))
    }

    async fn focus(&self, tab: TabId) -> Result<()> {
        let Some((_, window)) = self.window(tab) else {
            return Ok(());
        };
        window.show().map_err(tauri_err)?;
        window.unminimize().map_err(tauri_err)?;
        window.set_focus().map_err(tauri_err)
    }

    async fn remove(&self, tab: TabId) -> Result<()> {
        if let Some((market, window)) = self.window(tab) {
            if market == MarketCode::Cm {
                // After a sync the session is the freshest it will be; once the window is gone the cookies are too.
                save_session_from(&window, &self.data_dir);
            }
            window.destroy().map_err(tauri_err)?;
        }
        self.registry.fail_tab(tab);
        Ok(())
    }

    async fn is_challenge(&self, tab: TabId) -> Result<Option<bool>> {
        let expr = format!(
            "({{ ok: true, value: !!document.querySelector({}) || \
             Array.from(document.scripts).some(s => s.textContent.includes({})) }})",
            json!(CHALLENGE_MARKERS),
            json!(CHALLENGE_SCRIPT)
        );
        Ok(self
            .run(tab, &expr, CHALLENGE_TIMEOUT)
            .await
            .and_then(|r| parse_response(&r).ok())
            .and_then(|v| v.as_bool()))
    }

    async fn inject(&self, tab: TabId, market: MarketCode) -> Result<()> {
        let Some((_, window)) = self.window(tab) else {
            return Ok(());
        };
        no_window(market)?;
        window.eval(CARDMARKET_AGENT).map_err(tauri_err)
    }

    async fn call(&self, tab: TabId, req: Value) -> Result<Value> {
        let market = self.tab(tab).map(|t| t.0).ok_or_else(|| {
            Error::Source("The market tab did not answer (was it closed or reloaded?).".into())
        })?;
        let expr = format!(
            "(window.{g} ? window.{g}.handle({req}) : {{ ok: false, error: {missing} }})",
            g = agent_global(market),
            missing = json!(not_loaded(market)),
        );
        match self.run(tab, &expr, CALL_TIMEOUT).await {
            Some(response) => parse_response(&response),
            None => Err(Error::Source(did_not_answer(market))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAB: TabId = TabId(1);

    #[tokio::test]
    async fn pending_calls_fail_when_window_closes() {
        let registry = Arc::new(CallRegistry::default());
        let (id, rx) = registry.register(TAB, "market-cm-1");
        let (other_id, other_rx) = registry.register(TabId(2), "market-ct-2");
        registry.fail_tab(TAB);
        assert_eq!(registry.wait(id, rx, Duration::from_secs(5)).await, None);
        // The other window's call is still waiting for its answer.
        assert!(registry.resolve(other_id, "market-ct-2", json!({"ok": true})));
        assert_eq!(
            registry
                .wait(other_id, other_rx, Duration::from_secs(5))
                .await,
            Some(json!({"ok": true}))
        );
    }

    #[tokio::test]
    async fn call_times_out() {
        let registry = CallRegistry::default();
        let (id, rx) = registry.register(TAB, "market-cm-1");
        assert_eq!(registry.wait(id, rx, Duration::from_millis(20)).await, None);
        // The timed out call is forgotten: a late answer is ignored.
        assert!(!registry.resolve(id, "market-cm-1", json!({"ok": true})));
        assert_eq!(
            did_not_answer(MarketCode::Cm),
            "The Cardmarket tab did not answer (was it closed or reloaded?)."
        );
    }

    #[tokio::test]
    async fn page_load_fails_pending_calls_of_the_tab() {
        let registry = CallRegistry::default();
        let (id, rx) = registry.register(TAB, "market-cm-1");
        registry.fail_tab(TAB); // what `on_page_load(Started)` does
        assert_eq!(registry.wait(id, rx, Duration::from_secs(5)).await, None);
    }

    #[test]
    fn the_blank_page_is_not_a_page_load() {
        assert!(is_blank(&"about:blank".parse().unwrap()));
        assert!(!is_blank(
            &"https://www.cardmarket.com/en/Magic".parse().unwrap()
        ));
    }

    #[test]
    fn call_ids_are_not_sequential() {
        let registry = CallRegistry::default();
        let ids: Vec<u64> = (0..8)
            .map(|_| registry.register(TAB, "market-cm-1").0)
            .collect();
        assert!(ids.windows(2).any(|w| w[1] != w[0] + 1));
        assert!(ids.iter().all(|id| *id < 1 << 53));
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
    }

    #[test]
    fn unknown_call_id_is_ignored() {
        let registry = CallRegistry::default();
        assert!(!registry.resolve(42, "market-cm-1", json!({"ok": true})));
        let (id, _rx) = registry.register(TAB, "market-cm-1");
        // An answer from another window does not resolve the call.
        assert!(!registry.resolve(id, "market-ct-1", json!({"ok": true})));
        assert!(registry.resolve(id, "market-cm-1", json!({"ok": true})));
    }

    #[test]
    fn market_windows_use_separate_data_dirs() {
        let base = Path::new("/data/mtg-ledger");
        let cm = webview_data_dir(base, MarketCode::Cm);
        assert_eq!(cm, Path::new("/data/mtg-ledger/webview/market-cm"));
        assert_eq!(window_label(MarketCode::Cm, 7), "market-cm-7");
    }

    #[test]
    fn cardtrader_has_no_market_window() {
        assert!(no_window(MarketCode::Cm).is_ok());
        assert_eq!(
            no_window(MarketCode::Ct).unwrap_err().to_string(),
            "CardTrader does not use a market window."
        );
    }

    #[test]
    fn responses_become_values_or_the_agents_error_text() {
        assert_eq!(
            parse_response(&json!({"ok": true, "value": [1]})).unwrap(),
            json!([1])
        );
        let err = parse_response(&json!({"ok": false, "error": "Cardmarket: not logged in"}))
            .unwrap_err();
        assert_eq!(err.to_string(), "Cardmarket: not logged in");
    }

    #[test]
    fn agent_globals_match_the_agents() {
        assert_eq!(agent_global(MarketCode::Cm), "__cardledgerAgent");
        assert_eq!(
            not_loaded(MarketCode::Cm),
            "The MTG Ledger agent is not loaded in the Cardmarket tab."
        );
    }
}
