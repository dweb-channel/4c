//! Readiness gate for a Claude PTY restored from fallback with `--resume`.
//!
//! Combines a per-launch passive signal (`CCCC_CLAUDE_RESUME_LAUNCH_ID` written
//! by `cccc runtime usage-statusline`) with positive detection of Claude's
//! bordered empty input box near the bottom of the visible terminal screen.
//! Historical transcript lines above the composer are intentionally ignored so
//! resumed conversations mentioning modal phrases cannot trigger false holds.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Environment variables injected only on a Claude fallback `--resume` launch
/// to gate automatic delivery until Claude enters an input-ready prompt.
pub const CLAUDE_RESUME_LAUNCH_ID_ENV: &str = "CCCC_CLAUDE_RESUME_LAUNCH_ID";
pub const CLAUDE_RESUME_SIGNAL_PATH_ENV: &str = "CCCC_CLAUDE_RESUME_SIGNAL_PATH";

const MAX_SIGNAL_BYTES: u64 = 64 * 1024;
/// Maximum number of non-empty footer/status lines permitted below the bottom
/// divider of Claude's composer (observed in real Claude Code: 0..=3 lines for
/// usage statusline, bypass/mode hint, and transient footer tips).
const MAX_FOOTER_LINES_BELOW_INPUT: usize = 5;

/// A single visible terminal row projected for Claude's `--resume` readiness check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClaudeScreenLine {
    pub(crate) text: String,
    /// True when the row begins with an unstyled/backgroundless prompt glyph
    /// (`❯` or `>`) and every subsequent non-whitespace grapheme (if any) is
    /// rendered with SGR dim (`\x1b[2m`), distinguishing empty prompts and gray
    /// suggestion placeholders from user-typed drafts.
    pub(crate) empty_prompt: bool,
}

/// Extracts the per-launch readiness gate for a Claude fallback `--resume` PTY.
/// Absent for all ordinary Claude starts, restarts, and new sessions.
pub(crate) fn claude_resume_gate(env: &BTreeMap<String, String>) -> Option<(PathBuf, String)> {
    let launch_id = env
        .get(CLAUDE_RESUME_LAUNCH_ID_ENV)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())?;
    let path = env
        .get(CLAUDE_RESUME_SIGNAL_PATH_ENV)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())?;
    Some((path, launch_id.to_owned()))
}

/// True only when the Claude passive session file reports `launch_id` matching
/// this specific PTY launch (written by `cccc runtime usage-statusline`).
pub(crate) fn claude_resume_signal_received(path: &Path, expected_launch_id: &str) -> bool {
    let Some(file) = crate::startup_input::open_regular_small_file(path, MAX_SIGNAL_BYTES) else {
        return false;
    };
    let mut bytes = Vec::new();
    let Ok(read) = file.take(MAX_SIGNAL_BYTES + 1).read_to_end(&mut bytes) else {
        return false;
    };
    if read as u64 > MAX_SIGNAL_BYTES {
        return false;
    }
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|value| {
            value
                .get("launch_id")
                .and_then(serde_json::Value::as_str)
                .map(|actual| actual == expected_launch_id)
        })
        == Some(true)
}

/// Screen-level check paired with the statusLine `launch_id` signal.
///
/// Releases when Claude's bordered empty input box is present near the bottom
/// of the visible screen and no active modal confirmation prompt is rendered in
/// the footer below that input box. Historical transcript rows above the input
/// box are never scanned for modal keywords.
pub(crate) fn claude_resume_screen_ready(lines: &[ClaudeScreenLine]) -> bool {
    let Some(last_non_empty) = lines.iter().rposition(|line| !line.text.trim().is_empty()) else {
        return false;
    };
    let Some(bottom_idx) = (2..=last_non_empty).rev().find(|&bottom| {
        last_non_empty.saturating_sub(bottom) <= MAX_FOOTER_LINES_BELOW_INPUT
            && claude_input_border(&lines[bottom - 2].text)
            && lines[bottom - 1].empty_prompt
            && claude_input_border(&lines[bottom].text)
    }) else {
        return false;
    };

    // Modal action hints (if any overlay sits beneath the composer) appear in
    // the footer below the bottom border, never in old transcript history.
    let footer_compact: String = lines[bottom_idx + 1..=last_non_empty]
        .iter()
        .flat_map(|line| line.text.chars())
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    let has_ci = |text: &str| {
        let needle: String = text
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        footer_compact.contains(&needle)
    };
    ![
        "Resume this conversation",
        "Resume from summary",
        "Start a new conversation",
        "Trust this folder",
        "Trust this workspace",
        "Yes, I trust this folder",
        "enter to confirm",
        "Enter to select",
        "esc to cancel",
    ]
    .into_iter()
    .any(has_ci)
}

/// Recognizes Claude's top/bottom composer divider lines, including plain
/// horizontal rules and dividers carrying a session name or status label
/// (e.g. `────────... demo-session-tag ─`).
fn claude_input_border(line: &str) -> bool {
    let line = line.trim();
    let is_rule = |ch: char| matches!(ch, '─' | '━');
    if !(line.starts_with(is_rule) && line.ends_with(is_rule)) {
        return false;
    }
    let mut run = 0usize;
    let mut max_run = 0usize;
    for ch in line.chars() {
        if is_rule(ch) {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    max_run >= 8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal_snapshot::TerminalStateMirror;

    fn ready_from_ansi(ansi: &str) -> bool {
        let mut mirror = TerminalStateMirror::new(120, 40);
        mirror.process(ansi.as_bytes());
        let lines = mirror
            .claude_resume_screen_lines()
            .expect("terminal mirror must produce lines");
        claude_resume_screen_ready(&lines)
    }

    #[test]
    fn claude_resume_screen_allows_resumed_history_containing_modal_phrases() {
        let top_renamed = format!("{} demo-session-tag ─", "─".repeat(90));
        let bottom = "─".repeat(110);
        // Resumed conversation history mentions all modal phrases right above
        // the composer, including historical user prompt lines with gray bg.
        let screen = format!(
            "\x1b[2J\x1b[H\
            \x1b[48;2;50;50;50;38;2;168;168;168m❯ \x1b[38;2;255;255;255mFix Trust this folder and Resume this conversation? dialogs\x1b[m\r\n\
            ⏺ Checked Start a new conversation, Resume from summary, and esc to cancel.\r\n\
            \x1b[36;1H\x1b[38;2;136;136;136m{top_renamed}\r\n\
            \x1b[m❯\u{a0}\r\n\
            \x1b[0;38;2;136;136;136m{bottom}\r\n\
            \x1b[m  5h 3% · 7d 56%\r\n\
            \x1b[m  ⏵⏵ bypass permissions on (shift+tab to cycle) · ← for agents"
        );
        assert!(ready_from_ansi(&screen));
    }

    #[test]
    fn claude_resume_screen_accepts_labeled_borders_and_dim_suggestions_but_rejects_drafts() {
        let plain_rule = "─".repeat(80);
        let renamed_top = format!("{} my-feature-branch ─", "─".repeat(58));
        let centered_top = format!("{} session-label {}", "─".repeat(20), "─".repeat(20));
        let labeled_bottom = format!("{} ctx 12% ──", "─".repeat(60));

        // Plain empty prompt with NBSP, real dim Try suggestion, arbitrary dim suggestion,
        // and labeled top/bottom borders must all be recognized as ready.
        for (label, ansi) in [
            (
                "empty nbsp prompt",
                format!("{plain_rule}\r\n\x1b[m❯\u{a0}\r\n{plain_rule}\r\n"),
            ),
            (
                "real dim Try suggestion",
                format!(
                    "{plain_rule}\r\n\x1b[m❯\u{a0}\x1b[2mTry \"create a util logging.py that…\"\x1b[m\r\n{plain_rule}\r\n"
                ),
            ),
            (
                "arbitrary dim suggestion with renamed top border",
                format!(
                    "{renamed_top}\r\n\x1b[m❯\u{a0}\x1b[2mRun the unit tests next\x1b[m\r\n{plain_rule}\r\n"
                ),
            ),
            (
                "centered top tag and labeled bottom border",
                format!("{centered_top}\r\n\x1b[m❯\r\n{labeled_bottom}\r\n"),
            ),
        ] {
            assert!(ready_from_ansi(&ansi), "expected ready for {label}");
        }

        // User drafts (non-dim text) — including drafts followed by dim inline
        // completion or typing `Try "..."` manually — must NEVER pass as empty.
        for (label, ansi) in [
            (
                "plain user draft",
                format!("{plain_rule}\r\n\x1b[m❯\u{a0}draft123\r\n{plain_rule}\r\n"),
            ),
            (
                "user draft with trailing dim ghost completion",
                format!(
                    "{plain_rule}\r\n\x1b[m❯\u{a0}hel\x1b[2mlo world\x1b[m\r\n{plain_rule}\r\n"
                ),
            ),
            (
                "user manually typing Try suggestion text without dim",
                format!("{plain_rule}\r\n\x1b[m❯\u{a0}Try \"my draft\"\r\n{plain_rule}\r\n"),
            ),
            (
                "historical shaded user prompt row is not an empty input box",
                format!("{plain_rule}\r\n\x1b[48;2;50;50;50m❯\x1b[m\r\n{plain_rule}\r\n"),
            ),
        ] {
            assert!(!ready_from_ansi(&ansi), "expected blocked for {label}");
        }
    }

    #[test]
    fn claude_resume_screen_blocks_resume_trust_and_footer_modals() {
        let rule = "─".repeat(80);
        for (label, ansi) in [
            (
                "resume picker dialog",
                format!(
                    "{rule}\r\nResume this conversation?\r\n❯ Resume this conversation\r\n  Resume from summary\r\n  Start a new conversation\r\nenter to confirm · esc to cancel\r\n"
                ),
            ),
            (
                "trust folder dialog",
                format!(
                    "{rule}\r\nTrust this folder?\r\n❯ No, exit\r\n  Yes, I trust this folder\r\nenter to confirm · esc to cancel\r\n"
                ),
            ),
            ("loading screen", "Loading conversation…\r\n".to_owned()),
            (
                "old transcript contains a fake composer far above active modal",
                format!(
                    "{rule}\r\n❯\r\n{rule}\r\n\r\n\r\n\r\n\r\n\r\n\r\nResume this conversation?\r\n❯ Resume from summary\r\nenter to confirm · esc to cancel\r\n"
                ),
            ),
            (
                "modal action hints directly in footer below composer",
                format!("{rule}\r\n❯\r\n{rule}\r\nenter to confirm · esc to cancel\r\n"),
            ),
        ] {
            assert!(!ready_from_ansi(&ansi), "expected blocked for {label}");
        }
    }

    #[test]
    fn claude_resume_signal_matches_only_current_launch_id() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("session.json");
        assert!(!claude_resume_signal_received(&path, "launch-2"));
        std::fs::write(&path, r#"{"session_id":"s1","launch_id":"launch-1"}"#).expect("old");
        assert!(!claude_resume_signal_received(&path, "launch-2"));
        std::fs::write(&path, r#"{"session_id":"s2","launch_id":"launch-2"}"#).expect("current");
        assert!(claude_resume_signal_received(&path, "launch-2"));
    }
}
