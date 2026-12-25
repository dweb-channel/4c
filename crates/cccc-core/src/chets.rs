//! The user's further Chets. The first Chet, the one behind voice, `@chet`, unattended
//! mode and private IM chats, is not listed here and keeps its own settings and paths.
//!
//! `HomeLayout::for_chet` names one of them. Everything private to a Chet (settings,
//! environment, folder, conversation) follows that scope; Groups and Profiles do not.
use crate::HomeLayout;
use crate::fs::{read_json, with_exclusive_lock, write_json};
use cccc_contracts::AgentRuntimeSettings;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

#[cfg(test)]
#[path = "chets_tests.rs"]
mod tests;

const VERSION: u32 = 1;
pub const MAX_CHETS: usize = 32;
const MAX_NAME_CHARS: usize = 40;
const MAX_ID_BYTES: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chet {
    /// Also the name of its folder. It never changes and is never used twice.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub settings: AgentRuntimeSettings,
    #[serde(default)]
    pub manually_stopped: bool,
    pub created_at: String,
}

#[derive(Serialize, Deserialize)]
struct Registry {
    v: u32,
    chets: Vec<Chet>,
}

fn state_root(home: &HomeLayout) -> PathBuf {
    home.root().join("state").join("chets")
}

fn registry_path(home: &HomeLayout) -> PathBuf {
    state_root(home).join("registry.json")
}

/// Private records of one Chet: its conversation and saved session.
pub(crate) fn state_dir(home: &HomeLayout, id: &str) -> PathBuf {
    state_root(home).join(id)
}

/// The folder the user and the Chet share.
#[must_use]
pub fn folder(home: &HomeLayout, id: &str) -> PathBuf {
    home.root().join("chets").join(id)
}

/// Ids become path components, so nothing else may reach a path.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

fn read(home: &HomeLayout) -> io::Result<Vec<Chet>> {
    let registry: Registry = match read_json(&registry_path(home)) {
        Ok(registry) => registry,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    if registry.v != VERSION || registry.chets.iter().any(|chet| !valid_id(&chet.id)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The list of Chets is not readable by this version",
        ));
    }
    Ok(registry.chets)
}

fn update<T>(
    home: &HomeLayout,
    change: impl FnOnce(&mut Vec<Chet>) -> io::Result<T>,
) -> io::Result<T> {
    let path = registry_path(home);
    std::fs::create_dir_all(state_root(home))?;
    with_exclusive_lock(&state_root(home).join("registry.lock"), || {
        let mut chets = read(home)?;
        let result = change(&mut chets)?;
        write_json(&path, &Registry { v: VERSION, chets })?;
        Ok(result)
    })
}

/// In the order they were created.
pub fn list(home: &HomeLayout) -> io::Result<Vec<Chet>> {
    read(home)
}

pub fn get(home: &HomeLayout, id: &str) -> io::Result<Chet> {
    read(home)?
        .into_iter()
        .find(|chet| chet.id == id)
        .ok_or_else(missing)
}

fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "This Chet does not exist")
}

/// The scoped Chet, or None for the first one. A scope whose Chet was deleted is an error,
/// so a late request never lands on another Chet.
pub fn scoped(home: &HomeLayout) -> io::Result<Option<Chet>> {
    home.chet().map(|id| get(home, id)).transpose()
}

/// What this Chet calls itself.
pub fn name(home: &HomeLayout) -> io::Result<String> {
    Ok(scoped(home)?.map_or_else(|| "Chet".into(), |chet| chet.name))
}

fn clean_name(name: &str, chets: &[Chet], except: Option<&str>) -> io::Result<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidInput, message.to_owned());
    if name.is_empty() {
        return Err(invalid("A name is required"));
    }
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(invalid("The name is too long"));
    }
    let same = |other: &str| other.to_lowercase() == name.to_lowercase();
    if same("Chet")
        || chets
            .iter()
            .any(|chet| Some(chet.id.as_str()) != except && same(&chet.name))
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Another Chet already has this name",
        ));
    }
    Ok(name)
}

/// A readable folder name where the name allows one.
fn new_id(home: &HomeLayout, name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 32 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "chet" } else { slug };
    // A deleted Chet leaves its folder and records behind; a new one must not adopt them.
    let used = |id: &str| {
        folder(home, id).symlink_metadata().is_ok()
            || state_dir(home, id).symlink_metadata().is_ok()
    };
    (1..)
        .map(|n| match n {
            1 => slug.to_owned(),
            n => format!("{slug}-{n}"),
        })
        .find(|id| !used(id) && !matches!(id.as_str(), "con" | "prn" | "aux" | "nul"))
        .expect("an unused folder name exists")
}

/// Create a Chet and its folder. It is not started.
pub fn create(home: &HomeLayout, name: &str, settings: AgentRuntimeSettings) -> io::Result<Chet> {
    let settings = crate::codex_voice_settings::normalize(settings)?;
    update(home, |chets| {
        if chets.len() >= MAX_CHETS {
            return Err(io::Error::new(
                io::ErrorKind::QuotaExceeded,
                "There are too many Chets",
            ));
        }
        let name = clean_name(name, chets, None)?;
        let chet = Chet {
            id: new_id(home, &name),
            name,
            settings,
            manually_stopped: false,
            created_at: cccc_contracts::utc_now(),
        };
        let private = state_dir(home, &chet.id);
        std::fs::create_dir(&private)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700))?;
        }
        crate::chet_home::prepare(&folder(home, &chet.id), &chet.name)?;
        chets.push(chet.clone());
        Ok(chet)
    })
}

pub fn rename(home: &HomeLayout, id: &str, name: &str) -> io::Result<Chet> {
    update(home, |chets| {
        let name = clean_name(name, chets, Some(id))?;
        let chet = chets
            .iter_mut()
            .find(|chet| chet.id == id)
            .ok_or_else(missing)?;
        chet.name = name;
        Ok(chet.clone())
    })
}

/// Take a stopped Chet off the list and drop its private environment,
/// uploaded attachments, and linked Groups. Its folder and conversation stay on disk.
pub fn remove(home: &HomeLayout, id: &str) -> io::Result<()> {
    update(home, |chets| {
        let before = chets.len();
        chets.retain(|chet| chet.id != id);
        if chets.len() == before {
            return Err(missing());
        }
        let scoped = home.for_chet(id);
        crate::codex_voice_settings::replace_private_environment(&scoped, &Default::default())?;
        crate::chet_attachments::remove_all(&scoped)?;
        crate::chet_linked_groups::remove(&scoped)
    })
}

pub(crate) fn save_settings(
    home: &HomeLayout,
    id: &str,
    settings: AgentRuntimeSettings,
) -> io::Result<()> {
    change(home, id, |chet| chet.settings = settings)
}

fn change(home: &HomeLayout, id: &str, change: impl FnOnce(&mut Chet)) -> io::Result<()> {
    update(home, |chets| {
        change(
            chets
                .iter_mut()
                .find(|chet| chet.id == id)
                .ok_or_else(missing)?,
        );
        Ok(())
    })
}

/// Whether the user stopped this Chet and wants it to stay stopped.
pub fn manually_stopped(home: &HomeLayout) -> io::Result<bool> {
    match scoped(home)? {
        Some(chet) => Ok(chet.manually_stopped),
        None => Ok(crate::settings::load(home)?
            .codex_voice
            .chet_manually_stopped),
    }
}

pub fn set_manually_stopped(home: &HomeLayout, stopped: bool) -> io::Result<()> {
    match home.chet() {
        Some(id) => change(home, id, |chet| chet.manually_stopped = stopped),
        None => crate::settings::update(home, |settings| {
            settings.codex_voice.chet_manually_stopped = stopped;
            Ok(())
        }),
    }
}

/// Where Web keeps the receipt that resumes this Chet's session.
#[must_use]
pub fn thread_receipt_path(home: &HomeLayout) -> PathBuf {
    match home.chet() {
        Some(id) => state_dir(home, id).join("session.json"),
        None => home.daemon_dir().join("codex_voice_analyst.json"),
    }
}
