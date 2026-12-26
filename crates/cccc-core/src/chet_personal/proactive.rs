//! What the user allows Chet to do by itself, what it last saw in each Group, and the short
//! reports it leaves for the user. The daemon does the watching.
use super::{load, load_lines, locked, push_line};
use crate::HomeLayout;
use crate::fs::write_secret_json;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use uuid::Uuid;

const SETTINGS: &str = "proactive.json";
const PATROL: &str = "patrol.json";
const BRIEFINGS: &str = "briefings.jsonl";
const KEPT_BRIEFINGS: usize = 100;
pub const INTERVAL_MINUTES: std::ops::RangeInclusive<u32> = 5..=240;
pub const MAX_NUDGES: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Off until the user turns it on.
    pub enabled: bool,
    pub interval_minutes: u32,
    /// Reminders for one task without progress before it goes to the user.
    pub max_nudges: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: 15,
            max_nudges: 2,
        }
    }
}

/// What the last check saw. It decides what is new, and how often it already asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patrol {
    pub checked_at: Option<String>,
    #[serde(default)]
    pub groups: BTreeMap<String, GroupMemory>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GroupMemory {
    pub done: BTreeSet<String>,
    /// Tasks that stopped moving.
    pub stalled: BTreeMap<String, Stalled>,
    /// When old work was last gone through, which happens once a day.
    #[serde(default)]
    pub reviewed_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stalled {
    /// The task's revision; a new one is progress and starts over.
    pub revision: u64,
    pub nudges: u32,
    pub nudged_at: Option<String>,
    pub escalated: bool,
    /// What the user was told. Another reason, or the same one after it went away, is news.
    #[serde(default)]
    pub reason: Option<ItemKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Done,
    /// The member waits for a person, such as a permission prompt.
    WaitingForPerson,
    MemberStopped,
    NoProgress,
    /// Assigned, but the member never began.
    NotStarted,
    /// Under way for the board, but nobody touched it for days.
    LeftBehind,
    /// Finished as far as the members can take it.
    WaitingForUser,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefingItem {
    pub kind: ItemKind,
    pub group_id: String,
    pub group_title: String,
    pub task_id: String,
    pub title: String,
    pub member: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Briefing {
    pub id: Uuid,
    pub created_at: String,
    pub items: Vec<BriefingItem>,
    /// Items left out to keep the report short.
    pub more: usize,
}

pub fn settings(home: &HomeLayout) -> io::Result<Settings> {
    locked(home, "proactive", |root| load(&root.join(SETTINGS)))
}

pub fn save_settings(home: &HomeLayout, next: Settings) -> io::Result<Settings> {
    if !INTERVAL_MINUTES.contains(&next.interval_minutes) || next.max_nudges > MAX_NUDGES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The interval or the number of reminders is out of range",
        ));
    }
    locked(home, "proactive", |root| {
        let current: Settings = load(&root.join(SETTINGS))?;
        if next.enabled && !current.enabled {
            // What happened while it was off is not news.
            write_secret_json(&root.join(PATROL), &Patrol::default())?;
        }
        write_secret_json(&root.join(SETTINGS), &next)?;
        Ok(next)
    })
}

pub fn patrol(home: &HomeLayout) -> io::Result<Patrol> {
    locked(home, "proactive", |root| load(&root.join(PATROL)))
}

/// Keep a check's outcome unless the user turned Chet off meanwhile. Written before anything
/// is sent, so a crash loses a reminder rather than repeating it.
pub fn commit(home: &HomeLayout, patrol: &Patrol, briefing: Option<Briefing>) -> io::Result<bool> {
    locked(home, "proactive", |root| {
        if !load::<Settings>(&root.join(SETTINGS))?.enabled {
            return Ok(false);
        }
        write_secret_json(&root.join(PATROL), patrol)?;
        if let Some(briefing) = briefing {
            push_line(&root.join(BRIEFINGS), briefing, KEPT_BRIEFINGS)?;
        }
        Ok(true)
    })
}

/// Oldest first.
pub fn briefings(home: &HomeLayout) -> io::Result<Vec<Briefing>> {
    locked(home, "proactive", |root| load_lines(&root.join(BRIEFINGS)))
}
