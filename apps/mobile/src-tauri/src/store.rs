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
    use std::path::PathBuf;

    use tauri::{AppHandle, Manager};

    fn path(app: &AppHandle) -> Result<PathBuf, String> {
        Ok(app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?
            .join(super::file::FILE_NAME))
    }

    pub fn load(app: &AppHandle) -> Result<Option<String>, String> {
        super::file::load(&path(app)?)
    }

    pub fn save(app: &AppHandle, record: &str) -> Result<(), String> {
        super::file::save(&path(app)?, record)
    }

    pub fn clear(app: &AppHandle) -> Result<(), String> {
        super::file::clear(&path(app)?)
    }
}

/// The file backend, compiled (and tested) on every host even though only
/// non-Apple targets store pairings this way.
#[cfg_attr(any(target_os = "ios", target_os = "macos"), allow(dead_code))]
mod file {
    use std::io::{Read, Write};
    use std::path::Path;

    pub const FILE_NAME: &str = "pairing.json";
    /// Records are tiny; anything bigger is not ours and is refused before
    /// it is read (the core decoder enforces the same bound on content).
    const MAX_RECORD_BYTES: u64 = 4 * 1024;

    pub fn load(path: &Path) -> Result<Option<String>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A FIFO planted at the path must not block startup.
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err("stored pairing is not a regular file".to_owned());
        }
        if metadata.len() > MAX_RECORD_BYTES {
            return Err("stored pairing is too large".to_owned());
        }
        let mut record = String::new();
        file.take(MAX_RECORD_BYTES + 1)
            .read_to_string(&mut record)
            .map_err(|error| error.to_string())?;
        if record.len() as u64 > MAX_RECORD_BYTES {
            return Err("stored pairing is too large".to_owned());
        }
        Ok(Some(record))
    }

    pub fn save(path: &Path, record: &str) -> Result<(), String> {
        let dir = path.parent().ok_or("app data directory is unavailable")?;
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        // Write a private temp file, then rename over the record, so a
        // crash mid-write never leaves a truncated record behind.
        let temp = dir.join(format!("{FILE_NAME}.tmp"));
        // `mode` applies only when the file is created, so a leftover temp
        // file (from a crash) is removed first and the new one is created
        // exclusively with 0600.
        match std::fs::remove_file(&temp) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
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
        std::fs::rename(&temp, path).map_err(|error| error.to_string())
    }

    pub fn clear(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn scratch(name: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!(
                "cccc-mobile-store-{name}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            dir
        }

        #[test]
        fn save_load_clear_round_trip() {
            let dir = scratch("round-trip");
            let path = dir.join(FILE_NAME);
            assert_eq!(load(&path), Ok(None));
            save(&path, "{\"format\":1}").expect("save");
            assert_eq!(
                load(&path).expect("load").as_deref(),
                Some("{\"format\":1}")
            );
            save(&path, "second").expect("overwrite");
            assert_eq!(load(&path).expect("load").as_deref(), Some("second"));
            clear(&path).expect("clear");
            clear(&path).expect("clear twice");
            assert_eq!(load(&path), Ok(None));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[cfg(unix)]
        #[test]
        fn record_is_private_even_over_a_leftover_temp_file() {
            use std::os::unix::fs::PermissionsExt;
            let dir = scratch("private");
            std::fs::create_dir_all(&dir).expect("mkdir");
            let temp = dir.join(format!("{FILE_NAME}.tmp"));
            std::fs::write(&temp, "stale").expect("stale temp");
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o644)).expect("chmod");
            let path = dir.join(FILE_NAME);
            save(&path, "record").expect("save");
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[cfg(unix)]
        #[test]
        fn oversized_and_non_regular_records_are_refused() {
            let dir = scratch("refused");
            std::fs::create_dir_all(&dir).expect("mkdir");
            let big = dir.join("big.json");
            std::fs::write(&big, vec![b'x'; 8 * 1024]).expect("big");
            assert!(load(&big).is_err());
            assert!(load(&dir).is_err());
            let fifo = dir.join("fifo.json");
            let made = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .is_ok_and(|status| status.success());
            assert!(made, "mkfifo");
            // Must return promptly instead of blocking on the FIFO.
            assert!(load(&fifo).is_err());
            let _ = std::fs::remove_dir_all(&dir);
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
