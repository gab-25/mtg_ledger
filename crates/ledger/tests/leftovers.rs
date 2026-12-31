//! Files the removed Cardmarket engine left in the data dir: deleted at startup, best effort.

use std::fs;

#[test]
fn removes_cardmarket_files() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    // the names the Cardmarket engine used: the session cookies, the price guide cache, the market window profile
    let cookies = data.join("cardmarket-session.json");
    let guide = data.join("cache").join("cm-price-guide.json");
    let profile = data.join("webview").join("market-cm");
    // CardTrader's window profile, from before CardTrader went through its API
    let ct_profile = data.join("webview").join("market-ct");
    fs::write(&cookies, "[]").unwrap();
    fs::create_dir_all(guide.parent().unwrap()).unwrap();
    fs::write(&guide, "{}").unwrap();
    fs::create_dir_all(profile.join("storage")).unwrap();
    fs::write(profile.join("storage").join("cookies.sqlite"), "x").unwrap();
    fs::create_dir_all(&ct_profile).unwrap();
    fs::write(ct_profile.join("cookies.sqlite"), "x").unwrap();
    // what must stay
    fs::write(data.join("ledger.sqlite3"), "db").unwrap();
    fs::write(data.join("cardtrader-token"), "t").unwrap();
    fs::write(data.join("cache").join("scryfall.json"), "{}").unwrap();

    ledger::leftovers::remove(data);

    assert!(!cookies.exists());
    assert!(!guide.exists());
    assert!(!profile.exists());
    assert!(!ct_profile.exists());
    assert!(
        !data.join("webview").exists(),
        "the emptied webview dir goes too"
    );
    assert!(data.join("ledger.sqlite3").is_file());
    assert!(data.join("cardtrader-token").is_file());
    assert!(data.join("cache").join("scryfall.json").is_file());
}

#[test]
fn missing_files_are_fine() {
    let dir = tempfile::tempdir().unwrap();
    ledger::leftovers::remove(dir.path());
    ledger::leftovers::remove(&dir.path().join("missing"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
