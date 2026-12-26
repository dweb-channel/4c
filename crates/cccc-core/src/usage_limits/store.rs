use super::{
    REFRESH_INTERVAL_SECONDS, UsageRecord, UsageReport, UsageWindow, antigravity_cli,
    claude_statusline, parse_time, source_matches_runtime,
};
use crate::HomeLayout;
use cccc_contracts::ActorRuntime;
use chrono::{DateTime, SecondsFormat, Utc};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

const SCHEMA_VERSION: u32 = 1;

fn valid_group_id(value: &str) -> bool {
    value.starts_with("g_")
        && value.len() >= 5
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The record file of one Actor. `None` for an id that cannot name a Group.
#[must_use]
pub fn record_path(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<PathBuf> {
    if !valid_group_id(group_id) || actor_id.trim().is_empty() {
        return None;
    }
    let digest = format!("{:x}", Sha256::digest(actor_id.as_bytes()));
    Some(
        home.groups_dir()
            .join(group_id)
            .join("state")
            .join("usage_limits")
            .join(format!("{}.json", &digest[..32])),
    )
}

/// Where one account's shared report is kept.
#[must_use]
pub fn account_record_path(home: &HomeLayout, scope_key: &str) -> Option<PathBuf> {
    let trimmed = scope_key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let digest = format!("{:x}", Sha256::digest(trimmed.as_bytes()));
    Some(
        home.root()
            .join("state")
            .join("usage_limits")
            .join("accounts")
            .join(format!("{}.json", &digest[..32])),
    )
}

/// The Actor's last report, if it has one that belongs to it.
#[must_use]
pub fn read(home: &HomeLayout, group_id: &str, actor_id: &str) -> Option<UsageRecord> {
    let path = record_path(home, group_id, actor_id)?;
    let record = crate::fs::read_json::<UsageRecord>(&path).ok()?;
    (record.v == SCHEMA_VERSION && record.group_id == group_id && record.actor_id == actor_id)
        .then_some(record)
}

/// The latest report shared by one account's members.
#[must_use]
pub fn read_account(home: &HomeLayout, scope_key: &str) -> Option<UsageRecord> {
    let path = account_record_path(home, scope_key)?;
    let record = crate::fs::read_json::<UsageRecord>(&path).ok()?;
    (record.v == SCHEMA_VERSION && record.scope_key.as_deref() == Some(scope_key.trim()))
        .then_some(record)
}

/// List all valid account-level usage records persisted on this host.
#[must_use]
pub fn list_accounts(home: &HomeLayout) -> Vec<UsageRecord> {
    let dir = home
        .root()
        .join("state")
        .join("usage_limits")
        .join("accounts");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("json")).then_some(path)
        })
        .filter_map(|path| crate::fs::read_json::<UsageRecord>(&path).ok())
        .filter(|record| record.v == SCHEMA_VERSION)
        .collect()
}

/// Persist an account-scoped usage snapshot (used by host-level CLI probes such as
/// `agy usage --json` that do not belong to a single Group or Actor).
pub fn record_account_now(
    home: &HomeLayout,
    scope_key: &str,
    report: UsageReport,
) -> io::Result<bool> {
    let trimmed = scope_key.trim();
    let path = account_record_path(home, trimmed)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid usage scope"))?;
    let now = Utc::now();
    // CLI 主动探测返回完整权威快照，直接以本次结果为准并更新时间戳。
    if report.source == antigravity_cli::SOURCE {
        let record = UsageRecord {
            v: SCHEMA_VERSION,
            group_id: String::new(),
            actor_id: String::new(),
            scope_key: Some(trimmed.to_owned()),
            source: report.source.to_owned(),
            windows: report.windows,
            plan: report.plan,
            updated_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
        };
        crate::fs::write_json(&path, &record)?;
        return Ok(true);
    }
    let previous = read_account(home, trimmed);
    write_record(
        &path,
        previous,
        String::new(),
        String::new(),
        Some(trimmed.to_owned()),
        report,
        true,
        now,
    )
}

/// Drop a member's own report after it switches runtime or is removed.
pub fn remove(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<()> {
    let Some(path) = record_path(home, group_id, actor_id) else {
        return Ok(());
    };
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The report that applies to a member now: its own and its account's merged,
/// each only if it came from the member's current runtime.
#[must_use]
pub fn read_effective(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    runtime: ActorRuntime,
    scope_key: Option<&str>,
    now: DateTime<Utc>,
) -> Option<UsageRecord> {
    let actor_record = read(home, group_id, actor_id)
        .filter(|record| source_matches_runtime(&record.source, runtime));
    let account_record = scope_key
        .and_then(|key| read_account(home, key))
        .filter(|record| source_matches_runtime(&record.source, runtime));
    match (actor_record, account_record) {
        (None, None) => None,
        (Some(record), None) | (None, Some(record)) => Some(record),
        (Some(actor_rec), Some(account_rec)) => Some(merge_records(actor_rec, account_rec, now)),
    }
}

/// Store a report for an existing Group's Actor. An unchanged report is
/// written again only after [`REFRESH_INTERVAL_SECONDS`], so a status line
/// that runs on every redraw does not rewrite the file each time. Returns
/// whether the record was written.
pub fn record(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    report: UsageReport,
    now: DateTime<Utc>,
) -> io::Result<bool> {
    record_for_scope(home, group_id, actor_id, None, report, now)
}

/// [`record`], also updating the account's shared report when it is known.
pub fn record_for_scope(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    scope_key: Option<&str>,
    report: UsageReport,
    now: DateTime<Utc>,
) -> io::Result<bool> {
    let path = record_path(home, group_id, actor_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid usage owner"))?;
    // A report for a deleted Group must not recreate its directory.
    if !home
        .groups_dir()
        .join(group_id)
        .join("group.yaml")
        .is_file()
    {
        return Err(io::Error::new(io::ErrorKind::NotFound, "group not found"));
    }
    let preserve_missing = report.source == claude_statusline::SOURCE;
    let actor_previous = read(home, group_id, actor_id);
    let actor_written = write_record(
        &path,
        actor_previous,
        group_id.to_owned(),
        actor_id.to_owned(),
        None,
        report.clone(),
        preserve_missing,
        now,
    )?;

    let mut account_written = false;
    if let Some(scope_key) = scope_key.map(str::trim).filter(|key| !key.is_empty())
        && let Some(account_path) = account_record_path(home, scope_key)
    {
        let account_previous = read_account(home, scope_key);
        // A member that reports one window must not erase the other for all.
        account_written = write_record(
            &account_path,
            account_previous,
            group_id.to_owned(),
            actor_id.to_owned(),
            Some(scope_key.to_owned()),
            report,
            true,
            now,
        )?;
    }

    Ok(actor_written || account_written)
}

#[allow(clippy::too_many_arguments)]
fn write_record(
    path: &Path,
    previous: Option<UsageRecord>,
    group_id: String,
    actor_id: String,
    scope_key: Option<String>,
    mut report: UsageReport,
    preserve_missing: bool,
    now: DateTime<Utc>,
) -> io::Result<bool> {
    if let Some(previous) = previous.as_ref()
        && previous.source == report.source
    {
        merge_previous_windows(
            &mut report.windows,
            &previous.windows,
            preserve_missing,
            now,
        );
        if report.plan.is_none() {
            report.plan = previous.plan.clone();
        }
    }
    if let Some(previous) = previous
        && previous.source == report.source
        && previous.windows == report.windows
        && previous.plan == report.plan
        && parse_time(&previous.updated_at)
            .is_some_and(|at| (now - at).num_seconds() < REFRESH_INTERVAL_SECONDS)
    {
        return Ok(false);
    }
    let record = UsageRecord {
        v: SCHEMA_VERSION,
        group_id,
        actor_id,
        scope_key,
        source: report.source.to_owned(),
        windows: report.windows,
        plan: report.plan,
        updated_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
    };
    crate::fs::write_json(path, &record)?;
    Ok(true)
}

/// Two reset times this close describe the same period.
const SAME_PERIOD_SECONDS: i64 = 60;

/// Several status lines can report for one Actor, and a redraw can carry
/// limits from an earlier response. A window that is older than the stored
/// one, by an earlier reset time or by lower usage in the same period, keeps
/// the stored values instead: usage within a period never goes down.
fn merge_previous_windows(
    windows: &mut Vec<UsageWindow>,
    previous: &[UsageWindow],
    preserve_missing: bool,
    now: DateTime<Utc>,
) {
    for window in windows.iter_mut() {
        let Some(stored) = previous.iter().find(|stored| stored.id == window.id) else {
            continue;
        };
        if is_stored_newer(window, stored) {
            *window = stored.clone();
        }
    }
    if preserve_missing {
        for stored in previous {
            if windows.iter().any(|window| window.id == stored.id) {
                continue;
            }
            if !is_window_expired(stored, now) {
                windows.push(stored.clone());
            }
        }
    }
    sort_windows(windows);
}

fn merge_records(
    actor_rec: UsageRecord,
    account_rec: UsageRecord,
    now: DateTime<Utc>,
) -> UsageRecord {
    let actor_at = parse_time(&actor_rec.updated_at);
    let account_at = parse_time(&account_rec.updated_at);
    // The newer report leads; on a tie, the account's.
    let (mut primary, secondary) = match (actor_at, account_at) {
        (Some(a), Some(b)) if a > b => (actor_rec, account_rec),
        (Some(_), None) => (actor_rec, account_rec),
        _ => (account_rec, actor_rec),
    };
    if primary.source == secondary.source {
        merge_previous_windows(&mut primary.windows, &secondary.windows, true, now);
        if primary.plan.is_none() {
            primary.plan = secondary.plan;
        }
    }
    primary
}

fn is_stored_newer(incoming: &UsageWindow, stored: &UsageWindow) -> bool {
    let reset = |window: &UsageWindow| window.resets_at.as_deref().and_then(parse_time);
    let (Some(new_reset), Some(stored_reset)) = (reset(incoming), reset(stored)) else {
        return false;
    };
    let gap = (new_reset - stored_reset).num_seconds();
    let older_period = gap < -SAME_PERIOD_SECONDS;
    let lower_in_same_period =
        gap.abs() <= SAME_PERIOD_SECONDS && incoming.used_percent < stored.used_percent;
    older_period || lower_in_same_period
}

fn is_window_expired(window: &UsageWindow, now: DateTime<Utc>) -> bool {
    window
        .resets_at
        .as_deref()
        .and_then(parse_time)
        .is_some_and(|reset| reset <= now)
}

fn sort_windows(windows: &mut [UsageWindow]) {
    windows.sort_by_key(|window| (window.window_minutes.unwrap_or(u64::MAX), window.id.clone()));
}

/// [`record`] at the current time.
pub fn record_now(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    report: UsageReport,
) -> io::Result<bool> {
    record(home, group_id, actor_id, report, Utc::now())
}

/// [`record_for_scope`] at the current time.
pub fn record_now_for_scope(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    scope_key: Option<&str>,
    report: UsageReport,
) -> io::Result<bool> {
    record_for_scope(home, group_id, actor_id, scope_key, report, Utc::now())
}
