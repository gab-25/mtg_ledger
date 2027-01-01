//! Files the removed Cardmarket engine left in the data dir: the session cookies kept in plain text, the price guide
//! cache and the profiles of the hidden market windows (Cardmarket's, and CardTrader's from before its API). Deleted at
//! startup, best effort: a missing file or a failure is ignored.

use std::fs;
use std::path::Path;

/// The Cardmarket session cookies, relative to the data dir.
const SESSION_FILE: &str = "cardmarket-session.json";
/// The Cardmarket price guide cache, relative to the data dir.
const PRICE_GUIDE_CACHE: &str = "cache/cm-price-guide.json";
/// The webview profiles of the market windows, relative to the data dir.
const WEBVIEW_DIR: &str = "webview";
const PROFILES: [&str; 2] = ["market-cm", "market-ct"];

/// Deletes the Cardmarket leftovers under `data_dir`, and the webview dir once empty.
pub fn remove(data_dir: &Path) {
    let _ = fs::remove_file(data_dir.join(SESSION_FILE));
    let _ = fs::remove_file(data_dir.join(PRICE_GUIDE_CACHE));
    let webview = data_dir.join(WEBVIEW_DIR);
    for profile in PROFILES {
        let _ = fs::remove_dir_all(webview.join(profile));
    }
    // fails, and is left alone, if anything else is in it
    let _ = fs::remove_dir(webview);
}
