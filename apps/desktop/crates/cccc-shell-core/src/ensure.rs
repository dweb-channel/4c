//! Starting the daemon when its Web UI is not already answering.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{DaemonConfig, WebLocator, WebTarget, probe_web_ui};

/// Readiness probe used by [`ensure_daemon_with`].
pub trait DaemonProbe {
    /// Return whether the Web UI on `port` is ready.
    fn is_ready(&self, port: u16) -> bool;
}

impl<F> DaemonProbe for F
where
    F: Fn(u16) -> bool,
{
    fn is_ready(&self, port: u16) -> bool {
        self(port)
    }
}

/// Production readiness probe backed by [`probe_web_ui`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TcpDaemonProbe;

impl DaemonProbe for TcpDaemonProbe {
    fn is_ready(&self, port: u16) -> bool {
        probe_web_ui(port)
    }
}

/// A spawned daemon process whose exit can be observed without blocking.
pub trait SpawnedDaemon {
    /// Return the exit status description if the process has exited.
    ///
    /// Observing the exit also reaps the process on Unix, so a daemon
    /// that died during startup does not linger as a zombie.
    fn try_exit(&mut self) -> io::Result<Option<String>>;
}

impl SpawnedDaemon for Child {
    fn try_exit(&mut self) -> io::Result<Option<String>> {
        Ok(self.try_wait()?.map(|status| status.to_string()))
    }
}

/// Process spawner used by [`ensure_daemon_with`].
pub trait DaemonSpawner {
    /// Handle returned for a spawned daemon.
    type Child: SpawnedDaemon;

    /// Spawn `binary --headless`.
    fn spawn(&self, binary: &Path) -> io::Result<Self::Child>;
}

impl<F, T> DaemonSpawner for F
where
    F: Fn(&Path) -> io::Result<T>,
    T: SpawnedDaemon,
{
    type Child = T;

    fn spawn(&self, binary: &Path) -> io::Result<Self::Child> {
        self(binary)
    }
}

/// Production spawner for `cccc --headless`.
///
/// The child is detached from the shell's process group and console so
/// closing the shell does not stop the daemon. Without a log path the
/// standard streams are closed, because the daemon owns its own logs and
/// runtime state; with one, stdout and stderr go to that file (truncated
/// per spawn) so an early crash leaves its reason behind.
#[derive(Clone, Debug)]
pub struct ProcessSpawner {
    port: u16,
    log: Option<PathBuf>,
}

impl ProcessSpawner {
    /// Create a spawner that passes `port` to the daemon through
    /// `CCCC_WEB_PORT`.
    pub fn new(port: u16) -> Self {
        Self { port, log: None }
    }

    /// Send the daemon's stdout and stderr to `path`.
    pub fn with_log(mut self, path: impl Into<PathBuf>) -> Self {
        self.log = Some(path.into());
        self
    }

    fn output(&self) -> (Stdio, Stdio) {
        let opened = self.log.as_deref().and_then(|path| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok()?;
            }
            let file = std::fs::File::create(path).ok()?;
            let copy = file.try_clone().ok()?;
            Some((Stdio::from(file), Stdio::from(copy)))
        });
        opened.unwrap_or_else(|| (Stdio::null(), Stdio::null()))
    }
}

impl DaemonSpawner for ProcessSpawner {
    type Child = Child;

    fn spawn(&self, binary: &Path) -> io::Result<Self::Child> {
        let (stdout, stderr) = self.output();
        background_command(binary)
            .arg("--headless")
            .env("CCCC_WEB_PORT", self.port.to_string())
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
    }
}

/// The last `max_bytes` of a log file as text, starting at a line
/// boundary, or `None` when it is missing or empty.
pub fn read_log_tail(path: &Path, max_bytes: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let start = length.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(max_bytes).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = if start > 0 {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        &text
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Stop the daemon with `binary daemon stop --keep-agents`, waiting at
/// most `timeout`. Running agents keep running. Returns whether the
/// command reported success.
pub fn stop_daemon_keeping_agents(binary: &Path, timeout: Duration) -> io::Result<bool> {
    let mut child = background_command(binary)
        .args(["daemon", "stop", "--keep-agents"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "daemon stop did not finish in time",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Clock used while waiting for a spawned daemon to become ready.
pub trait Clock {
    /// Current monotonic time.
    fn now(&self) -> Instant;

    /// Sleep for `duration`.
    fn sleep(&self, duration: Duration);
}

/// Production clock backed by [`Instant`] and [`std::thread::sleep`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Result of ensuring that the daemon Web UI is ready.
#[derive(Debug)]
pub enum EnsureOutcome<C> {
    /// The Web UI was already answering; no process was spawned.
    AlreadyRunning,
    /// The shell spawned the daemon and the Web UI became ready.
    ///
    /// Dropping the child handle does not kill the daemon.
    Spawned(C),
}

/// Failure to make the daemon Web UI ready.
#[derive(Debug)]
pub enum EnsureError {
    /// The daemon executable could not be spawned.
    Spawn {
        /// Executable that was attempted.
        binary: PathBuf,
        /// Operating-system spawn error.
        source: io::Error,
    },
    /// The spawned daemon exited before its Web UI became ready.
    ///
    /// This fails fast instead of probing for the full timeout: a daemon
    /// that lost the home-lock race, found the port taken, or crashed on
    /// startup will never answer.
    Exited {
        /// Executable that was spawned.
        binary: PathBuf,
        /// Port that was probed.
        port: u16,
        /// Exit status description.
        status: String,
    },
    /// The daemon was spawned, but its Web UI did not become ready in time.
    ///
    /// The daemon is not killed on timeout; it may still finish starting,
    /// and stopping it could interrupt agents.
    TimedOut {
        /// Executable that was spawned.
        binary: PathBuf,
        /// Port that was probed.
        port: u16,
        /// Wait budget that elapsed.
        timeout: Duration,
    },
}

impl fmt::Display for EnsureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { binary, source } => {
                write!(
                    formatter,
                    "failed to spawn {} --headless: {source}",
                    binary.display()
                )
            }
            Self::Exited {
                binary,
                port,
                status,
            } => write!(
                formatter,
                "daemon spawned from {} exited ({status}) before its Web UI answered on 127.0.0.1:{port}",
                binary.display()
            ),
            Self::TimedOut {
                binary,
                port,
                timeout,
            } => write!(
                formatter,
                "daemon spawned from {} but Web UI did not answer on 127.0.0.1:{port} within {}s",
                binary.display(),
                timeout.as_secs_f64()
            ),
        }
    }
}

impl Error for EnsureError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Spawn { source, .. } => Some(source),
            Self::Exited { .. } | Self::TimedOut { .. } => None,
        }
    }
}

/// Ensure the daemon Web UI is ready, spawning `binary --headless` if needed.
pub fn ensure_daemon(
    config: &DaemonConfig,
    binary: &Path,
) -> Result<EnsureOutcome<Child>, EnsureError> {
    ensure_daemon_with(
        config,
        binary,
        &TcpDaemonProbe,
        &ProcessSpawner::new(config.port),
        &SystemClock,
    )
}

/// Ensure the daemon Web UI is ready using injected probe, spawner, and clock.
///
/// If the initial probe succeeds, no process is spawned. Otherwise the
/// daemon is spawned once and probed until it becomes ready or
/// `config.ready_timeout` elapses.
pub fn ensure_daemon_with<P, S, C>(
    config: &DaemonConfig,
    binary: &Path,
    probe: &P,
    spawner: &S,
    clock: &C,
) -> Result<EnsureOutcome<S::Child>, EnsureError>
where
    P: DaemonProbe,
    S: DaemonSpawner,
    C: Clock,
{
    ensure_until_ready(
        config,
        binary,
        || probe.is_ready(config.port).then_some(()),
        spawner,
        clock,
    )
    .map(|(outcome, ())| outcome)
}

/// Where [`ensure_daemon_located`] found the Web UI.
#[derive(Debug)]
pub struct Located<C> {
    /// Whether a daemon was already answering or this call spawned one.
    pub outcome: EnsureOutcome<C>,
    /// The address that answered.
    pub target: WebTarget,
}

/// Ensure the daemon Web UI is ready wherever the daemon actually binds.
///
/// Like [`ensure_daemon`], but each probe round re-reads the binding the
/// daemon recorded (see [`WebLocator`]), so a saved custom Web Access
/// host/port is followed, including one the freshly spawned daemon picks.
/// When `log` is given the spawned daemon's stdout and stderr go there,
/// so a startup crash leaves its reason behind.
pub fn ensure_daemon_located(
    config: &DaemonConfig,
    locator: &WebLocator,
    binary: &Path,
    log: Option<&Path>,
) -> Result<Located<Child>, EnsureError> {
    let mut spawner = ProcessSpawner::new(config.port);
    if let Some(log) = log {
        spawner = spawner.with_log(log);
    }
    ensure_until_ready(
        config,
        binary,
        || find_ready_target(locator, &crate::probe_target),
        &spawner,
        &SystemClock,
    )
    .map(|(outcome, target)| Located { outcome, target })
}

/// The first of `locator`'s candidates that answers as the 4C Web UI.
pub fn find_ready_target(
    locator: &WebLocator,
    probe: &dyn Fn(&WebTarget) -> bool,
) -> Option<WebTarget> {
    locator
        .candidates()
        .into_iter()
        .find(|target| probe(target))
}

fn ensure_until_ready<T, R, S, C>(
    config: &DaemonConfig,
    binary: &Path,
    ready: R,
    spawner: &S,
    clock: &C,
) -> Result<(EnsureOutcome<S::Child>, T), EnsureError>
where
    R: Fn() -> Option<T>,
    S: DaemonSpawner,
    C: Clock,
{
    if let Some(found) = ready() {
        return Ok((EnsureOutcome::AlreadyRunning, found));
    }

    let mut child = spawner.spawn(binary).map_err(|source| EnsureError::Spawn {
        binary: binary.to_path_buf(),
        source,
    })?;

    let started = clock.now();
    let poll_interval = config.poll_interval.max(Duration::from_millis(1));
    loop {
        if let Some(found) = ready() {
            return Ok((EnsureOutcome::Spawned(child), found));
        }

        let exit = match child.try_exit() {
            Ok(exit) => exit,
            // Waiting itself failed; the child state is unknowable, so
            // fail fast with that fact instead of probing to the timeout.
            Err(error) => Some(format!("wait failed: {error}")),
        };
        if let Some(status) = exit {
            // Two shells racing to start the daemon: the loser exits on
            // the home lock while the winner's Web UI comes up. That is
            // success, not a startup failure.
            if let Some(found) = ready() {
                return Ok((EnsureOutcome::AlreadyRunning, found));
            }
            return Err(EnsureError::Exited {
                binary: binary.to_path_buf(),
                port: config.port,
                status,
            });
        }

        let elapsed = clock.now().saturating_duration_since(started);
        if elapsed >= config.ready_timeout {
            return Err(EnsureError::TimedOut {
                binary: binary.to_path_buf(),
                port: config.port,
                timeout: config.ready_timeout,
            });
        }

        clock.sleep(poll_interval.min(config.ready_timeout - elapsed));
    }
}

#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[expect(
    clippy::disallowed_methods,
    reason = "the shell owns this detached daemon launch and applies the background process policy here"
)]
fn background_command(program: &Path) -> Command {
    let mut command = Command::new(program);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    struct ManualClock {
        now: Cell<Instant>,
        sleeps: RefCell<Vec<Duration>>,
    }

    impl ManualClock {
        fn new() -> Self {
            Self {
                now: Cell::new(Instant::now()),
                sleeps: RefCell::new(Vec::new()),
            }
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            self.now.get()
        }

        fn sleep(&self, duration: Duration) {
            self.sleeps.borrow_mut().push(duration);
            self.now.set(
                self.now
                    .get()
                    .checked_add(duration)
                    .expect("manual clock advance"),
            );
        }
    }

    #[derive(Debug)]
    struct FakeChild {
        exit_status: Option<String>,
        wait_error: bool,
    }

    impl FakeChild {
        fn running() -> Self {
            Self {
                exit_status: None,
                wait_error: false,
            }
        }

        fn exited(status: &str) -> Self {
            Self {
                exit_status: Some(status.to_owned()),
                wait_error: false,
            }
        }
    }

    impl SpawnedDaemon for FakeChild {
        fn try_exit(&mut self) -> io::Result<Option<String>> {
            if self.wait_error {
                return Err(io::Error::other("wait exploded"));
            }
            Ok(self.exit_status.clone())
        }
    }

    fn config(timeout: Duration, poll_interval: Duration) -> DaemonConfig {
        DaemonConfig {
            port: 9001,
            ready_timeout: timeout,
            poll_interval,
        }
    }

    #[test]
    fn already_running_daemon_is_not_spawned_again() {
        let probe = |port| {
            assert_eq!(port, 9001);
            true
        };
        let spawn_calls = Cell::new(0);
        let spawner = |_: &Path| -> io::Result<FakeChild> {
            spawn_calls.set(spawn_calls.get() + 1);
            Ok(FakeChild::running())
        };
        let clock = ManualClock::new();

        let outcome = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect("already running outcome");

        assert!(matches!(outcome, EnsureOutcome::AlreadyRunning));
        assert_eq!(spawn_calls.get(), 0);
        assert!(clock.sleeps.borrow().is_empty());
    }

    #[test]
    fn spawned_daemon_is_polled_until_ready() {
        let responses = RefCell::new(VecDeque::from([false, false, false, true]));
        let probe = |port| {
            assert_eq!(port, 9001);
            responses.borrow_mut().pop_front().expect("probe response")
        };
        let spawned_binary = RefCell::new(None);
        let spawner = |binary: &Path| -> io::Result<FakeChild> {
            *spawned_binary.borrow_mut() = Some(binary.to_path_buf());
            Ok(FakeChild::running())
        };
        let clock = ManualClock::new();

        let outcome = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect("spawned outcome");

        assert!(matches!(
            outcome,
            EnsureOutcome::Spawned(FakeChild {
                exit_status: None,
                wait_error: false
            })
        ));
        assert_eq!(
            spawned_binary.borrow().as_deref(),
            Some(Path::new("/opt/4c/cccc"))
        );
        assert_eq!(
            clock.sleeps.borrow().as_slice(),
            [Duration::from_millis(250), Duration::from_millis(250)]
        );
    }

    #[test]
    fn wait_ready_times_out_without_oversleeping() {
        let probe_calls = Cell::new(0);
        let probe = |_| {
            probe_calls.set(probe_calls.get() + 1);
            false
        };
        let spawner = |_: &Path| -> io::Result<FakeChild> { Ok(FakeChild::running()) };
        let clock = ManualClock::new();

        let error = ensure_daemon_with(
            &config(Duration::from_secs(1), Duration::from_millis(300)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect_err("timeout error");

        assert!(matches!(
            error,
            EnsureError::TimedOut {
                port: 9001,
                timeout,
                ..
            } if timeout == Duration::from_secs(1)
        ));
        assert_eq!(
            clock.sleeps.borrow().as_slice(),
            [
                Duration::from_millis(300),
                Duration::from_millis(300),
                Duration::from_millis(300),
                Duration::from_millis(100),
            ]
        );
        // One initial probe, one immediately after spawn, and one after
        // each sleep including the final deadline probe.
        assert_eq!(probe_calls.get(), 6);
    }

    #[test]
    fn exited_daemon_fails_fast_instead_of_waiting_out_the_timeout() {
        let probe = |_| false;
        let spawner =
            |_: &Path| -> io::Result<FakeChild> { Ok(FakeChild::exited("exit status: 1")) };
        let clock = ManualClock::new();

        let error = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect_err("exited error");

        assert!(matches!(error, EnsureError::Exited { port: 9001, .. }));
        assert!(error.to_string().contains("exit status: 1"));
        assert!(clock.sleeps.borrow().is_empty());
    }

    #[test]
    fn exited_loser_of_a_startup_race_is_already_running() {
        // Initial probe down, post-spawn probe down, then the winner's
        // Web UI answers after our child exits on the home lock.
        let responses = RefCell::new(VecDeque::from([false, false, true]));
        let probe = |_| responses.borrow_mut().pop_front().expect("probe response");
        let spawner =
            |_: &Path| -> io::Result<FakeChild> { Ok(FakeChild::exited("exit status: 1")) };
        let clock = ManualClock::new();

        let outcome = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect("race outcome");

        assert!(matches!(outcome, EnsureOutcome::AlreadyRunning));
        assert!(clock.sleeps.borrow().is_empty());
    }

    #[test]
    fn wait_failure_fails_fast_instead_of_probing_to_timeout() {
        let probe = |_| false;
        let spawner = |_: &Path| -> io::Result<FakeChild> {
            Ok(FakeChild {
                exit_status: None,
                wait_error: true,
            })
        };
        let clock = ManualClock::new();

        let error = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/opt/4c/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect_err("wait failure error");

        assert!(matches!(error, EnsureError::Exited { .. }));
        assert!(error.to_string().contains("wait failed: wait exploded"));
        assert!(clock.sleeps.borrow().is_empty());
    }

    #[test]
    fn spawn_failure_names_binary_and_preserves_source() {
        let probe = |_| false;
        let spawner = |_: &Path| -> io::Result<FakeChild> {
            Err(io::Error::new(io::ErrorKind::NotFound, "missing binary"))
        };
        let clock = ManualClock::new();

        let error = ensure_daemon_with(
            &config(Duration::from_secs(30), Duration::from_millis(250)),
            Path::new("/missing/cccc"),
            &probe,
            &spawner,
            &clock,
        )
        .expect_err("spawn error");

        assert_eq!(
            error.to_string(),
            "failed to spawn /missing/cccc --headless: missing binary"
        );
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("missing binary")
        );
        assert!(clock.sleeps.borrow().is_empty());
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cccc-shell-core-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn ready_target_follows_the_first_answering_candidate() {
        let home = scratch_dir("ready-target");
        std::fs::create_dir_all(home.join("daemon")).expect("daemon dir");
        std::fs::write(
            home.join("daemon").join("web_runtime.json"),
            br#"{"host":"0.0.0.0","port":9400}"#,
        )
        .expect("record");
        let locator = WebLocator::new(Some(home.clone()), &DaemonConfig::new(8848));

        let saved_port_answers = |target: &WebTarget| target.port == 9400;
        assert_eq!(
            find_ready_target(&locator, &saved_port_answers),
            Some(WebTarget::loopback(9400))
        );
        let only_fallback_answers = |target: &WebTarget| target.port == 8848;
        assert_eq!(
            find_ready_target(&locator, &only_fallback_answers),
            Some(WebTarget::loopback(8848))
        );
        assert_eq!(find_ready_target(&locator, &|_: &WebTarget| false), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn log_tail_starts_at_a_line_boundary() {
        let dir = scratch_dir("log-tail");
        let log = dir.join("daemon.log");
        assert_eq!(read_log_tail(&log, 64), None);
        std::fs::write(&log, "first line\nsecond line\nthird line\n").expect("log");
        assert_eq!(
            read_log_tail(&log, 1024).as_deref(),
            Some("first line\nsecond line\nthird line")
        );
        assert_eq!(read_log_tail(&log, 15).as_deref(), Some("third line"));
        std::fs::write(&log, "\n\n").expect("log");
        assert_eq!(read_log_tail(&log, 64), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn spawned_process_output_is_captured_in_the_log() {
        let dir = scratch_dir("spawn-log");
        let log = dir.join("logs").join("daemon.log");
        // A stand-in daemon that writes to both streams and crashes during
        // startup. A script keeps the output identical on every platform
        // (system shells word their own errors differently).
        let daemon = dir.join("fake-daemon");
        std::fs::write(
            &daemon,
            "#!/bin/sh\necho \"started with $1 port $CCCC_WEB_PORT\"\necho 'fatal: home lock busy' >&2\nexit 3\n",
        )
        .expect("script");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o755))
                .expect("chmod");
        }
        let spawner = ProcessSpawner::new(8848).with_log(&log);
        // Linux can briefly report ETXTBSY for a script just written while
        // another test thread forks; retry instead of flaking.
        let mut attempts = 0;
        let mut child = loop {
            match spawner.spawn(&daemon) {
                Err(error)
                    if error.kind() == io::ErrorKind::ExecutableFileBusy && attempts < 20 =>
                {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                result => break result.expect("spawn"),
            }
        };
        let status = child.wait().expect("wait");
        assert_eq!(status.code(), Some(3));
        let tail = read_log_tail(&log, 4096).expect("log tail");
        assert!(tail.contains("started with --headless port 8848"), "{tail}");
        assert!(tail.contains("fatal: home lock busy"), "{tail}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
