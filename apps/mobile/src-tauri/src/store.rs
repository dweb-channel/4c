//! Platform storage for the pairing record (see
//! `cccc_client_core::stored`). The record holds the bearer token, so it
//! lives in the OS secret store where one exists and never reaches the
//! webview.
//!
//! - iOS / macOS: the Keychain, via `keyring`'s Apple-native backend.
//! - Android and other hosts: a `0600` file in the app's private data
//!   directory. On Android that directory is sandboxed per app but not
//!   encrypted with a Keystore key; moving it under the Android Keystore
//!   is a tracked follow-up (see apps/mobile/README.md).

use tauri::AppHandle;

#[cfg(any(target_os = "ios", target_os = "macos"))]
mod imp {
    use tauri::AppHandle;

    const SERVICE: &str = "ai.dweb.fourc.mobile";
    const ACCOUNT: &str = "pairing";

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|error| error.to_string())
    }

    pub fn load(_app: &AppHandle) -> Result<Option<String>, String> {
        match entry()?.get_password() {
            Ok(record) => Ok(Some(record)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save(_app: &AppHandle, record: &str) -> Result<(), String> {
        entry()?
            .set_password(record)
            .map_err(|error| error.to_string())
    }

    pub fn clear(_app: &AppHandle) -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
mod imp {
    use std::io::Write;
    use std::path::PathBuf;

    use tauri::{AppHandle, Manager};

    const FILE_NAME: &str = "pairing.json";

    fn path(app: &AppHandle) -> Result<PathBuf, String> {
        Ok(app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?
            .join(FILE_NAME))
    }

    pub fn load(app: &AppHandle) -> Result<Option<String>, String> {
        match std::fs::read_to_string(path(app)?) {
            Ok(record) => Ok(Some(record)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn save(app: &AppHandle, record: &str) -> Result<(), String> {
        let path = path(app)?;
        let dir = path.parent().ok_or("app data directory is unavailable")?;
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        // Write a private temp file, then rename over the record, so a
        // crash mid-write never leaves a truncated record behind.
        let temp = dir.join(format!("{FILE_NAME}.tmp"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|error| error.to_string())?;
        file.write_all(record.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|error| error.to_string())?;
        drop(file);
        std::fs::rename(&temp, &path).map_err(|error| error.to_string())
    }

    pub fn clear(app: &AppHandle) -> Result<(), String> {
        match std::fs::remove_file(path(app)?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub fn load(app: &AppHandle) -> Result<Option<String>, String> {
    imp::load(app)
}

pub fn save(app: &AppHandle, record: &str) -> Result<(), String> {
    imp::save(app, record)
}

pub fn clear(app: &AppHandle) -> Result<(), String> {
    imp::clear(app)
}
