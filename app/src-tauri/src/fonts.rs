//! The WebKitGTK the AppImage bundles (Ubuntu 22.04's, the build system's) aborts its web process on a COLRv1 color
//! font (a Skia assertion in `colrv1_configure_skpaint`): a market page with an emoji, drawn with the host's
//! `Noto-COLRv1.ttf` (Fedora's only Noto Color Emoji), crashes blank and the sync fails with "did not load". When
//! running from the AppImage the app hides the COLRv1 fonts from fontconfig; the emoji fall back to another font. The
//! system WebKit of a local build handles them, so it is left alone.

use std::path::{Path, PathBuf};

/// The fontconfig file written in the data dir for the AppImage.
pub const FILE_NAME: &str = "appimage-fonts.conf";

const SYSTEM_CONFIG: &str = "/etc/fonts/fonts.conf";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A fontconfig file that loads `base` (the user's `FONTCONFIG_FILE`, else the system one) and rejects the COLRv1
/// fonts.
pub fn config(base: Option<&str>) -> String {
    let base = base.filter(|b| !b.is_empty()).unwrap_or(SYSTEM_CONFIG);
    format!(
        r#"<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<!-- Written by MTG Ledger for its AppImage: the bundled WebKitGTK crashes on COLRv1 color fonts. -->
<fontconfig>
  <include ignore_missing="yes">{}</include>
  <selectfont><rejectfont><glob>*COLRv1*</glob></rejectfont></selectfont>
</fontconfig>
"#,
        xml_escape(base)
    )
}

/// The `FONTCONFIG_FILE` the app sets: `None` outside the AppImage (no `APPIMAGE`), or when the config can't be
/// written. `current` is the `FONTCONFIG_FILE` already set, kept as the base unless it is this very file.
pub fn appimage_config(
    appimage: Option<&str>,
    current: Option<&str>,
    data_dir: &Path,
) -> Option<PathBuf> {
    appimage.filter(|a| !a.is_empty())?;
    let path = data_dir.join(FILE_NAME);
    let base = current.filter(|c| Path::new(c) != path);
    let written =
        std::fs::create_dir_all(data_dir).and_then(|()| std::fs::write(&path, config(base)));
    match written {
        Ok(()) => Some(path),
        Err(e) => {
            eprintln!("mtg-ledger: cannot write {}: {e}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_loads_the_system_fonts_and_rejects_colrv1() {
        let c = config(None);
        assert!(c.contains(r#"<include ignore_missing="yes">/etc/fonts/fonts.conf</include>"#));
        assert!(c.contains("<rejectfont><glob>*COLRv1*</glob></rejectfont>"));
        assert_eq!(config(Some("")), c);
    }

    #[test]
    fn config_keeps_the_users_fontconfig_file() {
        let c = config(Some("/home/u/my <fonts> & co.conf"));
        assert!(c.contains(
            "<include ignore_missing=\"yes\">/home/u/my &lt;fonts&gt; &amp; co.conf</include>"
        ));
        assert!(!c.contains(SYSTEM_CONFIG));
    }

    #[test]
    fn only_the_appimage_gets_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("mtg-ledger");
        assert_eq!(appimage_config(None, None, &data), None);
        assert_eq!(appimage_config(Some(""), None, &data), None);
        assert!(!data.exists());

        let path = appimage_config(Some("/apps/mtg.AppImage"), None, &data).unwrap();
        assert_eq!(path, data.join(FILE_NAME));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), config(None));
    }

    #[test]
    fn a_previous_run_s_config_is_not_its_own_base() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join(FILE_NAME);
        let own = own.to_str().unwrap();
        let path = appimage_config(Some("/a.AppImage"), Some(own), dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), config(None));

        let path = appimage_config(Some("/a.AppImage"), Some("/u/f.conf"), dir.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            config(Some("/u/f.conf"))
        );
    }
}
