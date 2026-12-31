//! The user's CardTrader API token: one file in the data dir, mode 0600, replaced atomically. The app's API never
//! returns it.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::{Error, Result};

pub const TOKEN_FILE: &str = "cardtrader-token";

/// The error of a CardTrader sync or ship without a token: the user adds it in the Settings.
pub const CT_TOKEN_MISSING: &str = "CardTrader API token not set: add it in Settings.";

/// The saved token, trimmed; a missing or empty file is no token.
pub fn load(data_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(data_dir.join(TOKEN_FILE)).ok()?;
    let token = text.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

fn io_error(e: io::Error) -> Error {
    Error::Source(format!("could not write the CardTrader token file: {e}"))
}

/// Saves the token (mode 0600): a temporary file next to it, then a rename.
pub fn save(data_dir: &Path, token: &str) -> Result<()> {
    let path = data_dir.join(TOKEN_FILE);
    let tmp = data_dir.join(format!("{TOKEN_FILE}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(token.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(io_error)
}

/// Removes the token; none saved is fine.
pub fn clear(data_dir: &Path) -> Result<()> {
    match fs::remove_file(data_dir.join(TOKEN_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}
