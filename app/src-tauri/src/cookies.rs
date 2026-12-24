//! The Cardmarket session, kept across restarts. Cardmarket keeps the login in session cookies (no expiry), which
//! WebKitGTK drops when the app closes: the app saves them in plain text in its data dir (user decision, no keyring)
//! and puts them back when it opens a Cardmarket window.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tauri::webview::cookie::{Cookie, Expiration};

/// File name inside the data dir.
pub const FILE_NAME: &str = "cardmarket-session.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
}

/// Saves the cookies (mode 0600), replacing the file atomically.
pub fn save(path: &Path, cookies: &[SavedCookie]) -> io::Result<()> {
    let json = serde_json::to_vec(cookies).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    let written = file.write_all(&json).and_then(|_| file.sync_all());
    drop(file);
    written
        .and_then(|_| fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

/// The saved cookies; a missing or unreadable file is no cookies.
pub fn load(path: &Path) -> Vec<SavedCookie> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn is_cardmarket_domain(domain: &str) -> bool {
    let d = domain.trim_start_matches('.').to_ascii_lowercase();
    d == "cardmarket.com" || d.ends_with(".cardmarket.com")
}

/// The cookies worth keeping: Cardmarket's, without an expiry (the ones the webview drops on exit).
pub fn session_cookies(cookies: &[Cookie<'_>]) -> Vec<SavedCookie> {
    cookies
        .iter()
        .filter(|c| {
            let session = matches!(c.expires(), None | Some(Expiration::Session));
            session && c.max_age().is_none() && c.domain().is_some_and(is_cardmarket_domain)
        })
        .map(|c| SavedCookie {
            name: c.name().to_string(),
            value: c.value().to_string(),
            domain: c.domain().unwrap_or_default().to_string(),
            path: c.path().unwrap_or("/").to_string(),
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
        })
        .collect()
}

/// A saved cookie as a webview cookie (still a session cookie).
///
/// The cookie crate (and so Tauri/wry) drops the leading dot of a domain, which would turn a `.cardmarket.com`
/// cookie into a host-only cookie of the bare `cardmarket.com`, never sent to `www.cardmarket.com`, the host the app
/// talks to. Such a cookie is restored as a host-only cookie of `www.cardmarket.com` instead.
pub fn to_cookie(saved: &SavedCookie) -> Cookie<'static> {
    let domain = match saved.domain.trim_start_matches('.') {
        "cardmarket.com" => "www.cardmarket.com".to_string(),
        _ => saved.domain.clone(),
    };
    Cookie::build((saved.name.clone(), saved.value.clone()))
        .domain(domain)
        .path(saved.path.clone())
        .secure(saved.secure)
        .http_only(saved.http_only)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn saved(name: &str) -> SavedCookie {
        SavedCookie {
            name: name.into(),
            value: "v".into(),
            domain: ".cardmarket.com".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
        }
    }

    #[test]
    fn roundtrip_keeps_session_cookies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let cookies = vec![saved("PHPSESSID"), saved("other")];
        save(&path, &cookies).unwrap();
        assert_eq!(load(&path), cookies);
        // Saving again replaces the file and leaves no temporary file behind.
        save(&path, &cookies[..1]).unwrap();
        assert_eq!(load(&path), cookies[..1]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        // The webview cookie keeps what the site needs, and stays a session cookie.
        let c = to_cookie(&cookies[0]);
        assert_eq!(
            (c.name(), c.domain(), c.secure(), c.http_only()),
            (
                "PHPSESSID",
                Some("www.cardmarket.com"),
                Some(true),
                Some(true)
            )
        );
        assert!(c.expires().is_none() && c.max_age().is_none());
        let mut host = saved("h");
        host.domain = "www.cardmarket.com".into();
        assert_eq!(to_cookie(&host).domain(), Some("www.cardmarket.com"));
    }

    #[test]
    fn missing_or_corrupt_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert!(load(&path).is_empty());
        fs::write(&path, b"{not json").unwrap();
        assert!(load(&path).is_empty());
        fs::write(&path, br#"{"name":"not a list"}"#).unwrap();
        assert!(load(&path).is_empty());
    }

    #[test]
    fn file_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        save(&path, &[saved("a")]).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Also when it replaces a file that was more open.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        save(&path, &[saved("b")]).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn only_cardmarket_session_cookies_are_kept() {
        let mk = |name: &str, domain: &str| {
            Cookie::build((name.to_string(), "v")).domain(domain.to_string())
        };
        let cookies = vec![
            mk("keep-dot", ".cardmarket.com").path("/").build(),
            mk("keep-www", "www.cardmarket.com")
                .http_only(true)
                .secure(true)
                .build(),
            mk("explicit-session", "www.cardmarket.com")
                .expires(Expiration::Session)
                .build(),
            mk("persistent", ".cardmarket.com")
                .expires(
                    tauri::webview::cookie::time::OffsetDateTime::now_utc()
                        + tauri::webview::cookie::time::Duration::days(1),
                )
                .build(),
            mk("max-age", ".cardmarket.com")
                .max_age(tauri::webview::cookie::time::Duration::hours(1))
                .build(),
            mk("other-site", ".cardtrader.com").build(),
            mk("lookalike", "evilcardmarket.com").build(),
            Cookie::build(("no-domain", "v")).build(),
        ];
        let names: Vec<_> = session_cookies(&cookies)
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["keep-dot", "keep-www", "explicit-session"]);
        let www = &session_cookies(&cookies)[1];
        assert!(www.http_only && www.secure);
        assert_eq!(www.path, "/");
    }
}
