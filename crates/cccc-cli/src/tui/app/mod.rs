//! What the interface shows and how input changes it. This is plain state with
//! no terminal or channels, so screens and key rules are testable directly.

use super::groups::{
    ActionProgress, GroupAction, GroupCommand, GroupList, GroupStatus, GroupSummary, MemberList,
    Outcome,
};
use super::pending::{
    self, Command as ReplyCommand, Count as ReplyCount, Outcome as ReplyOutcome,
    Status as ReplyStatus,
};
use super::refresh::Want;
use super::sessions::SessionList;
use super::setup::{InstallState, RUNTIMES, SetupCommand, SetupProgress, pickable};
use super::tasks::{Request as TaskRequest, Selection as TaskSelection, Snapshot as TaskSnapshot};
use super::text;
use super::update::{UpdateCommand, UpdateProgress};
use crate::commands::sessions::setup::SetupInspection;
use crate::host_state::{HostIntent, HostPhase, HostState, UpdateResult, WebState};
use cccc_contracts::local_session::{LocalSessionRuntime, LocalSessionSource};
use cccc_contracts::reply_question::{Answer, MAX_ANSWER_CHARS};
use cccc_core::HomeLayout;
use cccc_web::{LocalBuild, UpdateCheckScope, UpdateMode, UpdateRequest, UpdateSource};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Completion candidates, in the order the command line lists them.
pub(super) const COMMANDS: [(&str, &str); 7] = [
    ("/groups", "Open the selected group: tasks, start, stop"),
    ("/sessions", "Browse native sessions and their details"),
    ("/setup", "Connect Codex, Claude Code, Pi or OpenCode"),
    ("/update", "Check for a newer CCCC and update to it"),
    ("/restart", "Restart CCCC using the program on disk"),
    ("/help", "Commands and keyboard shortcuts"),
    ("/quit", "Stop services started here and exit"),
];
const INPUT_LIMIT: usize = 200;

/// Facts fixed for the life of the interface.
#[derive(Clone, Debug)]
pub(super) struct Context {
    pub(super) version: &'static str,
    /// CCCC_HOME as shown on screen.
    pub(super) home: String,
    pub(super) user_home: Option<PathBuf>,
    /// False when NO_COLOR asks for no color.
    pub(super) color: bool,
    pub(super) update: UpdateOffer,
    /// This process can restart using the program at its launch path.
    pub(super) local_restart: bool,
    /// This process offers to keep agents running through a release update.
    pub(super) release_keep: bool,
}

/// What `/update` can do in this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UpdateOffer {
    Unavailable,
    /// Checks, and names the command that updates this installation.
    CheckOnly,
    /// Checks, and carries a confirmed update out in this process.
    InPlace,
}

impl Context {
    pub(super) fn new(
        home: &HomeLayout,
        update: UpdateOffer,
        local_restart: bool,
        release_keep: bool,
    ) -> Self {
        let user_home = std::env::home_dir();
        Self {
            version: crate::PRODUCT_VERSION,
            home: text::home_relative(&home.root().to_string_lossy(), user_home.as_deref()),
            user_home,
            color: std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()),
            update,
            local_restart,
            release_keep,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Screen {
    Main,
    Help,
    Setup,
    Groups,
    Sessions,
    Tasks,
    Pending,
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SetupStep {
    Select,
    Confirm,
    Finish,
}

/// Confirmations default to the harmless choice, including after returning
/// from a later setup step or opening a new group action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ConfirmChoice {
    #[default]
    Cancel,
    Proceed,
}

/// One `/setup` visit, as far as the screen is concerned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SetupFlow {
    pub(super) generation: u64,
    pub(super) step: SetupStep,
    pub(super) confirm_choice: ConfirmChoice,
    pub(super) cursor: usize,
    /// Picked apps, in [`RUNTIMES`] order. Nothing starts picked.
    pub(super) picked: [bool; RUNTIMES.len()],
    /// Sessions already known when the flow started, so the last step can
    /// show only the ones that appeared since. `None` until a list was read.
    pub(super) known: Option<HashSet<String>>,
    pub(super) install_sent: bool,
    /// The confirm and finish steps can be taller than the terminal.
    pub(super) scroll: Scroll,
}

/// A body that can be taller than the screen, moved with the arrow, paging,
/// Home and End keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Scroll {
    /// First body line shown.
    pub(super) top: u16,
    /// How far the body can move, as last drawn; only drawing knows the width
    /// that wrapping, and so the body's height, depend on.
    room: Cell<ScrollRoom>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ScrollRoom {
    pub(super) limit: u16,
    pub(super) page: u16,
}

/// What a confirmed update or restart does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum UpdateChoice {
    #[default]
    Cancel,
    /// Restarts CCCC while keeping agents running.
    KeepAgents,
    /// Restarts CCCC and its agents.
    RestartAgents,
    /// Installs the newer release once it is checked; running agents keep
    /// running.
    ReleaseKeep,
    /// Installs the newer release; running agents restart with it.
    Release,
}

/// One `/update` or `/restart` visit. The confirmation starts on Cancel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UpdateFlow {
    pub(super) generation: u64,
    pub(super) scope: UpdateCheckScope,
    pub(super) choice: UpdateChoice,
    /// Confirmed and sent, so it cannot be confirmed twice.
    pub(super) started: bool,
}

impl SetupFlow {
    fn go(&mut self, step: SetupStep) {
        self.step = step;
        self.confirm_choice = ConfirmChoice::Cancel;
        self.scroll = Scroll::default();
    }
}

impl Scroll {
    /// Fit a body of `lines` rows into `height` rows: the first row to show,
    /// and whether there is anything to scroll to.
    pub(super) fn fit(&self, lines: usize, height: u16) -> (u16, bool) {
        let limit = lines.saturating_sub(usize::from(height));
        let room = ScrollRoom {
            limit: u16::try_from(limit).unwrap_or(u16::MAX),
            page: height.saturating_sub(1),
        };
        self.room.set(room);
        (self.top.min(room.limit), limit > 0)
    }

    // `true` when the key was a scroll key.
    pub(super) fn by(&mut self, code: KeyCode) -> bool {
        let room = self.room.get();
        let page = room.page.max(1);
        self.top = match code {
            KeyCode::Up => self.top.saturating_sub(1),
            KeyCode::Down => self.top.saturating_add(1),
            KeyCode::PageUp => self.top.saturating_sub(page),
            KeyCode::PageDown => self.top.saturating_add(page),
            KeyCode::Home => 0,
            KeyCode::End => room.limit,
            _ => return false,
        }
        .min(room.limit);
        true
    }
}

/// `/groups` state kept between visits. The selection is a group ID, so a
/// list that re-sorts or loses a group never moves it onto another group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct GroupsView {
    pub(super) selected: Option<String>,
    /// The selected entry is a kind, not an index: a refresh cannot turn a
    /// selected stop into a different action when the group's state changes.
    pub(super) choice: GroupChoice,
    /// The action waiting for Enter, fixed to the group and action asked for.
    pub(super) confirm: Option<GroupCommand>,
    pub(super) confirm_choice: ConfirmChoice,
    /// Rows the list had when last drawn, for paging.
    pub(super) page: Cell<u16>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GroupChoice {
    #[default]
    Tasks,
    Start,
    Resume,
    Stop,
    Pending,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PendingView {
    pub(super) group_id: String,
    pub(super) group_name: String,
    pub(super) cursors: Vec<Option<String>>,
    pub(super) selected: Option<String>,
    pub(super) detail: Option<pending::Row>,
    pub(super) cursor: usize,
    pub(super) editing: bool,
    pub(super) scroll: Scroll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ReplySelection {
    Option(String),
    Other,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ReplyDraft {
    pub(super) selection: Option<ReplySelection>,
    pub(super) text: String,
    /// A UTF-8 byte boundary; editing follows the same rules as the command line.
    pub(super) input_cursor: usize,
    pub(super) attempt: Option<ReplyCommand>,
    pub(super) sending: bool,
    pub(super) uncertain: bool,
    pub(super) closed: Option<ReplyStatus>,
    pub(super) confirmed: bool,
    pub(super) error: Option<String>,
}

/// Read-only source browser. Identity survives list sorting and refreshes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SessionsView {
    pub(super) selected: Option<String>,
    pub(super) page: Cell<u16>,
    pub(super) details: bool,
    pub(super) scroll: Scroll,
}

/// A task browser belongs to the Group explicitly opened, even if Groups
/// re-sort while the reader is on a task's notes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TasksView {
    pub(super) group_id: String,
    pub(super) group_name: String,
    pub(super) done: bool,
    pub(super) page: usize,
    pub(super) selected: Option<String>,
    pub(super) details: bool,
    pub(super) scroll: Scroll,
}

impl TasksView {
    pub(super) fn request(&self) -> TaskRequest {
        TaskRequest {
            group_id: self.group_id.clone(),
            selection: if self.details {
                TaskSelection::Detail(self.selected.clone().unwrap_or_default())
            } else {
                TaskSelection::Page {
                    done: self.done,
                    page: self.page,
                }
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    Info(String),
    Error(String),
}

/// What handling an input asks the interface thread to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Host(HostIntent),
    Setup(SetupCommand),
    Group(GroupCommand),
    Reply(Box<ReplyCommand>),
    Update(UpdateCommand),
    /// Repaint every cell, for when something else wrote over the screen.
    Repaint,
}

pub(super) struct App {
    pub(super) context: Context,
    pub(super) host: HostState,
    pub(super) sessions: SessionList,
    pub(super) groups: GroupList,
    /// Members of the group last asked for; shown only while it is selected.
    pub(super) members: MemberList,
    pub(super) action: ActionProgress,
    pub(super) groups_view: GroupsView,
    pub(super) sessions_view: SessionsView,
    pub(super) tasks: TaskSnapshot,
    pub(super) tasks_view: TasksView,
    pub(super) pending_summary: pending::Summary,
    pub(super) pending: pending::Snapshot,
    pub(super) pending_view: PendingView,
    pub(super) reply_drafts: HashMap<(String, String), ReplyDraft>,
    /// Help is taller than the smallest screen.
    pub(super) help: Scroll,
    pub(super) setup: SetupProgress,
    pub(super) flow: Option<SetupFlow>,
    pub(super) update: UpdateProgress,
    pub(super) scheduled_release: Option<cccc_web::ReleaseNotice>,
    pub(super) update_flow: Option<UpdateFlow>,
    pub(super) screen: Screen,
    pub(super) input: String,
    /// UTF-8 byte boundary in input; display uses terminal columns.
    pub(super) input_cursor: usize,
    completion: usize,
    completion_hidden: bool,
    pub(super) notice: Option<Notice>,
    /// Ctrl+C presses passed to the host, which alone decides whether one is
    /// the second press that forces an exit.
    pub(super) interrupts: u32,
    quit_requested: bool,
    generation: u64,
    /// The action sent until its outcome arrives, so a second one cannot
    /// be confirmed in between.
    sent: Option<GroupCommand>,
    serial: u64,
    /// Raised to have the lists read again now.
    nonce: u64,
}

// Both directories navigate by stable identity, with the same paging rules.
fn selection_index(
    code: KeyCode,
    current: Option<usize>,
    count: usize,
    page: usize,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (code, current) {
        (KeyCode::Home, _) => 0,
        (KeyCode::End, _) => count - 1,
        (KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown, None) => 0,
        (KeyCode::Up, Some(index)) => index.saturating_sub(1),
        (KeyCode::Down, Some(index)) => (index + 1).min(count - 1),
        (KeyCode::PageUp, Some(index)) => index.saturating_sub(page),
        (KeyCode::PageDown, Some(index)) => (index + page).min(count - 1),
        _ => return None,
    })
}

/// The nearest option above or below `current` that can be chosen; `current`
/// itself at either end.
fn next_choice(
    options: &[(UpdateChoice, bool)],
    current: UpdateChoice,
    down: bool,
) -> UpdateChoice {
    let index = options
        .iter()
        .position(|(option, _)| *option == current)
        .unwrap_or(0);
    let next = if down {
        options[index + 1..].iter().find(|(_, enabled)| *enabled)
    } else {
        options[..index].iter().rev().find(|(_, enabled)| *enabled)
    };
    next.map_or(current, |(option, _)| *option)
}

fn update_notice(result: &UpdateResult) -> Notice {
    if result.failed {
        Notice::Error(result.message.clone())
    } else {
        Notice::Info(result.message.clone())
    }
}

// `b` is the way back everywhere; Esc also works where the terminal delivers
// it promptly.
fn is_back(code: KeyCode) -> bool {
    matches!(code, KeyCode::Char('b') | KeyCode::Esc)
}

fn source_ids(sessions: &SessionList) -> HashSet<String> {
    sessions
        .sources
        .iter()
        .map(|source| source.source_id.clone())
        .collect()
}

mod flows;
mod input;
mod state;
mod views;

#[cfg(test)]
#[path = "../app_tests.rs"]
mod tests;
