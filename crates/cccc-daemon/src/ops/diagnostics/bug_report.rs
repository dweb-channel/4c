use cccc_contracts::DaemonRequest;
use cccc_core::{HomeLayout, settings};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::tail;
use crate::dispatch::{OpError, OpResult, object, store, string_arg};

const TAIL_SCAN_LINES: usize = 160;
const MAX_LOG_LINES: usize = 24;
const MAX_LOG_CHARS: usize = 2_200;
const MAX_LINE_CHARS: usize = 300;

struct Redactors {
    secret: Regex,
    email: Regex,
    url: Regex,
    path: Regex,
    ipv4: Regex,
}

fn redactors() -> &'static Redactors {
    static CELL: OnceLock<Redactors> = OnceLock::new();
    CELL.get_or_init(|| Redactors {
        secret: Regex::new(
            r#"(?i)\b(?:bearer\s+[A-Za-z0-9._~+/=-]{6,}|(?:token|api[_-]?key|access[_-]?token|refresh[_-]?token|secret|password|passwd|authorization|cookie|session[_-]?id)\s*[:=]\s*["']?[^\s"',;}{]+["']?|gh[pousr]_[A-Za-z0-9_]{10,}|github_pat_[A-Za-z0-9_]{10,}|sk-[A-Za-z0-9_-]{16,})"#,
        )
        .expect("secret regex"),
        email: Regex::new(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
            .expect("email regex"),
        url: Regex::new(r#"\b[A-Za-z][A-Za-z0-9+.-]*://[^\s"'<>)]+"#).expect("url regex"),
        path: Regex::new(
            r#"(?:[A-Za-z]:\\|\\\\|~[/\\]|/(?:Users|home|var|tmp|private|opt|etc|srv|root|Volumes)/)[^\r\n\s"'`,;)}\]]*"#,
        )
        .expect("path regex"),
        ipv4: Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b").expect("ipv4 regex"),
    })
}

fn strip_controls(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            let code = ch as u32;
            !((code <= 0x08)
                || (0x0B..=0x1F).contains(&code)
                || code == 0x7F
                || (0x202A..=0x202E).contains(&code)
                || (0x2066..=0x2069).contains(&code))
        })
        .collect()
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

fn replace_root_with_suffix(input: &str, root: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut count = 0usize;
    while let Some(idx) = rest.find(root) {
        out.push_str(&rest[..idx]);
        out.push_str("[REDACTED:path]");
        count += 1;
        let after = &rest[idx + root.len()..];
        // Consume any trailing path characters so nested directories under the root are not left behind.
        let suffix_len = after
            .find(|ch: char| {
                ch.is_whitespace() || matches!(ch, '"' | '\'' | '`' | ',' | ';' | ')' | '}' | ']')
            })
            .unwrap_or(after.len());
        rest = &after[suffix_len..];
    }
    out.push_str(rest);
    (out, count)
}

pub(crate) fn redact_log_line(raw: &str, exact_roots: &[String]) -> (String, usize) {
    let mut hits = 0usize;
    let mut text = strip_controls(raw).replace(['\r', '\n'], " ");

    let rx = redactors();
    let apply = |current: String, re: &Regex, token: &str, hits: &mut usize| -> String {
        let count = re.find_iter(&current).count();
        if count == 0 {
            return current;
        }
        *hits += count;
        re.replace_all(&current, token).into_owned()
    };

    text = apply(text, &rx.secret, "[REDACTED:secret]", &mut hits);
    text = apply(text, &rx.email, "[REDACTED:email]", &mut hits);
    text = apply(text, &rx.url, "[REDACTED:url]", &mut hits);
    text = apply(text, &rx.path, "[REDACTED:path]", &mut hits);
    text = apply(text, &rx.ipv4, "[REDACTED:ip]", &mut hits);

    for root in exact_roots {
        if root.len() > 1 && text.contains(root.as_str()) {
            let (replaced, count) = replace_root_with_suffix(&text, root);
            text = replaced;
            hits += count;
        }
    }

    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (truncate_chars(&compact, MAX_LINE_CHARS), hits)
}

fn line_priority(line: &str) -> u8 {
    let upper = line.to_ascii_uppercase();
    if upper.contains("FATAL") || upper.contains("ERROR") || upper.contains("PANIC") {
        2
    } else if upper.contains("WARN") {
        1
    } else {
        0
    }
}

fn collect_component_lines(home: &HomeLayout) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let daemon_dir = home.daemon_dir();

    let sources: [(&'static str, std::path::PathBuf); 3] = [
        ("daemon", daemon_dir.join("ccccd.log")),
        ("diagnostics", daemon_dir.join(crate::diagnostic_log::NAME)),
        ("web", daemon_dir.join("cccc-web.log")),
    ];

    for (tag, path) in sources {
        let lines = if tag == "diagnostics" {
            let previous = daemon_dir.join(crate::diagnostic_log::PREVIOUS);
            if !path.exists() && !previous.exists() {
                Vec::new()
            } else {
                crate::diagnostic_log::with_lock(&daemon_dir, false, || {
                    let mut acc = if previous.exists() {
                        tail::read_last_lines(&previous, TAIL_SCAN_LINES)?
                    } else {
                        Vec::new()
                    };
                    if path.exists() {
                        acc.extend(tail::read_last_lines(&path, TAIL_SCAN_LINES)?);
                    }
                    let extra = acc.len().saturating_sub(TAIL_SCAN_LINES);
                    acc.drain(..extra);
                    Ok(acc)
                })
                .unwrap_or_default()
            }
        } else if path.exists() {
            tail::read_last_lines(&path, TAIL_SCAN_LINES).unwrap_or_default()
        } else {
            Vec::new()
        };

        for line in lines {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                out.push((tag, trimmed.to_owned()));
            }
        }
    }
    out
}

fn exact_redaction_roots(home: &HomeLayout) -> Vec<String> {
    let mut roots = Vec::new();
    let root_str = home.root().to_string_lossy().into_owned();
    if root_str.len() > 1 {
        roots.push(root_str);
    }
    for var in ["HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(var)
            && val.len() > 1
            && !roots.contains(&val)
        {
            roots.push(val);
        }
    }
    // Longest paths first so nested roots are replaced before parent directories.
    roots.sort_by_key(|item| std::cmp::Reverse(item.len()));
    roots
}

fn active_runtime_summaries(home: &HomeLayout, group_id: &str) -> Vec<Value> {
    if group_id.is_empty() {
        return Vec::new();
    }
    let Ok(group_store) = store(home) else {
        return Vec::new();
    };
    let Ok(group) = group_store.load(group_id) else {
        return Vec::new();
    };

    let mut counts: BTreeMap<(String, String, String, Option<bool>), usize> = BTreeMap::new();
    for actor in group.actors.iter().filter(|actor| actor.enabled) {
        let status = crate::ops::actor_runtime_status::resolve(home, &group, actor);
        let runtime = serde_json::to_value(actor.runtime)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("{:?}", actor.runtime).to_ascii_lowercase());
        let runtime_mode = serde_json::to_value(actor.runtime_mode)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "default".to_owned());
        let runner = serde_json::to_value(actor.runner)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "pty".to_owned());
        let running = if status.available {
            Some(status.running)
        } else {
            None
        };
        *counts
            .entry((runtime, runtime_mode, runner, running))
            .or_insert(0) += 1;
    }

    counts
        .into_iter()
        .map(|((runtime, runtime_mode, runner, running), count)| {
            json!({
                "runtime": runtime,
                "runtime_mode": runtime_mode,
                "runner": runner,
                "running": running,
                "count": count,
            })
        })
        .collect()
}

pub(super) fn context(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = string_arg(request, "group_id").unwrap_or_default();
    let global = settings::load(home).map_err(OpError::io)?;
    let developer_mode = global
        .observability
        .get("developer_mode")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let roots = exact_redaction_roots(home);
    let raw_lines = collect_component_lines(home);
    let total_candidates = raw_lines.len();
    let mut warn_error_count = 0usize;
    let mut candidates = Vec::with_capacity(raw_lines.len());

    for (order, (tag, line)) in raw_lines.into_iter().enumerate() {
        let priority = line_priority(&line);
        if priority >= 1 {
            warn_error_count += 1;
        }
        candidates.push((order, priority, tag, line));
    }

    // Prioritize ERROR/FATAL, then WARN, then most recent lines.
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));

    let mut selected = Vec::new();
    let mut remaining_chars = MAX_LOG_CHARS;
    let mut redacted_hits = 0usize;
    for (order, _priority, tag, raw) in candidates {
        if selected.len() >= MAX_LOG_LINES {
            break;
        }
        let (clean, hits) = redact_log_line(&raw, &roots);
        if clean.is_empty() {
            continue;
        }
        let formatted = format!("[{tag}] {clean}");
        let cost = formatted.chars().count() + 1;
        if cost > remaining_chars {
            continue;
        }
        remaining_chars -= cost;
        redacted_hits += hits;
        selected.push((order, formatted));
    }

    // Present selected lines in chronological scan order for readability.
    selected.sort_by_key(|(order, _)| *order);
    let log_excerpt: Vec<String> = selected.into_iter().map(|(_, line)| line).collect();

    object(json!({
        "daemon_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "developer_mode": developer_mode,
        "active_runtimes": active_runtime_summaries(home, &group_id),
        "log_excerpt": log_excerpt,
        "log_total_candidates": total_candidates,
        "log_warn_error_count": warn_error_count,
        "redacted_hits": redacted_hits,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::{Actor, ActorRuntime, RunnerKind, RuntimeMode};
    use cccc_core::GroupStore;
    use std::fs;

    #[test]
    fn redacts_paths_secrets_emails_urls_ips_and_control_chars() {
        let roots = vec![
            "/Users/alice/.cccc".to_owned(),
            "/Users/alice".to_owned(),
            "/data/custom-cccc".to_owned(),
        ];
        let raw = "WARN failed in /Users/alice/work/secret-repo and /data/custom-cccc/private-proj for alice@example.com url=https://internal.corp:8443/hook?token=abc123 Bearer eyJhbGciOi.payload.sig api_key=sk-1234567890 ghp_abcdef1234567890 10.20.30.40:5432 \u{202E}evil";
        let (clean, hits) = redact_log_line(raw, &roots);
        assert!(hits >= 6, "expected redaction hits, got {hits}: {clean}");
        assert!(!clean.contains("alice"));
        assert!(!clean.contains("secret-repo"));
        assert!(!clean.contains("custom-cccc"));
        assert!(!clean.contains("private-proj"));
        assert!(!clean.contains("example.com"));
        assert!(!clean.contains("internal.corp"));
        assert!(!clean.contains("eyJhbGciOi"));
        assert!(!clean.contains("sk-1234567890"));
        assert!(!clean.contains("ghp_abcdef"));
        assert!(!clean.contains("10.20.30.40"));
        assert!(!clean.contains('\u{202E}'));
        assert!(clean.contains("[REDACTED:path]"));
        assert!(clean.contains("[REDACTED:email]"));
        assert!(clean.contains("[REDACTED:url]"));
        assert!(clean.contains("[REDACTED:secret]"));
        assert!(clean.contains("[REDACTED:ip]"));
    }

    #[test]
    fn bug_report_context_works_without_developer_mode_and_excludes_private_names() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");

        let group_store = GroupStore::new(home.clone()).expect("store");
        let mut group = group_store
            .create("Secret Private Team Title", "Confidential Topic")
            .expect("create group");
        let mut actor = Actor::new("private-member-id");
        actor.title = "Boss Private Assistant".into();
        actor.runtime = ActorRuntime::Antigravity;
        actor.runtime_mode = RuntimeMode::Acp;
        actor.runner = RunnerKind::Headless;
        group.actors.push(actor);
        group_store.save(&group).expect("save group");

        let mut log_lines = Vec::new();
        for i in 0..30 {
            log_lines.push(format!("2027-01-01T00:00:{i:02}Z INFO routine tick {i}"));
        }
        log_lines.push(
            "2027-01-01T00:01:00Z WARN actor_busy in /Users/bob/private-app token=secret_xyz"
                .to_owned(),
        );
        log_lines.push(
            "2027-01-01T00:01:05Z ERROR failed connecting to https://db.private.local/api"
                .to_owned(),
        );
        fs::write(home.daemon_dir().join("ccccd.log"), log_lines.join("\n")).expect("write log");

        let req = DaemonRequest {
            v: 1,
            op: "debug_bug_report_context".into(),
            args: json!({"group_id": group.group_id})
                .as_object()
                .expect("args")
                .clone(),
        };
        let res = context(&home, &req).expect("bug report context should succeed without dev mode");
        let text = serde_json::to_string(&res).expect("serialize");

        assert_eq!(res["developer_mode"], Value::Bool(false));
        assert!(!text.contains("Secret Private Team Title"));
        assert!(!text.contains("Confidential Topic"));
        assert!(!text.contains("private-member-id"));
        assert!(!text.contains("Boss Private Assistant"));
        assert!(!text.contains("private-app"));
        assert!(!text.contains("secret_xyz"));
        assert!(!text.contains("db.private.local"));

        let runtimes = res["active_runtimes"].as_array().expect("runtimes");
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0]["runtime"], "antigravity");
        assert_eq!(runtimes[0]["runtime_mode"], "acp");
        assert_eq!(runtimes[0]["runner"], "headless");
        assert_eq!(runtimes[0]["count"], 1);

        let excerpt = res["log_excerpt"].as_array().expect("excerpt");
        assert!(excerpt.len() <= MAX_LOG_LINES);
        assert_eq!(res["log_warn_error_count"], 2);
        assert!(excerpt.iter().any(|v| {
            v.as_str()
                .is_some_and(|s| s.contains("WARN") && s.contains("[REDACTED:path]"))
        }));
        assert!(excerpt.iter().any(|v| {
            v.as_str()
                .is_some_and(|s| s.contains("ERROR") && s.contains("[REDACTED:url]"))
        }));
    }
}
