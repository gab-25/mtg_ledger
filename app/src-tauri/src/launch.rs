//! Opening a file or a link with the host's programs (`xdg-open`). From the AppImage the app runs with the
//! environment its runtime set: `LD_LIBRARY_PATH`, `PATH`, `XDG_DATA_DIRS`, `GIO_MODULE_DIR`, `GTK_PATH`… point
//! inside the mounted image (`APPDIR`). A host program inheriting them loads the image's older libraries (the host's
//! `flatpak`, which starts a Flatpak browser, dies on a glib symbol) and nothing opens. So the launched program gets
//! the environment without what points into `APPDIR`.

use std::ffi::OsStr;
use std::process::Command;

/// How the environment `env` changes for a host program: each variable holding a path (or a `:`-separated list of
/// them) under `appdir` loses those entries, and is removed when none is left. Empty outside the AppImage (no
/// `APPDIR`).
pub fn host_env_changes<I, K, V>(env: I) -> Vec<(String, Option<String>)>
where
    I: IntoIterator<Item = (K, V)>,
    K: Into<String>,
    V: Into<String>,
{
    let env: Vec<(String, String)> = env.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
    let Some(appdir) = env
        .iter()
        .find(|(k, _)| k == "APPDIR")
        .map(|(_, v)| v.trim_end_matches('/').to_string())
        .filter(|a| !a.is_empty())
    else {
        return Vec::new();
    };
    let inside = |entry: &str| {
        entry
            .strip_prefix(appdir.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    env.iter()
        .filter(|(_, value)| value.split(':').any(inside))
        .map(|(key, value)| {
            let kept: Vec<&str> = value
                .split(':')
                .filter(|e| !e.is_empty() && !inside(e))
                .collect();
            (key.clone(), (!kept.is_empty()).then(|| kept.join(":")))
        })
        .collect()
}

/// `xdg-open <target>` with the host's environment; an error only when it cannot start.
pub fn xdg_open(target: impl AsRef<OsStr>) -> std::io::Result<()> {
    let mut command = Command::new("xdg-open");
    command.arg(target);
    let env = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    for (key, value) in host_env_changes(env) {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(env: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
        let mut out = host_env_changes(env.iter().copied());
        out.sort();
        out
    }

    #[test]
    fn outside_the_appimage_nothing_changes() {
        assert_eq!(
            changes(&[("PATH", "/usr/bin:/bin"), ("LD_LIBRARY_PATH", "/opt/x/lib")]),
            vec![]
        );
        assert_eq!(changes(&[("APPDIR", ""), ("PATH", "/usr/bin")]), vec![]);
    }

    #[test]
    fn what_points_into_the_appimage_is_dropped() {
        let appdir = "/tmp/.mount_mtg_leBiaecL";
        let got = changes(&[
            ("APPDIR", appdir),
            ("APPIMAGE", "/home/u/AppImages/mtg_ledger.appimage"),
            (
                "LD_LIBRARY_PATH",
                "/tmp/.mount_mtg_leBiaecL/usr/lib/:/tmp/.mount_mtg_leBiaecL/lib64/:",
            ),
            (
                "PATH",
                "/tmp/.mount_mtg_leBiaecL/usr/bin/:/home/u/bin:/usr/bin",
            ),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_mtg_leBiaecL/usr/share/:/usr/share:/var/lib/flatpak/exports/share",
            ),
            (
                "GIO_MODULE_DIR",
                "/tmp/.mount_mtg_leBiaecL//usr/lib/gio/modules",
            ),
            ("GTK_PATH", "/tmp/.mount_mtg_leBiaecL//usr/lib/gtk-3.0"),
            ("HOME", "/home/u"),
            ("OTHER", "/tmp/.mount_mtg_leBiaecLX/usr/lib"),
        ]);
        let none = |k: &str| (k.to_string(), None);
        assert_eq!(
            got,
            vec![
                none("APPDIR"),
                none("GIO_MODULE_DIR"),
                none("GTK_PATH"),
                none("LD_LIBRARY_PATH"),
                ("PATH".to_string(), Some("/home/u/bin:/usr/bin".to_string())),
                (
                    "XDG_DATA_DIRS".to_string(),
                    Some("/usr/share:/var/lib/flatpak/exports/share".to_string())
                ),
            ]
        );
    }
}
