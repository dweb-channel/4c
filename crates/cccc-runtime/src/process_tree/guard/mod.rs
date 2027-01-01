//! Unix owned process groups must not outlive the process that owns them, however it
//! exits. Graceful shutdown and `force_terminate_owned` both need the owner to run;
//! SIGKILL, a crash or an abrupt host exit skip them, and Unix has no portable
//! parent-death signal. Two layers cover that:
//!
//! - A watchdog in its own process group keeps the read end of a pipe that
//!   carries no data. The kernel closes the owner's write end when the owner dies
//!   for any reason, so the watchdog reads EOF, then terminates the groups in the
//!   owner's latest watch list on disk after checking freshness and process identity.
//! - A durable ledger of the same set. The next owner start terminates groups the
//!   watchdog could not, such as after the watchdog itself was killed.

use super::guard_record::{
    CapturedIdentity, GroupEvidence, GroupRecord, IdentityStrength, LaunchIntent, Ledger,
    LinuxOrigin, Origin, Record, UnavailableReason,
};
use crate::process_recovery::{
    RecoveryDiagnostic, RecoveryError, RecoveryRecord, RecoverySnapshot, RetryResult,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A process group this process owns: its leader's PID and spawn time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OwnedGroup {
    pub(super) pgid: i32,
    pub(super) spawned_at: u64,
    pub(super) id: uuid::Uuid,
    pub(super) origin: Option<Origin>,
    pub(super) evidence: GroupEvidence,
}

/// An owned group and the last time its owner actually confirmed holding it.
/// Never extend that observation into a future heartbeat interval: a replacement
/// group might already exist during that interval after an abrupt exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) struct LedgerEntry {
    pub(super) pgid: i32,
    pub(super) spawned_at: u64,
    pub(super) observed_at: u64,
}

impl<'de> Deserialize<'de> for LedgerEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct StoredEntry {
            pgid: i32,
            spawned_at: u64,
            observed_at: Option<u64>,
            alive_until: Option<u64>,
        }
        let stored = StoredEntry::deserialize(deserializer)?;
        let observed_at = stored
            .observed_at
            .or_else(|| {
                // The original on-disk format added exactly 20 seconds to its
                // observation. Remove that allowance; never grant it authority.
                stored.alive_until.map(|until| until.saturating_sub(20))
            })
            .ok_or_else(|| serde::de::Error::custom("missing process ownership observation"))?;
        Ok(Self {
            pgid: stored.pgid,
            spawned_at: stored.spawned_at,
            observed_at,
        })
    }
}

/// `ps` reports elapsed time in whole seconds, and spawning takes a moment.
#[cfg(not(target_os = "macos"))]
const TIME_TOLERANCE_SECS: u64 = 3;
#[cfg(any(target_os = "linux", target_os = "macos"))]
const TERMINATE_GRACE: Duration = Duration::from_secs(2);
/// A live owner refreshes its last confirmed ownership observation this often.
const HEARTBEAT: Duration = Duration::from_secs(10);

/// A live owner rewrites its watch list at least every `HEARTBEAT`. An older list
/// means the watchdog resumed long after the owner died, when its PGIDs may have
/// been reused; the next owner's verified reconciliation handles it instead.
const WATCH_LIST_MAX_AGE: Duration = Duration::from_secs(3 * HEARTBEAT.as_secs());

/// Wait for the owner's death, then check the identities in its fresh watch list
/// (`$1`, holding `written_at pgid:spawned_at...`) before each termination signal.
/// Keep the ps identity predicate aligned with `classify` below.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const WATCHDOG: &str = r#"trap '' INT HUP
cat >/dev/null
read -r written groups < "$1" || exit 0
[ -n "$groups" ] || exit 0
tolerance=$3
age=$(( $(date +%s) - written ))
[ "$age" -ge 0 ] && [ "$age" -le "$2" ] || exit 0
owned_groups() {
  ps -A -o pid=,pgid=,etime= | awk -v groups="$groups" -v observed="$written" -v now="$(date +%s)" -v tolerance="$tolerance" '
    BEGIN {
      count = split(groups, records, " ")
      for (i = 1; i <= count; i++) {
        if (split(records[i], pair, ":") == 2 && pair[1] ~ /^[0-9]+$/ && pair[1] > 1 && pair[2] ~ /^[0-9]+$/)
          born[pair[1]] = pair[2]
      }
    }
    NF == 3 && $1 ~ /^[0-9]+$/ && $2 in born && $3 ~ /^[0-9:-]+$/ {
      days = 0; clock = $3
      if (split(clock, day, "-") == 2) { days = day[1]; clock = day[2] }
      count = split(clock, parts, ":"); elapsed = 0
      for (i = 1; i <= count; i++) elapsed = elapsed * 60 + parts[i]
      started = now - days * 86400 - elapsed
      if ($1 == $2) {
        leader[$2] = 1
        delta = started - born[$2]
        matching[$2] = delta >= -tolerance && delta <= tolerance
      }
      if (started >= born[$2] - tolerance && started <= observed - tolerance) member[$2] = 1
    }
    END { for (group in born) if (leader[group] ? matching[group] : member[group]) print group }
  '
}
for group in $(owned_groups); do kill -s TERM -- "-$group" 2>/dev/null; done
sleep 2
for group in $(owned_groups); do kill -s KILL -- "-$group" 2>/dev/null; done
exit 0
"#;

/// Linux watchdog: compare the recorded scope and exact `/proc` start tick.
/// Numeric group signalling still has a check-to-signal race. A missing or
/// unverified procfs view, scope or leader causes no signal.
#[cfg(target_os = "linux")]
const WATCHDOG: &str = r#"trap '' INT HUP
set -f
cat >/dev/null
read -r written version groups < "$1" || exit 0
[ "$version" = v2 ] || exit 0
[ -n "$groups" ] || exit 0
age=$(( $(date +%s) - written ))
[ "$age" -ge 0 ] && [ "$age" -le "$2" ] || exit 0

# The current directory pins the procfs mount for every subsequent relative
# read, including the helpers' own /proc/self references.
cd /proc || exit 0
[ "$(stat -f -c %t . 2>/dev/null)" = 9fa0 ] || exit 0
awk '/^NSpid:/ { found++; if (NF != 2 || $2 !~ /^[0-9]+$/ || $2 == 0) bad=1 }
     END { exit !(found == 1 && !bad) }' ./self/status 2>/dev/null || exit 0
boot=$(cat ./sys/kernel/random/boot_id 2>/dev/null) || exit 0
pidns=$(readlink ./self/ns/pid 2>/dev/null) || exit 0
case "$pidns" in pid:\[*\]) pidns=${pidns#pid:[}; pidns=${pidns%]} ;; *) exit 0 ;; esac
case "$pidns" in ''|*[!0-9]*) exit 0 ;; esac
nsnames=$(ls ./self/ns 2>/dev/null) || exit 0
if printf '%s\n' "$nsnames" | grep -qx time; then
  timens=$(readlink ./self/ns/time 2>/dev/null) || exit 0
  case "$timens" in time:\[*\]) timens=${timens#time:[}; timens=${timens%]} ;; *) exit 0 ;; esac
  case "$timens" in ''|*[!0-9]*) exit 0 ;; esac
else
  timens=-
fi

owned_groups() {
  for record in $groups; do
    previous_ifs=$IFS; IFS=:; set -- $record; IFS=$previous_ifs
    [ "$#" -eq 8 ] || continue
    group=$1; start=$3; recorded_boot=$4; recorded_pidns=$5; recorded_timens=$6
    case "$group" in ''|*[!0-9]*) continue ;; esac
    case "$start" in ''|*[!0-9]*) continue ;; esac
    [ "$group" -gt 1 ] 2>/dev/null || continue
    [ "$recorded_boot" = "$boot" ] && [ "$recorded_pidns" = "$pidns" ] &&
      [ "$recorded_timens" = "$timens" ] || continue
    line=$(cat "./$group/stat" 2>/dev/null) || continue
    case "$line" in "$group "*) ;; *) continue ;; esac
    # Fields after the final ')' begin with state; field 3 is PGID and field
    # 20 is starttime. Malformed or split command names fail the checks.
    rest=${line##*) }
    set -- $rest
    [ "$#" -ge 20 ] || continue
    [ "$3" = "$group" ] || continue
    shift 19
    [ "$1" = "$start" ] || continue
    printf '%s\n' "$group"
  done
}
term_groups=$(owned_groups)
[ -n "$term_groups" ] || exit 0
for group in $term_groups; do kill -s TERM -- "-$group" 2>/dev/null; done
sleep 2
for group in $(owned_groups); do kill -s KILL -- "-$group" 2>/dev/null; done
exit 0
"#;

struct Guard {
    ledger: PathBuf,
    watch_list: PathBuf,
    /// Held open, never written: its closing is the owner's death notice.
    watchdog: ChildStdin,
    groups: Vec<OwnedGroup>,
    /// A previous owner's surviving groups that could not be proven to be its own.
    retained: Vec<Record>,
    /// Launches for this owner, persisted before invoking a child process.
    intents: Vec<InFlightIntent>,
    /// False after an incomplete startup publication or source-removal failure.
    /// Acceptance remains disabled until a later owner absorbs every source.
    sources_clean: bool,
    /// False while the latest ledger publication failed. Unlike unabsorbed
    /// sources, a later complete publication of this owner's state clears it:
    /// a heartbeat that failed on a full disk must not block new launches forever.
    published: bool,
    retrying: std::collections::HashSet<uuid::Uuid>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "platform", rename_all = "snake_case", deny_unknown_fields)]
enum NativeWatch {
    Darwin { written_at: u64, ledger: Ledger },
}

impl NativeWatch {
    fn records(self) -> io::Result<(u64, Vec<Record>)> {
        let Self::Darwin { written_at, ledger } = self;
        ledger.validate()?;
        if written_at == 0
            || ledger.records.iter().any(|record| {
                !matches!(record, Record::ProcessGroup(group)
                if group.observed_at == written_at
                    && matches!(group.evidence, GroupEvidence::DarwinCaptured(_)))
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid Darwin watch evidence",
            ));
        }
        Ok((written_at, ledger.records))
    }
}

fn guard() -> MutexGuard<'static, Option<Guard>> {
    static GUARD: OnceLock<Mutex<Option<Guard>>> = OnceLock::new();
    GUARD
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn offline_lock() -> MutexGuard<'static, ()> {
    static OFFLINE: OnceLock<Mutex<()>> = OnceLock::new();
    OFFLINE
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

struct InFlightIntent {
    entry: LaunchIntent,
    abandoned: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub(super) struct PreparedIntent {
    pub(super) entry: LaunchIntent,
    /// The initial tripwire passed. The caller still needs the documented
    /// whole-window no-external-reaper/no-auto-reap precondition.
    pub(super) may_capture_identity: bool,
    abandoned: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for PreparedIntent {
    fn drop(&mut self) {
        // The spawn path may unwind on an async worker. Marking the already
        // persisted intent must not take the guard mutex or perform disk I/O.
        self.abandoned
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

impl Guard {
    /// Every source was absorbed and the latest publication reached the disk.
    fn evidence_clean(&self) -> bool {
        self.sources_clean && self.published
    }

    fn has_abandoned_intent(&self) -> bool {
        self.intents
            .iter()
            .any(|intent| intent.abandoned.load(std::sync::atomic::Ordering::Acquire))
    }

    fn promote_abandoned_intents(&mut self) {
        self.intents.retain(|intent| {
            if intent.abandoned.load(std::sync::atomic::Ordering::Acquire) {
                self.retained
                    .push(Record::LaunchIntent(intent.entry.clone()));
                false
            } else {
                true
            }
        });
    }
}

/// Record a protected spawn before starting it. The registry lock must already
/// be held, establishing the same registry-then-guard order as publication.
pub(super) fn begin_intent() -> io::Result<Option<PreparedIntent>> {
    let mut current = guard();
    let Some(current) = current.as_mut() else {
        return Ok(None);
    };
    let created_at = now();
    if created_at == 0 {
        return Err(io::Error::other("cannot timestamp protected launch"));
    }
    #[cfg(target_os = "linux")]
    let (origin, may_capture_identity) = match super::linux_identity::ProcView::open() {
        Ok(view) => {
            let origin = view.origin().ok();
            let allowed = origin.is_some() && view.check_child_disposition().is_ok();
            (origin, allowed)
        }
        Err(_) => (None, false),
    };
    #[cfg(target_os = "macos")]
    let (origin, may_capture_identity) = match super::darwin_identity::ProcessView::open() {
        Ok(view) => (Some(view.origin()), true),
        Err(_) => (None, false),
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let (origin, may_capture_identity) = (None, false);
    let entry = LaunchIntent {
        id: uuid::Uuid::new_v4(),
        source_id: None,
        created_at,
        origin,
    };
    let abandoned = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    current.intents.push(InFlightIntent {
        entry: entry.clone(),
        abandoned: abandoned.clone(),
    });
    if let Err(error) = persist(current) {
        current.intents.pop();
        return Err(error);
    }
    Ok(Some(PreparedIntent {
        entry,
        may_capture_identity,
        abandoned,
    }))
}

/// Remove an intent only when the process API reports that it never started.
/// On a persistence error put the intent back so a heartbeat cannot erase it.
pub(super) fn cancel_unstarted_intent(id: uuid::Uuid) -> io::Result<()> {
    clear_confirmed_intent(id)
}

/// The caller has the provider's authoritative confirmation that detached
/// work no longer exists. A missing control endpoint is not such proof.
pub(super) fn confirm_detached_work_stopped(id: uuid::Uuid) -> io::Result<()> {
    clear_confirmed_intent(id)
}

fn clear_confirmed_intent(id: uuid::Uuid) -> io::Result<()> {
    let mut current = guard();
    let current = current
        .as_mut()
        .ok_or_else(|| io::Error::other("protected launch guard is unavailable"))?;
    let Some(index) = current
        .intents
        .iter()
        .position(|intent| intent.entry.id == id)
    else {
        if let Some(index) = current
            .retained
            .iter()
            .position(|record| matches!(record, Record::LaunchIntent(intent) if intent.id == id))
        {
            let removed = current.retained.remove(index);
            if let Err(error) = persist(current) {
                current.retained.insert(index, removed);
                return Err(error);
            }
            return Ok(());
        }
        return Err(io::Error::other("protected launch intent is missing"));
    };
    let removed = current.intents.remove(index);
    if let Err(error) = persist(current) {
        current.intents.insert(index, removed);
        return Err(error);
    }
    Ok(())
}

/// A launch that may have run is a recovery concern even while this owner is
/// still alive. Keep it visible in memory if a subsequent write also fails.
pub(super) fn retain_uncertain_intent(id: uuid::Uuid) -> io::Result<()> {
    let mut current = guard();
    let current = current
        .as_mut()
        .ok_or_else(|| io::Error::other("protected launch guard is unavailable"))?;
    if current
        .retained
        .iter()
        .any(|record| matches!(record, Record::LaunchIntent(intent) if intent.id == id))
    {
        return Ok(());
    }
    let Some(index) = current
        .intents
        .iter()
        .position(|intent| intent.entry.id == id)
    else {
        return Err(io::Error::other("protected launch intent is missing"));
    };
    let entry = current.intents.remove(index);
    current.retained.push(Record::LaunchIntent(entry.entry));
    persist(current)
}

/// Atomically replace this owner's in-flight intent with its registered group.
/// An error restores the intent in memory; the caller must treat the child as
/// already started and attempt its owned cleanup.
pub(super) fn publish_started(groups: &[OwnedGroup], id: Option<uuid::Uuid>) -> io::Result<()> {
    let mut current = guard();
    let Some(current) = current.as_mut() else {
        return if id.is_none() {
            Ok(())
        } else {
            Err(io::Error::other("protected launch guard is unavailable"))
        };
    };
    let Some(id) = id else {
        return Err(io::Error::other("protected launch has no intent"));
    };
    let Some(index) = current
        .intents
        .iter()
        .position(|intent| intent.entry.id == id)
    else {
        return Err(io::Error::other("protected launch intent is missing"));
    };
    let removed = current.intents.remove(index);
    let previous_groups = std::mem::replace(&mut current.groups, groups.to_vec());
    if let Err(error) = persist(current) {
        current.groups = previous_groups;
        current.intents.insert(index, removed);
        return Err(error);
    }
    Ok(())
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub(super) fn recovery_pending() -> bool {
    guard().as_ref().is_some_and(|guard| {
        !guard.retained.is_empty() || guard.has_abandoned_intent() || !guard.evidence_clean()
    })
}

pub(crate) fn active_for(ledger: &Path) -> bool {
    guard().as_ref().is_some_and(|guard| guard.ledger == ledger)
}

pub(super) fn has_active_guard() -> bool {
    guard().is_some()
}

mod reconcile;
mod recovery;
mod snapshot;
mod watchdog;

pub(crate) use recovery::{
    accept_active, accept_locked_ledger, list_locked_ledger, retry_active, retry_locked_ledger,
};
pub(crate) use snapshot::list_active;
pub(super) use snapshot::{recover_ledger, refresh_active};
#[cfg(target_os = "macos")]
pub(super) use watchdog::run_native_watchdog_from_args;
#[cfg(all(target_os = "macos", debug_assertions))]
pub(super) use watchdog::run_native_watchdog_test_child;
pub(super) use watchdog::{enable, publish, release};

use reconcile::{
    legacy_records, normalize_source_records, parse_ledger_records, read_ledger_bytes,
    read_ledger_sources, reconcile_records,
};
use recovery::{reconcile_active, report_retained};
use snapshot::{
    diagnostic_path, diagnostic_snapshot, locked_sources, parse_watch_text,
    read_recovery_watch_lists, record_version, snapshot,
};
use watchdog::{persist, remove_watch_paths, watch_list_prefix, write_ledger_atomically};

#[cfg(test)]
use reconcile::{group_absent, keep_without_identity, read_ledger_records};
#[cfg(test)]
use recovery::persist_locked_sources;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
use watchdog::spawn_native_watchdog;
#[cfg(test)]
use watchdog::{watchdog_command, write_watch_list, write_watch_list_at};

#[cfg(test)]
#[path = "../guard_tests.rs"]
mod tests;
