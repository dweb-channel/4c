//! A terminal member goes on with its conversation at every start except New Session.
//!
//! Managed runtimes keep a receipt of their conversation (`runtime_session`). A member that
//! runs on CCCC's own terminal has none: Claude and Antigravity name their conversation to a
//! status line command that CCCC sets for the launch. When the saved one cannot be opened, the
//! member starts a new one and the user is told.

use super::runtime_mcp;
use super::usage_limits::claude_statusline::shell_quote;
use cccc_contracts::{Actor, ActorRuntime, utc_now};
use cccc_core::fallback_primaries::StashedClaudeSession;
use cccc_core::terminal_conversation::{self, Record, Replaced};
use cccc_core::{GroupDoc, HomeLayout, claude_pty_session};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// What a launch changed, to be settled once it is known whether the member runs.
#[derive(Default)]
pub(super) struct Launch {
    previous: Option<Record>,
    replaced: Option<&'static str>,
}

fn enabled() -> bool {
    super::runtime_session::resume_enabled()
}

/// The conversation a Claude member had in its own terminal.
pub(super) fn claude(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Option<StashedClaudeSession> {
    if !enabled() {
        return None;
    }
    let saved = claude_pty_session::read(home, &group.group_id, &actor.id)?;
    let generation = cccc_core::actors::generation_identity(actor);
    (saved.actor_generation.is_empty() || saved.actor_generation == generation).then_some(
        StashedClaudeSession {
            session_id: saved.session_id,
            cwd: saved.cwd,
            config_dir: saved.config_dir,
            transcript_path: saved.transcript_path,
        },
    )
}

/// Why the Claude conversation above was left behind. Claude names a conversation before its
/// first message, so one without a transcript held nothing.
pub(super) fn claude_left(
    saved: &StashedClaudeSession,
    command: &[String],
    cwd: &Path,
) -> Option<&'static str> {
    if claude_pty_session::command_selects_session(command)
        || !claude_pty_session::session_file_exists(
            Path::new(&saved.config_dir),
            &saved.session_id,
            saved.transcript_path.as_deref(),
        )
    {
        return None;
    }
    Some(if claude_pty_session::normalize_path(cwd) == saved.cwd {
        "launch_identity"
    } else {
        "workspace"
    })
}

impl Launch {
    pub(super) fn left(&mut self, reason: Option<&'static str>) {
        self.replaced = reason;
    }

    /// Let Antigravity report its conversation and open the saved one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn antigravity(
        &mut self,
        home: &HomeLayout,
        group: &GroupDoc,
        actor: &Actor,
        command: &mut Vec<String>,
        env: &BTreeMap<String, String>,
        cwd: &Path,
        fresh: bool,
    ) {
        if actor.runtime != ActorRuntime::Antigravity
            || !command
                .first()
                .is_some_and(|program| runtime_mcp::is_direct_cli_for(program, "agy", cfg!(windows)))
            // A subcommand has no conversation of its own.
            || command.get(1).is_some_and(|arg| !arg.starts_with('-'))
        {
            return;
        }
        self.previous = terminal_conversation::read(home, &group.group_id, &actor.id);
        let mut conversation = "";
        if !fresh
            && enabled()
            && !selects_conversation(command)
            && let Some(saved) = &self.previous
            && !saved.conversation_id.is_empty()
        {
            if saved.cwd != claude_pty_session::normalize_path(cwd) {
                self.replaced = Some("workspace");
            } else if !cccc_runtime::antigravity_conversation_exists(
                cwd,
                env,
                &saved.conversation_id,
            ) {
                self.replaced = Some("conversation_missing");
            } else {
                conversation = &saved.conversation_id;
                let end = runtime_mcp::options_end(command);
                command.splice(
                    end..end,
                    ["--conversation".to_owned(), conversation.to_owned()],
                );
            }
        }
        let launch = uuid::Uuid::new_v4().simple().to_string();
        report_conversation(command, env, cwd, &launch);
        if let Err(error) = terminal_conversation::begin(
            home,
            &group.group_id,
            &actor.id,
            &launch,
            conversation,
            cwd,
        ) {
            tracing::warn!(%error, group_id = %group.group_id, actor_id = %actor.id,
                "the member's conversation is not recorded; its next start opens a new one");
        }
    }

    /// The member did not start: what was saved still applies.
    pub(super) fn failed(self, home: &HomeLayout) {
        if let Some(previous) = self.previous
            && let Err(error) = terminal_conversation::save(home, &previous)
        {
            tracing::warn!(%error, "could not keep the record of a terminal conversation");
        }
    }

    /// Keep or clear the note in the member's listing, and tell the user about a new one.
    pub(super) fn started(self, home: &HomeLayout, group: &GroupDoc, actor: &Actor) {
        let note = self.replaced.map(|reason| Replaced {
            at: utc_now(),
            reasons: vec![reason.into()],
        });
        let id = &group.group_id;
        if let Err(error) = terminal_conversation::set_replaced(home, id, &actor.id, note.as_ref())
        {
            tracing::warn!(%error, group_id = %id, actor_id = %actor.id,
                "could not note that a saved conversation was not resumed");
        }
        if let Some(note) = note {
            super::runtime_session::announce(home, id, &actor.id, &json!(note));
        }
    }
}

/// After a member started: a conversation under another runtime is over for it. A switch back
/// begins a new one with a handoff.
pub(super) fn forget_others(home: &HomeLayout, group_id: &str, actor: &Actor, terminal: bool) {
    let mut done = Vec::new();
    if !(terminal && actor.runtime == ActorRuntime::Claude) {
        done.push(claude_pty_session::remove(home, group_id, &actor.id));
    }
    if !(terminal && actor.runtime == ActorRuntime::Antigravity) {
        done.push(terminal_conversation::remove(home, group_id, &actor.id));
    }
    if !terminal {
        done.push(terminal_conversation::set_replaced(
            home, group_id, &actor.id, None,
        ));
    }
    for error in done.into_iter().filter_map(Result::err) {
        tracing::warn!(%error, %group_id, actor_id = %actor.id, "could not drop an ended terminal conversation");
    }
}

/// Whether the member has a conversation that belongs to the folder it ran in.
pub(super) fn saved(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> bool {
    if super::local_headless::supports(actor) {
        return false;
    }
    match actor.runtime {
        ActorRuntime::Antigravity => terminal_conversation::read(home, &group.group_id, &actor.id)
            .is_some_and(|record| !record.conversation_id.is_empty()),
        ActorRuntime::Claude => claude(home, group, actor).is_some_and(|saved| {
            claude_pty_session::session_file_exists(
                Path::new(&saved.config_dir),
                &saved.session_id,
                saved.transcript_path.as_deref(),
            )
        }),
        _ => false,
    }
}

/// The command already says which conversation to open. Antigravity takes one or two dashes.
fn selects_conversation(command: &[String]) -> bool {
    command[1..runtime_mcp::options_end(command)]
        .iter()
        .filter(|arg| arg.starts_with('-'))
        .any(|arg| {
            let name = arg.trim_start_matches('-');
            let name = name.split_once('=').map_or(name, |(name, _)| name);
            matches!(name, "conversation" | "resume" | "r" | "continue" | "c")
        })
}

/// Set the status line for this launch only. The user's own keeps showing: CCCC's command runs
/// it on the same input. Settings that cannot be read are left alone.
fn report_conversation(
    command: &mut Vec<String>,
    env: &BTreeMap<String, String>,
    cwd: &Path,
    launch: &str,
) {
    let identity = ["CCCC_CLI", "CCCC_HOME", "CCCC_GROUP_ID", "CCCC_ACTOR_ID"]
        .map(|key| env.get(key).map(|value| value.trim()).unwrap_or_default());
    // Only a POSIX shell is known to take the command below.
    if cfg!(windows) || identity.iter().any(|value| value.is_empty()) {
        return;
    }
    let end = runtime_mcp::options_end(command);
    let existing = (1..end).find_map(|index| {
        let arg = &command[index];
        if arg == "--settings" {
            (index + 1 < end).then(|| (index + 1, command[index + 1].clone()))
        } else {
            arg.strip_prefix("--settings=")
                .map(|value| (index, value.to_owned()))
        }
    });
    let mut settings = match &existing {
        Some((_, value)) => match read_settings(value, cwd) {
            Some(settings) => settings,
            None => return,
        },
        None => Map::new(),
    };
    let own = settings
        .get("statusLine")
        .cloned()
        .or_else(|| {
            let home = cccc_runtime::resolve_antigravity_home(cwd, env, false)?;
            let path = home.join(".gemini/antigravity-cli/settings.json");
            read_settings(&path.to_string_lossy(), cwd)?.remove("statusLine")
        })
        .and_then(|line| line.as_object().cloned());
    let [cli, home, group_id, actor_id] = identity;
    let mut words = vec![
        cli,
        "runtime",
        "usage-statusline",
        "--home",
        home,
        "--group",
        group_id,
        "--actor",
        actor_id,
        "--antigravity-launch",
        launch,
    ];
    let mut line = own.unwrap_or_default();
    let forward = line
        .get("command")
        .and_then(Value::as_str)
        .filter(|command| !command.trim().is_empty())
        .map(str::to_owned);
    if let Some(forward) = &forward {
        words.extend(["--forward", forward]);
    } else {
        // Antigravity's own line stays as it is.
        line.insert("stack_with_default".into(), json!(true));
    }
    let words: Vec<_> = words.into_iter().map(shell_quote).collect();
    line.insert("type".into(), json!("command"));
    line.insert("command".into(), json!(words.join(" ")));
    settings.insert("statusLine".into(), Value::Object(line));
    let merged = Value::Object(settings).to_string();
    match existing {
        Some((index, _)) if command[index].starts_with("--settings=") => {
            command[index] = format!("--settings={merged}");
        }
        Some((index, _)) => command[index] = merged,
        None => {
            command.splice(end..end, ["--settings".to_owned(), merged]);
        }
    }
}

/// `--settings` takes a JSON object or the path of one.
fn read_settings(value: &str, cwd: &Path) -> Option<Map<String, Value>> {
    if value.trim_start().starts_with('{') {
        return serde_json::from_str(value).ok();
    }
    serde_json::from_slice(&std::fs::read(cwd.join(value)).ok()?).ok()
}

#[cfg(test)]
#[path = "terminal_resume_tests.rs"]
mod tests;
