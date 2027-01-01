//! Attended update for the Web host (`cccc` and `cccc web`).
//!
//! The Web confirms a version and a mode. This host prepares that update while
//! the Web keeps serving: it fetches the target release's installer, has it
//! download, verify and stage the release, and checks the staged program. Once
//! the Web hands the update over, the host stops its daemon, has the installer
//! replace the files and relays to the installed program in this same process
//! with `cccc update --resume`. The new program starts the daemon and the Web
//! where they ran before and confirms the update once both are back. Whether
//! the agents came back is not observed here.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use cccc_core::HomeLayout;
use cccc_core::attended_update::{self, BuildIdentity, Source};
use cccc_core::local_sessions::NativeHost;
use cccc_core::update_capabilities::{
    KeepDecision, KeepRefusal, UpdateCandidate, UpdateCapabilities,
};
use cccc_core::update_image::FileIdentity;
use cccc_daemon::session_owner::{
    AgentIdentity, AgentObservations, GroupTerminalIdentity, ShutdownMode, ShutdownReport,
};
use cccc_web::{
    UpdateAgent, UpdateAgents, UpdateGroupTerminal, UpdateGroupTerminals, UpdateMode,
    UpdatePreparation, UpdateRejection, UpdateRequest, UpdateSource,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};

use crate::update_checker::LaunchProgram;

/// The relay record this build writes before exec and reads after it. A
/// candidate lists the schemas its `--resume` reads in its self-check.
pub(crate) const RELAY_SCHEMA: u32 = 2;
const SELF_CHECK_SCHEMA: u32 = 1;
const TRANSACTION_SCHEMA: u32 = 2;
const INSTALLER_MAX_BYTES: usize = 1024 * 1024;
/// The installer's own line naming the phase contract it implements.
const INSTALLER_PHASE_API: &str = "# CCCC_INSTALL_PHASE_API=1";
const SELF_CHECK_MAX_BYTES: usize = 64 * 1024;
const PHASE_OUTPUT_MAX_BYTES: usize = 256 * 1024;
const PROGRAM: &str = if cfg!(windows) { "cccc.exe" } else { "cccc" };
/// How long a host that came back keeps looking for the agents its update
/// stopped or kept while none of them is newly found. The daemon starts
/// stopped agents again one by one, so each agent found starts this wait anew.
const AGENTS_OBSERVE_BUDGET: Duration = Duration::from_secs(10);
/// The longest a host looks in all, however steadily agents keep coming back.
const AGENTS_OBSERVE_LIMIT: Duration = Duration::from_secs(60);

/// Set while this host looks for the agents of the result it just recorded.
/// The same host serves that result, so one still marked as observing while
/// nothing looks was cut short.
static OBSERVING_AGENTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this host is still looking for the agents of its latest result.
pub(crate) fn observing_agents() -> bool {
    OBSERVING_AGENTS.load(std::sync::atomic::Ordering::Acquire)
}

/// Marks this host as looking for agents until it is dropped.
struct Observing;

impl Observing {
    fn start() -> Self {
        OBSERVING_AGENTS.store(true, std::sync::atomic::Ordering::Release);
        Self
    }
}

impl Drop for Observing {
    fn drop(&mut self) {
        OBSERVING_AGENTS.store(false, std::sync::atomic::Ordering::Release);
    }
}
const PREPARE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const PHASE_TIMEOUT: Duration = Duration::from_secs(120);
const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// What `update --self-check` prints: constants compiled into the program,
/// read without touching any CCCC home, daemon or provider.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SelfCheck {
    pub schema: u32,
    pub version: String,
    pub build: SelfCheckBuild,
    pub daemon_compatibility: String,
    pub relay_schemas: Vec<u32>,
    #[serde(default)]
    pub capabilities: UpdateCapabilities,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SelfCheckBuild {
    pub source_id: String,
}

impl SelfCheck {
    pub(crate) fn accepts_local_restart(&self) -> bool {
        self.capabilities.local_restart
            && self
                .capabilities
                .intent_schemas
                .contains(&attended_update::INTENT_SCHEMA)
            && self.relay_schemas.contains(&RELAY_SCHEMA)
    }
}

pub(crate) fn print_self_check() -> Result<()> {
    let check = SelfCheck {
        schema: SELF_CHECK_SCHEMA,
        version: crate::PRODUCT_VERSION.into(),
        build: SelfCheckBuild {
            source_id: cccc_core::build_info::source_id()
                .unwrap_or_default()
                .into(),
        },
        daemon_compatibility: cccc_contracts::RUST_DAEMON_COMPATIBILITY.into(),
        relay_schemas: vec![RELAY_SCHEMA],
        capabilities: this_build(),
    };
    println!("{}", serde_json::to_string(&check)?);
    Ok(())
}

/// What this build can finish when an update hands over to it.
fn this_build() -> UpdateCapabilities {
    // On Linux and macOS this build reads its running image, so it finishes a
    // local restart that selects it. It takes over the agents a stop
    // kept for it, once the daemon's own check allowed that stop, only where
    // session owners run; elsewhere agents do not outlive the daemon.
    UpdateCapabilities {
        local_restart: cfg!(any(target_os = "linux", target_os = "macos")),
        preserve_agents: cccc_daemon::session_owner::platform_supported(),
        intent_schemas: vec![attended_update::INTENT_SCHEMA],
        owner_contracts: cccc_daemon::session_owner::ownership_contracts().to_vec(),
        mcp_registration_apis: vec![cccc_core::owned_mcp::REGISTRATION_API],
        mcp_daemon_contracts: cccc_contracts::MCP_DAEMON_ACCEPTED_CONTRACTS.to_vec(),
    }
}

/// Where the host served, replayed by the program it relays to: the address
/// it actually listened on, not the options it was started with.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct LaunchSpec {
    pub host: Option<String>,
    pub port: Option<u16>,
    /// `normal` or `exhibit` when the launch chose one explicitly.
    pub web_mode: Option<String>,
    pub terminal: bool,
}

impl LaunchSpec {
    pub(crate) fn new(
        host: Option<String>,
        port: Option<u16>,
        web_mode: Option<cccc_web::WebMode>,
        terminal: bool,
    ) -> Self {
        Self {
            host,
            port,
            web_mode: web_mode.map(|mode| match mode {
                cccc_web::WebMode::Normal => "normal".into(),
                cccc_web::WebMode::Exhibit => "exhibit".into(),
            }),
            terminal,
        }
    }

    pub(crate) fn web_mode(&self) -> Result<Option<cccc_web::WebMode>> {
        match self.web_mode.as_deref() {
            None => Ok(None),
            Some("normal") => Ok(Some(cccc_web::WebMode::Normal)),
            Some("exhibit") => Ok(Some(cccc_web::WebMode::Exhibit)),
            Some(other) => bail!("unsupported Web mode in the update record: {other}"),
        }
    }
}

/// Written before exec by the program being replaced, read by `--resume`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RelayRecord {
    pub schema: u32,
    pub transaction: String,
    pub from_version: String,
    pub to_version: String,
    pub source_id: String,
    pub mode: String,
    pub source: Source,
    pub launch: LaunchSpec,
    pub outcome: RelayOutcome,
    /// The receipt of the stop this update asked for, checked before the
    /// relay: the agents the program started next looks for. The daemon it
    /// starts clears the receipt file, so the receipt travels here, read as
    /// strictly as the file.
    #[serde(default, deserialize_with = "trusted_stop_receipt")]
    pub stopped: Option<ShutdownReport>,
}

/// A relay's stop receipt, refused unless this build can trust it as a receipt file.
fn trusted_stop_receipt<'de, D>(deserializer: D) -> Result<Option<ShutdownReport>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let Some(value) = Option::<serde_json::Value>::deserialize(deserializer)? else {
        return Ok(None);
    };
    match cccc_daemon::session_owner::decode_shutdown_report(value) {
        Ok(Some(report)) => Ok(Some(report)),
        Ok(None) => Err(serde::de::Error::custom(
            "the stop receipt has a version this program does not read, or lacks a list",
        )),
        Err(error) => Err(serde::de::Error::custom(error)),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum RelayOutcome {
    /// The new files are in place; the new program finishes the update.
    Applied,
    /// The checked Local image may start; nothing was installed or restored.
    LocalReady,
    /// Nothing was replaced, or the previous files were restored.
    Abandoned { stage: String, reason: String },
}

/// The latest attended update's observed result for this home.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct LastResult {
    pub transaction: String,
    pub from_version: Option<String>,
    pub to_version: String,
    pub mode: Option<String>,
    pub result: String,
    pub stage: Option<String>,
    pub reason: Option<String>,
    pub agents: UpdateAgents,
    pub finished_at: String,
    /// `release` or `local`.
    pub source: Option<String>,
    /// For a local restart, the identity token of the file it started.
    pub token: Option<String>,
    /// The build it moved to, as its self-check named it.
    pub source_id: Option<String>,
}

fn agents_not_observed() -> UpdateAgents {
    UpdateAgents {
        state: "not_observed".into(),
        ..UpdateAgents::default()
    }
}

/// The source of a result, with the file identity for a local restart.
fn result_source(source: &Source) -> (Option<String>, Option<String>) {
    match source {
        Source::Release { .. } => (Some("release".into()), None),
        Source::Local { file_identity, .. } => (Some("local".into()), file_identity.token().ok()),
    }
}

/// Written when a transaction is created, so an update that never reserved
/// this home's startup can still be cleaned up in its own installation, and
/// never behind the back of the CCCC that is still preparing it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransactionRecord {
    schema: u32,
    source: Source,
    creator: NativeHost,
}

/// One update's private directory under `<home>/update`.
#[derive(Clone, Debug)]
pub(crate) struct Transaction {
    pub id: String,
    pub dir: PathBuf,
}

impl Transaction {
    fn create(home: &HomeLayout, id: &str, source: Source) -> io::Result<Self> {
        source.validate()?;
        let root = home.root().join("update");
        create_private_dir_all(&root)?;
        let dir = root.join(id);
        create_private_dir(&dir)?;
        // A directory without its record could never be cleaned up: keep both
        // or neither.
        let created = (|| {
            let transaction = Self {
                id: id.into(),
                dir: std::fs::canonicalize(&dir)?,
            };
            let record = TransactionRecord {
                schema: TRANSACTION_SCHEMA,
                source,
                creator: NativeHost::capture(std::process::id())?,
            };
            cccc_core::fs::write_secret_json(&transaction.record_path(), &record)?;
            Ok(transaction)
        })();
        if created.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        created
    }

    /// A transaction this home created: `<home>/update/<uuid>`, a real directory.
    pub(crate) fn open(home: &HomeLayout, dir: &Path) -> Result<Self> {
        let root = std::fs::canonicalize(home.root().join("update"))
            .context("this CCCC home has no update transactions")?;
        let dir = std::fs::canonicalize(dir)
            .with_context(|| format!("update transaction not found: {}", dir.display()))?;
        let id = dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| uuid::Uuid::parse_str(name).is_ok_and(|id| !id.is_nil()))
            .ok_or_else(|| anyhow!("not an update transaction: {}", dir.display()))?
            .to_owned();
        if dir.parent() != Some(root.as_path()) {
            bail!(
                "update transaction {} does not belong to CCCC_HOME={}",
                dir.display(),
                home.root().display()
            );
        }
        Ok(Self { id, dir })
    }

    fn script(&self) -> PathBuf {
        self.dir.join("install.sh")
    }

    fn record_path(&self) -> PathBuf {
        self.dir.join("transaction.json")
    }

    fn relay_path(&self) -> PathBuf {
        self.dir.join("relay.json")
    }

    /// Where and by whom this transaction was created.
    fn record(&self) -> Result<TransactionRecord> {
        let record: TransactionRecord = cccc_core::fs::read_json(&self.record_path())
            .with_context(|| format!("could not read {}", self.record_path().display()))?;
        if record.schema != TRANSACTION_SCHEMA {
            bail!(
                "update record {} is not usable",
                self.record_path().display()
            );
        }
        record.source.validate()?;
        Ok(record)
    }

    pub(crate) fn read_relay(&self) -> Result<RelayRecord> {
        let record: RelayRecord = cccc_core::fs::read_json(&self.relay_path())
            .with_context(|| format!("could not read {}", self.relay_path().display()))?;
        if record.schema != RELAY_SCHEMA || record.transaction != self.id {
            bail!(
                "update record {} does not match this program (schema {})",
                self.relay_path().display(),
                record.schema
            );
        }
        record.source.validate()?;
        BuildIdentity {
            version: record.to_version.clone(),
            source_id: record.source_id.clone(),
        }
        .validate()?;
        if record.source != self.record()?.source
            || !matches!(record.mode.as_str(), "keep" | "restart")
            || !matches!(
                (&record.source, &record.outcome),
                (
                    Source::Release { .. },
                    RelayOutcome::Applied | RelayOutcome::Abandoned { .. }
                ) | (Source::Local { .. }, RelayOutcome::LocalReady)
            )
        {
            bail!("update relay source or outcome does not match its transaction");
        }
        if let Some(stopped) = &record.stopped {
            let asked = match record.mode.as_str() {
                "keep" => ShutdownMode::PreserveAgents,
                _ => ShutdownMode::Stop,
            };
            if stopped.mode != asked || matches!(record.outcome, RelayOutcome::Abandoned { .. }) {
                bail!("update relay stop receipt does not match its mode or outcome");
            }
        }
        Ok(record)
    }

    fn remove(&self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            cccc_runtime::diagnostic(format_args!(
                "could not remove update transaction {}: {error}",
                self.dir.display()
            ));
        }
    }
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir(path)
}

fn create_private_dir_all(path: &Path) -> io::Result<()> {
    match create_private_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            create_private_dir(path)
        }
        Err(error) => Err(error),
    }
}

/// What an update replaces and replays.
#[derive(Clone, Debug)]
pub(crate) struct UpdateContext {
    pub home: HomeLayout,
    /// The standalone installation a release replaces in place; none when
    /// another installer or a build put this program where it is.
    pub install_dir: Option<PathBuf>,
    /// The program recovery commands name: the installed one, or the one this
    /// host was started from.
    pub executable: PathBuf,
    pub launch: LaunchSpec,
}

impl UpdateContext {
    /// Any installation can restart using the program at its own path;
    /// only a standalone one can also replace its files with a release. The
    /// launch to replay is filled in when the Web hands an update over.
    pub(crate) fn for_running_program(home: &HomeLayout) -> Result<Self> {
        let executable =
            std::env::current_exe().context("could not resolve the CCCC executable")?;
        Ok(
            match crate::commands::update::standalone_install_dir(&executable) {
                Ok(install_dir) => Self::for_installation(home, install_dir),
                Err(_) => Self {
                    home: home.clone(),
                    install_dir: None,
                    executable,
                    launch: LaunchSpec::default(),
                },
            },
        )
    }

    fn for_installation(home: &HomeLayout, install_dir: PathBuf) -> Self {
        Self {
            home: home.clone(),
            executable: install_dir.join(PROGRAM),
            install_dir: Some(install_dir),
            launch: LaunchSpec::default(),
        }
    }

    /// The standalone installation a release replaces.
    fn release_dir(&self) -> Result<&Path> {
        self.install_dir
            .as_deref()
            .context("this CCCC was not installed by the CCCC installer")
    }
}

/// A prepared update: a staged and checked release holding the install lock,
/// or a checked program at the path the host was started from.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub transaction: Transaction,
    pub version: String,
    pub mode: UpdateMode,
    pub target: BuildIdentity,
    /// What the same self-check that named `target` declared: a final stop
    /// that keeps agents is checked against these, never against another
    /// check's.
    pub capabilities: UpdateCapabilities,
    pub source: Source,
}

impl Prepared {
    /// The program the relay starts.
    pub(crate) fn program(&self) -> PathBuf {
        match &self.source {
            Source::Release { install_dir } => install_dir.join(PROGRAM),
            Source::Local { program, .. } => program.clone(),
        }
    }

    pub(crate) fn is_local(&self) -> bool {
        matches!(self.source, Source::Local { .. })
    }

    /// What a stop that keeps agents is checked against: this build, with what
    /// its own self-check declared.
    pub(crate) fn candidate(&self) -> UpdateCandidate {
        UpdateCandidate {
            build: self.target.clone(),
            capabilities: self.capabilities.clone(),
        }
    }

    /// What this is, for the lines that report it.
    pub(crate) fn what(&self) -> String {
        if self.is_local() {
            format!("restart CCCC {}", self.version)
        } else {
            format!("update to CCCC {}", self.version)
        }
    }

    /// What did not happen when this did not start.
    pub(crate) fn unchanged(&self) -> &'static str {
        if self.is_local() {
            "CCCC was not restarted"
        } else {
            "CCCC was not updated"
        }
    }

    /// What the terminal interface says while this replaces the process.
    pub(crate) fn notice(&self) -> String {
        // What is being attempted: whether agents were kept is known only once
        // CCCC is back.
        let agents = match self.mode {
            UpdateMode::Keep => "trying to keep its agents running",
            UpdateMode::Restart => "restarting its agents",
        };
        if self.is_local() {
            format!(
                "Restarting CCCC {} and {agents}. CCCC starts again here.",
                self.version
            )
        } else {
            format!(
                "Updating CCCC to {}: {agents}, then CCCC starts again here.",
                self.version
            )
        }
    }
}

mod coordinator;
mod reconcile;
mod recovery;
mod relay;
mod staging;

pub(crate) use coordinator::{Coordinator, forced_exit_update_hint};
pub(crate) use reconcile::{agents_line, confirm, name_refusals};
pub(crate) use recovery::{Resumed, recover, recover_local_before_start, resume};
#[cfg(unix)]
pub(crate) use relay::relay;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
pub(crate) use relay::{ApplyOutcome, Relay, abort_unapplied, apply, write_relay};
pub(crate) use relay::{
    Handoff, KeepingStop, arm, keep_refused, record_not_started, record_result, recovery_command,
    refusal_text, request_keeping_stop,
};
pub(crate) use staging::self_check;

use coordinator::rejection;
use relay::write_last;
use staging::{PrepareFailure, prepare, prepare_local, run_phase, undo};

#[cfg(test)]
use coordinator::{Slot, release_version, settle_preparation, unless_abandoned};
#[cfg(test)]
use reconcile::{Reconciled, first_look, observe_deadline, reconcile};
#[cfg(test)]
use relay::relay_receipt;
#[cfg(test)]
use staging::{PhaseRun, check_installer};

#[cfg(test)]
#[path = "../update_host_tests.rs"]
mod tests;
