//! The Cardmarket session, kept across restarts. Cardmarket keeps the login in session cookies (no expiry), which
//! WebKitGTK drops when the app closes: the app saves them in plain text in its data dir (user decision, no keyring)
//! and puts them back when it opens a Cardmarket window.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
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

/// Saves the cookies (mode 0600), replacing the file atomically (a unique temporary file, then a rename).
pub fn save(path: &Path, cookies: &[SavedCookie]) -> io::Result<()> {
    let json = serde_json::to_vec(cookies).map_err(io::Error::other)?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    tmp.write_all(&json)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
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

/// Cloudflare's own cookies (visitor id, bot score, clearance): never kept, so a profile Cloudflare has flagged does
/// not come back with every restore; Cloudflare sets them again on the next visit.
fn is_cloudflare(name: &str) -> bool {
    name == "_cfuvid" || name == "__cf_bm" || name.starts_with("cf_")
}

/// The cookies worth keeping: Cardmarket's, without an expiry (the ones the webview drops on exit), not Cloudflare's.
///
/// A cookie of the same name and path set both domain-wide and host-only on `www` keeps only the domain-wide one: the
/// host-only `www` copy can only be ours (see `to_cookie`), the server's own is the fresh one. (The cookie crate
/// drops the leading dot, so the domain-wide one reads as the bare `cardmarket.com`.)
pub fn session_cookies(cookies: &[Cookie<'_>]) -> Vec<SavedCookie> {
    let kept: Vec<SavedCookie> = cookies
        .iter()
        .filter(|c| {
            let session = matches!(c.expires(), None | Some(Expiration::Session));
            session
                && c.max_age().is_none()
                && c.domain().is_some_and(is_cardmarket_domain)
                && !is_cloudflare(c.name())
        })
        .map(|c| SavedCookie {
            name: c.name().to_string(),
            value: c.value().to_string(),
            domain: c.domain().unwrap_or_default().to_string(),
            path: c.path().unwrap_or("/").to_string(),
            secure: c.secure().unwrap_or(false),
            http_only: c.http_only().unwrap_or(false),
        })
        .collect();
    let domain_wide = |c: &SavedCookie| c.domain.trim_start_matches('.') == "cardmarket.com";
    let mut out: Vec<SavedCookie> = Vec::new();
    for c in kept {
        match out
            .iter()
            .position(|o| o.name == c.name && o.path == c.path)
        {
            None => out.push(c),
            Some(i) if domain_wide(&c) && !domain_wide(&out[i]) => out[i] = c,
            Some(_) => {}
        }
    }
    out
}

/// The host-only `www` copies to delete from the jar: a restored session cookie (see `to_cookie`) that the server has
/// since replaced with a domain-wide cookie of the same name and path. Left in place both would be sent, the stale one
/// possibly first, and the site would keep reading the old value.
pub fn stale_host_copies(cookies: &[Cookie<'_>]) -> Vec<Cookie<'static>> {
    let session: Vec<&Cookie<'_>> = cookies
        .iter()
        .filter(|c| {
            matches!(c.expires(), None | Some(Expiration::Session)) && c.max_age().is_none()
        })
        .collect();
    let apex = |c: &Cookie<'_>| {
        c.domain()
            .is_some_and(|d| d.trim_start_matches('.') == "cardmarket.com")
    };
    session
        .iter()
        .filter(|c| c.domain() == Some("www.cardmarket.com"))
        .filter(|c| {
            session
                .iter()
                .any(|o| apex(o) && o.name() == c.name() && o.path() == c.path())
        })
        .map(|c| (*c).clone().into_owned())
        .collect()
}

/// Whether the saved cookies should be put into the webview: not when it already holds a Cardmarket session (a
/// login made in this jar is newer than the file, which stays stale until the next save).
pub fn should_restore(jar_session: &[SavedCookie]) -> bool {
    jar_session.is_empty()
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
    fn cloudflare_cookies_are_not_kept() {
        let jar: Vec<Cookie<'static>> = [
            "_cfuvid",
            "__cf_bm",
            "cf_clearance",
            "cf_chl_rc_ni",
            "PHPSESSID",
            "idUser",
        ]
        .iter()
        .map(|name| {
            Cookie::build((name.to_string(), "v"))
                .domain(".cardmarket.com")
                .path("/")
                .build()
        })
        .collect();
        let kept: Vec<String> = session_cookies(&jar).into_iter().map(|c| c.name).collect();
        assert_eq!(kept, ["PHPSESSID", "idUser"]);
    }

    #[test]
    fn duplicate_cookies_keep_the_domain_wide_one() {
        let mk = |domain: &str, value: &str| {
            Cookie::build(("PHPSESSID", value.to_string()))
                .domain(domain.to_string())
                .path("/")
                .build()
        };
        for jar in [
            vec![
                mk("www.cardmarket.com", "stale"),
                mk(".cardmarket.com", "fresh"),
            ],
            vec![
                mk(".cardmarket.com", "fresh"),
                mk("www.cardmarket.com", "stale"),
            ],
        ] {
            let kept = session_cookies(&jar);
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].value, "fresh");
        }
        // Different paths are different cookies.
        let jar = [mk("www.cardmarket.com", "a"), {
            Cookie::build(("PHPSESSID", "b"))
                .domain("www.cardmarket.com")
                .path("/x")
                .build()
        }];
        assert_eq!(session_cookies(&jar).len(), 2);
    }

    #[test]
    fn stale_host_copies_are_the_www_ones_shadowed_by_a_domain_wide_cookie() {
        let mk = |name: &str, domain: &str, path: &str| {
            Cookie::build((name.to_string(), "v"))
                .domain(domain.to_string())
                .path(path.to_string())
                .build()
        };
        let names = |jar: &[Cookie<'_>]| -> Vec<String> {
            stale_host_copies(jar)
                .iter()
                .map(|c| format!("{}@{}", c.name(), c.path().unwrap()))
                .collect()
        };
        // Domain-wide and host-only with the same name and path: delete the host-only one.
        let jar = [
            mk("PHPSESSID", "www.cardmarket.com", "/"),
            mk("PHPSESSID", ".cardmarket.com", "/"),
        ];
        assert_eq!(names(&jar), ["PHPSESSID@/"]);
        assert_eq!(
            stale_host_copies(&jar)[0].domain(),
            Some("www.cardmarket.com")
        );
        // Different path or name: keep.
        let jar = [
            mk("PHPSESSID", "www.cardmarket.com", "/x"),
            mk("PHPSESSID", ".cardmarket.com", "/"),
        ];
        assert!(names(&jar).is_empty());
        let jar = [
            mk("a", "www.cardmarket.com", "/"),
            mk("b", ".cardmarket.com", "/"),
        ];
        assert!(names(&jar).is_empty());
        // Only the host-only copy: keep.
        assert!(names(&[mk("PHPSESSID", "www.cardmarket.com", "/")]).is_empty());
    }

    #[test]
    fn restore_is_skipped_when_the_jar_has_a_session() {
        assert!(should_restore(&[]));
        assert!(!should_restore(&[saved("PHPSESSID")]));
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
