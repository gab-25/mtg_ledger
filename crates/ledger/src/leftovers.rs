//! Files the removed Cardmarket engine left in the data dir: the session cookies kept in plain text, the price guide
//! cache and the profile of the hidden market window. Deleted at startup, best effort: a missing file or a failure is
//! ignored.

use std::fs;
use std::path::Path;

/// The Cardmarket session cookies, relative to the data dir.
const SESSION_FILE: &str = "cardmarket-session.json";
/// The Cardmarket price guide cache, relative to the data dir.
const PRICE_GUIDE_CACHE: &str = "cache/cm-price-guide.json";
/// The webview profiles of the market windows, relative to the data dir; only Cardmarket's is still there.
const WEBVIEW_DIR: &str = "webview";
const CARDMARKET_PROFILE: &str = "market-cm";

/// Deletes the Cardmarket leftovers under `data_dir`, and the webview dir once empty.
pub fn remove(data_dir: &Path) {
    let _ = fs::remove_file(data_dir.join(SESSION_FILE));
    let _ = fs::remove_file(data_dir.join(PRICE_GUIDE_CACHE));
    let webview = data_dir.join(WEBVIEW_DIR);
    let _ = fs::remove_dir_all(webview.join(CARDMARKET_PROFILE));
    // fails, and is left alone, if anything else is in it
    let _ = fs::remove_dir(webview);
}
