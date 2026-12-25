//! A managed Claude member reports its subscription limits through a status
//! line command. CCCC sets that command only in the session's own launch
//! settings (the `--settings` file CCCC writes for the member); the user's
//! Claude settings files are read, never written. A status line the user
//! already configured keeps showing: CCCC's command runs it on the same input.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const SUBCOMMAND: [&str; 2] = ["runtime", "usage-statusline"];
const STOP_FAILURE_SUBCOMMAND: [&str; 2] = ["runtime", "claude-stop-failure"];

/// Add the recording status line to a member's launch settings. Does nothing
/// unless the launch names the CCCC CLI, home, Group and Actor.
pub(crate) fn install(
    settings: &mut Map<String, Value>,
    environment: &BTreeMap<String, String>,
    cwd: &Path,
    config_dir: &Path,
) {
    let identity = ["CCCC_CLI", "CCCC_HOME", "CCCC_GROUP_ID", "CCCC_ACTOR_ID"]
        .map(|key| environment.get(key).map(String::as_str).unwrap_or_default());
    let [cli, home, group_id, actor_id] = identity;
    if identity.iter().any(|value| value.trim().is_empty()) {
        return;
    }
    let configured = settings
        .get("statusLine")
        .cloned()
        .filter(|value| user_command(value).is_some())
        .or_else(|| configured_status_line(cwd, config_dir));
    let mut words = vec![
        cli.to_owned(),
        SUBCOMMAND[0].to_owned(),
        SUBCOMMAND[1].to_owned(),
        "--home".into(),
        home.to_owned(),
        "--group".into(),
        group_id.to_owned(),
        "--actor".into(),
        actor_id.to_owned(),
    ];
    if let Some(command) = configured.as_ref().and_then(user_command) {
        words.extend(["--forward".into(), command.to_owned()]);
    }
    let command = words
        .iter()
        .map(|word| shell_quote(word))
        .collect::<Vec<_>>()
        .join(" ");
    // Keep the user's own options, such as padding.
    let mut line = configured
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    line.insert("type".into(), json!("command"));
    line.insert("command".into(), json!(command));
    settings.insert("statusLine".into(), Value::Object(line));
    install_stop_failure_hook(settings, cli, home, group_id, actor_id);
}

/// Appends a non-blocking `StopFailure` hook for `rate_limit|billing_error`
/// into launch-only settings while preserving any hooks already configured.
fn install_stop_failure_hook(
    settings: &mut Map<String, Value>,
    cli: &str,
    home: &str,
    group_id: &str,
    actor_id: &str,
) {
    let command = [
        cli,
        STOP_FAILURE_SUBCOMMAND[0],
        STOP_FAILURE_SUBCOMMAND[1],
        "--home",
        home,
        "--group",
        group_id,
        "--actor",
        actor_id,
    ]
    .iter()
    .map(|word| shell_quote(word))
    .collect::<Vec<_>>()
    .join(" ");
    let entry = json!({
        "matcher": "rate_limit|billing_error",
        "hooks": [{
            "type": "command",
            "command": command,
            "timeout": 5
        }]
    });
    let hooks_val = settings
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks_obj) = hooks_val.as_object_mut() else {
        return;
    };
    let list_val = hooks_obj
        .entry("StopFailure")
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(list) = list_val.as_array_mut() else {
        return;
    };
    // Match the subcommand name itself because `shell_quote` wraps each word in single quotes.
    let needle = STOP_FAILURE_SUBCOMMAND[1];
    let already_present = list.iter().any(|item| {
        item.get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|hooks| {
                hooks.iter().any(|hook| {
                    hook.get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|cmd| cmd.contains(needle))
                })
            })
    });
    if !already_present {
        list.push(entry);
    }
}

/// Give a terminal Claude member the recording status line, in launch-only
/// settings as for a managed member. A `--settings` the command already names
/// is merged into one value, so the user's own launch settings still apply. A
/// launch whose settings cannot be read is left exactly as configured, without
/// usage reports, rather than failing to start.
pub(crate) fn inject_terminal_settings(
    command: &mut Vec<String>,
    environment: &BTreeMap<String, String>,
    cwd: &Path,
) {
    let Ok(config_dir) = crate::ops::codex_voice_analyst::claude_config_dir(environment) else {
        return;
    };
    let end = command
        .iter()
        .skip(1)
        .position(|arg| arg == "--")
        .map_or(command.len(), |offset| offset + 1);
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
        Some((_, value)) => {
            match crate::ops::codex_voice_analyst::load_claude_settings(value, cwd) {
                Ok(settings) => settings,
                Err(_) => return,
            }
        }
        None => Map::new(),
    };
    install(&mut settings, environment, cwd, &config_dir);
    if !settings.contains_key("statusLine") {
        return;
    }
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

/// The user's status line, by Claude's precedence: local project, project,
/// then user settings.
fn configured_status_line(cwd: &Path, config_dir: &Path) -> Option<Value> {
    [
        cwd.join(".claude").join("settings.local.json"),
        cwd.join(".claude").join("settings.json"),
        config_dir.join("settings.json"),
    ]
    .iter()
    .filter_map(|path| std::fs::read(path).ok())
    .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    .filter_map(|settings| settings.get("statusLine").cloned())
    .find(|value| user_command(value).is_some())
}

fn user_command(value: &Value) -> Option<&str> {
    if value.get("type").and_then(Value::as_str) != Some("command") {
        return None;
    }
    value
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|command| !command.is_empty() && !command.contains(&SUBCOMMAND.join(" ")))
}

/// Claude runs status line commands through a POSIX shell, on Windows too.
pub(crate) fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}
