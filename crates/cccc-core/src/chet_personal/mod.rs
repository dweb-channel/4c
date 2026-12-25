//! Chet as the user's long-term assistant: the files it lives by (`documents`), and how it
//! follows up on Groups by itself (`proactive`).
//!
//! `SOUL.md`, `MEMORY.md` and `GOALS.md` stay in the folder the user and Chet share. Their
//! change history and everything about follow-up are private records of that Chet.
use crate::{HomeLayout, chets};
use std::io;
use std::path::{Path, PathBuf};

pub mod documents;
pub mod proactive;
pub mod secrets;

fn state_root(home: &HomeLayout) -> PathBuf {
    match home.chet() {
        Some(id) => chets::state_dir(home, id),
        None => home.root().join("state").join("chet"),
    }
    .join("personal")
}

/// Run `operation` as the only reader and writer of this Chet's records.
fn locked<T>(
    home: &HomeLayout,
    name: &str,
    operation: impl FnOnce(&Path) -> io::Result<T>,
) -> io::Result<T> {
    // A deleted Chet's late request must not bring its records back.
    chets::scoped(home)?;
    let root = state_root(home);
    std::fs::create_dir_all(&root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
    }
    crate::fs::with_exclusive_lock(&root.join(format!("{name}.lock")), || operation(&root))
}

/// The value in a private JSON record, or its default while there is none.
fn load<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match crate::fs::read_json(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        value => value,
    }
}

/// Every readable line of a private JSONL record, oldest first.
fn load_lines<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<Vec<T>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Add a line, keeping only the newest `keep`.
fn push_line<T>(path: &Path, item: T, keep: usize) -> io::Result<()>
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let mut items = load_lines::<T>(path)?;
    items.push(item);
    let mut text = String::new();
    for item in &items[items.len().saturating_sub(keep)..] {
        text.push_str(&serde_json::to_string(item).map_err(io::Error::other)?);
        text.push('\n');
    }
    // The replacement starts out readable by its owner only.
    crate::fs::atomic_write(path, text.as_bytes())
}
