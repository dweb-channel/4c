#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

//! 4C desktop shell.
//!
//! The shell is a launcher, native window, and updater around the existing
//! daemon Web UI. It does not reimplement the UI: once
//! [`cccc_shell_core::ensure_daemon_located`] reports that the Web UI is
//! ready, the window navigates to the daemon URL.
//!
//! Closing the shell does not kill the daemon. Agents keep working after
//! the window closes; stopping 4C entirely must remain an explicit action.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cccc_shell_core::branding::{Branding, fetch_app_icon, fetch_branding};
use cccc_shell_core::navigation::{TopLevelPolicy, top_level_policy};
use cccc_shell_core::{
    BinarySource, DaemonConfig, DiscoveredBinary, EnsureError, EnsureOutcome, Located, WebLocator,
    WebTarget, daemon_is_outdated, discover_binary_from_env, ensure_daemon_located,
    find_ready_target, probe_target, read_log_tail, stop_daemon_keeping_agents,
};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;

const MAIN_WINDOW_LABEL: &str = "main";
const DEFAULT_TITLE: &str = "4C";
const SHELL_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Update checks run on startup and then at this interval: frequent enough
/// that a long-running shell picks up releases the same day, rare enough
/// not to hammer GitHub Releases. It is a product cadence, not a workflow
/// threshold; nothing user-visible depends on the exact value.
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// How often the fallback page re-probes after a failed startup, so a
/// daemon that finishes starting late (or is started manually) still
/// replaces the error page without a shell restart.
const RECOVERY_PROBE_INTERVAL: Duration = Duration::from_secs(2);
/// Branding is re-read this often (and immediately when the window gains
/// focus). One loopback GET of a tiny JSON document; the icon is fetched
/// only when the branding revision changes.
const BRANDING_POLL_INTERVAL: Duration = Duration::from_secs(5);
/// The window starts hidden so the empty webview never flashes; it is shown
/// as soon as the fallback page has loaded, or after this at the latest.
const SHOW_WINDOW_FALLBACK: Duration = Duration::from_millis(1500);
const DAEMON_STOP_TIMEOUT: Duration = Duration::from_secs(30);
/// Daemon output kept for the startup error page.
const LOG_TAIL_BYTES: u64 = 2048;
const UPDATE_READY_EVENT: &str = "cccc://update-ready";
/// Placeholder in `tauri.conf.json` until the maintainer generates the
/// minisign keypair. While it is in place the update checker stays off:
/// the placeholder can never verify a signature, so checking would only
/// download installers that are then rejected.
const PLACEHOLDER_UPDATER_PUBKEY: &str = "PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY";

struct ShellState {
    installed_update_version: Mutex<Option<String>>,
    /// The Web UI address the window may show; read by the navigation
    /// policy, so it is shared with the window builder.
    target: Arc<Mutex<Option<WebTarget>>>,
    /// URL of the bundled fallback page, recorded when the window is built.
    fallback_url: Mutex<Option<Url>>,
    /// One starter (and its recovery watcher) at a time; a Dock reopen or
    /// second launch while one runs must not stack probing threads.
    starter_running: AtomicBool,
    starter_rerun: AtomicBool,
    /// Last top-level page the policy allowed, to return to after a link
    /// is handed to the system browser.
    last_allowed_url: Mutex<Option<Url>>,
    branding_started: AtomicBool,
    branding_wake: Mutex<Option<Sender<()>>>,
    /// The outdated-daemon prompt is offered once per daemon start.
    version_prompted_for: Mutex<Option<String>>,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            installed_update_version: Mutex::new(None),
            target: Arc::new(Mutex::new(None)),
            fallback_url: Mutex::new(None),
            starter_running: AtomicBool::new(false),
            starter_rerun: AtomicBool::new(false),
            last_allowed_url: Mutex::new(None),
            branding_started: AtomicBool::new(false),
            branding_wake: Mutex::new(None),
            version_prompted_for: Mutex::new(None),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Clears `starter_running` however the starter thread ends, then runs the
/// starter once more if a request arrived meanwhile (for example a window
/// recreated just as a recovery watcher gave up on the old one).
struct StarterGuard(AppHandle);

impl Drop for StarterGuard {
    fn drop(&mut self) {
        let state = self.0.state::<ShellState>();
        state.starter_running.store(false, Ordering::Release);
        if state.starter_rerun.swap(false, Ordering::AcqRel)
            && self.0.get_webview_window(MAIN_WINDOW_LABEL).is_some()
        {
            spawn_daemon_starter(self.0.clone());
        }
    }
}

fn daemon_log_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_log_dir()
        .ok()
        .map(|dir| dir.join("daemon-spawn.log"))
}

fn spawn_daemon_starter(app: AppHandle) {
    let state = app.state::<ShellState>();
    // Request first, then try to take the run: a starter finishing in
    // between either sees the request in its guard or loses the race to us,
    // so a request is never stranded.
    state.starter_rerun.store(true, Ordering::Release);
    if state.starter_running.swap(true, Ordering::AcqRel) {
        return;
    }
    state.starter_rerun.store(false, Ordering::Release);
    let config = DaemonConfig::from_env();
    let locator = WebLocator::from_env(&config);
    // Even with no binary to spawn, an already-running daemon may answer;
    // only fail up front when there is nothing to spawn *and* nothing
    // answering, which the starter thread decides after probing.
    let binary = discover_binary_from_env();
    match &binary {
        Some(binary) => eprintln!(
            "4C desktop shell: using daemon binary {} ({:?})",
            binary.path.display(),
            binary.source
        ),
        None => eprintln!("4C desktop shell: no cccc binary found to spawn"),
    }
    let log_path = daemon_log_path(&app);

    // A plain thread: the whole start sequence is blocking I/O and
    // sleeps, so it should not occupy an async runtime worker.
    std::thread::spawn(move || {
        let _guard = StarterGuard(app.clone());
        let result = match &binary {
            Some(binary) => {
                ensure_daemon_located(&config, &locator, &binary.path, log_path.as_deref())
            }
            None => match find_ready_target(&locator, &probe_target) {
                Some(target) => Ok(Located {
                    outcome: EnsureOutcome::AlreadyRunning,
                    target,
                }),
                None => Err(EnsureError::Spawn {
                    binary: "cccc".into(),
                    source: std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "no cccc binary found next to the shell, in ~/.local/bin, or on PATH; install 4C or set CCCC_BIN",
                    ),
                }),
            },
        };

        match result {
            Ok(Located { outcome, target }) => {
                let already_running = matches!(outcome, EnsureOutcome::AlreadyRunning);
                if let EnsureOutcome::Spawned(mut child) = outcome {
                    let pid = child.id();
                    eprintln!("4C desktop shell: spawned daemon process {pid}");
                    // Reap the child if it exits while the shell is running.
                    // Waiting does not own the daemon lifetime: if the shell
                    // exits first, this thread disappears and the detached
                    // daemon keeps running.
                    std::thread::spawn(move || match child.wait() {
                        Ok(status) => {
                            eprintln!(
                                "4C desktop shell: daemon process {pid} exited with {status}"
                            );
                        }
                        Err(error) => {
                            eprintln!(
                                "4C desktop shell: failed waiting for daemon process {pid}: {error}"
                            );
                        }
                    });
                }
                on_web_ui_ready(&app, &target);
                if already_running {
                    check_daemon_version(&app, &locator, &target, binary.as_ref());
                }
            }
            Err(error) => {
                eprintln!("4C desktop shell: {error}");
                let mut message = error.to_string();
                if let Some(tail) = log_path
                    .as_deref()
                    .and_then(|path| read_log_tail(path, LOG_TAIL_BYTES))
                {
                    message.push_str("\n\nDaemon output:\n");
                    message.push_str(&tail);
                }
                show_fallback_error(&app, &message);
                run_recovery_watcher(&app, &locator);
            }
        }
    });
}

/// After a failed startup, keep probing and navigate as soon as the daemon
/// answers. Covers a daemon that needed longer than the ready timeout and
/// one the user starts manually after fixing the reported problem; without
/// this the error page is a dead end. Ends when the window goes away.
fn run_recovery_watcher(app: &AppHandle, locator: &WebLocator) {
    loop {
        std::thread::sleep(RECOVERY_PROBE_INTERVAL);
        if app.get_webview_window(MAIN_WINDOW_LABEL).is_none() {
            return;
        }
        if let Some(target) = find_ready_target(locator, &probe_target) {
            on_web_ui_ready(app, &target);
            return;
        }
    }
}

fn on_web_ui_ready(app: &AppHandle, target: &WebTarget) {
    let state = app.state::<ShellState>();
    *lock(&state.target) = Some(target.clone());
    navigate_to(app, &target.web_url());
    start_branding_watcher(app);
    wake_branding_watcher(app);
}

fn navigate_to(app: &AppHandle, url: &str) {
    let url = match url.parse::<Url>() {
        Ok(url) => url,
        Err(error) => {
            eprintln!("4C desktop shell: invalid URL {url}: {error}");
            return;
        }
    };
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        eprintln!("4C desktop shell: main window is unavailable");
        return;
    };
    if let Err(error) = window.navigate(url) {
        eprintln!("4C desktop shell: failed to open Web UI: {error}");
    }
}

fn show_fallback_error(app: &AppHandle, message: &str) {
    // The message is JSON-encoded before interpolation, so quotes or
    // markup in a binary path or OS error cannot break out of the string
    // literal. Setting textContent (not innerHTML) keeps it inert anyway.
    let encoded = serde_json::to_string(message)
        .unwrap_or_else(|_| "\"The 4C daemon could not be started.\"".to_owned());
    // The element guard keeps a late retry from writing into the daemon
    // Web UI if the recovery watcher navigated there in the meantime: only
    // the bundled fallback page has a #status element marked for the shell.
    let script = format!(
        "(() => {{ const status = document.querySelector('#status[data-shell-fallback]'); \
         if (status) {{ status.textContent = {encoded}; status.classList.add('error'); }} }})()"
    );
    // Startup can fail before the fallback page has loaded, in which case
    // the first eval lands on a document without #status and is lost.
    // Re-applying the same text is idempotent, so retry briefly.
    let app = app.clone();
    std::thread::spawn(move || {
        for attempt in 0..10 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(300));
            }
            let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
                continue;
            };
            if let Err(error) = window.eval(script.clone()) {
                eprintln!("4C desktop shell: failed to show startup error: {error}");
            }
        }
    });
}

/// After a shell update the daemon that is already running may be older
/// than the shell. Offer a controlled restart onto the bundled daemon.
///
/// Only a bundled sidecar is known to match the shell's version; with a
/// daemon from PATH or `CCCC_BIN` (development) a restart could start the
/// same old version again, so the mismatch is only logged.
fn check_daemon_version(
    app: &AppHandle,
    locator: &WebLocator,
    target: &WebTarget,
    binary: Option<&DiscoveredBinary>,
) {
    let Some(live) = locator.live() else {
        return;
    };
    // The record must describe the daemon that answered; a stale record
    // from an earlier start says nothing about it.
    if &live.target != target || !daemon_is_outdated(live.version.as_deref(), SHELL_VERSION) {
        return;
    }
    let daemon_version = live.version.as_deref().unwrap_or("an older version");
    eprintln!("4C desktop shell: daemon is {daemon_version}, shell is {SHELL_VERSION}");
    let Some(binary) = binary.filter(|binary| binary.source == BinarySource::Sidecar) else {
        return;
    };
    {
        let state = app.state::<ShellState>();
        let mut prompted = lock(&state.version_prompted_for);
        let key = live.runtime_id.clone().unwrap_or_default();
        if prompted.as_deref() == Some(key.as_str()) {
            return;
        }
        *prompted = Some(key);
    }
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let message = format!(
        "The running 4C daemon is {daemon_version}, but this app is {SHELL_VERSION}. Restart the daemon now to finish the update? Agents keep running."
    );
    let Ok(encoded) = serde_json::to_string(&message) else {
        return;
    };
    let restart_app = app.clone();
    let binary_path = binary.path.clone();
    let result = window.eval_with_callback(format!("window.confirm({encoded})"), move |result| {
        if result == "true" {
            restart_daemon(restart_app.clone(), binary_path.clone());
        }
    });
    if let Err(error) = result {
        eprintln!("4C desktop shell: failed to show daemon restart prompt: {error}");
    }
}

fn restart_daemon(app: AppHandle, binary: PathBuf) {
    std::thread::spawn(move || {
        let failure = match stop_daemon_keeping_agents(&binary, DAEMON_STOP_TIMEOUT) {
            Ok(true) => None,
            // Daemons from before `--keep-agents` answer it with
            // `unknown_op` and keep running; say so instead of silently
            // landing back on the old Web UI.
            Ok(false) => Some(
                "The running 4C daemon could not be stopped while keeping agents running; it may be too old to support that. Stop it with `cccc daemon stop` when your agents can be interrupted, then reopen 4C.".to_owned(),
            ),
            Err(error) => Some(format!(
                "Stopping the running 4C daemon failed: {error}. It is still running; try again later or stop it with `cccc daemon stop`."
            )),
        };
        if let Some(message) = failure {
            eprintln!("4C desktop shell: {message}");
            if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL)
                && let Ok(encoded) = serde_json::to_string(&message)
            {
                let _ = window.eval(format!("window.alert({encoded})"));
            }
            return;
        }
        // Show the local page while the new daemon starts, instead of the
        // daemon page failing to reload.
        let fallback = lock(&app.state::<ShellState>().fallback_url).clone();
        if let Some(fallback) = fallback {
            navigate_to(&app, fallback.as_str());
        }
        spawn_daemon_starter(app);
    });
}

fn start_branding_watcher(app: &AppHandle) {
    let state = app.state::<ShellState>();
    if state.branding_started.swap(true, Ordering::AcqRel) {
        return;
    }
    let (wake, woken) = std::sync::mpsc::channel();
    *lock(&state.branding_wake) = Some(wake);
    let app = app.clone();
    std::thread::spawn(move || run_branding_watcher(&app, &woken));
}

fn wake_branding_watcher(app: &AppHandle) {
    if let Some(wake) = lock(&app.state::<ShellState>().branding_wake).as_ref() {
        let _ = wake.send(());
    }
}

/// Mirror the Web UI branding (product name, app icon) onto the native
/// window, so changing it in Settings changes the window too.
fn run_branding_watcher(app: &AppHandle, woken: &Receiver<()>) {
    let mut applied: Option<(WebTarget, Branding)> = None;
    loop {
        match woken.recv_timeout(BRANDING_POLL_INTERVAL) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Coalesce bursts of focus events into one refresh.
        while woken.try_recv().is_ok() {}
        let Some(target) = lock(&app.state::<ShellState>().target).clone() else {
            continue;
        };
        let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
            // Recreated windows must get the branding again.
            applied = None;
            continue;
        };
        let Ok(branding) = fetch_branding(&target) else {
            continue;
        };
        if applied
            .as_ref()
            .is_some_and(|(seen_target, seen)| seen_target == &target && seen == &branding)
        {
            continue;
        }
        if let Err(error) = window.set_title(branding.window_title(DEFAULT_TITLE)) {
            eprintln!("4C desktop shell: failed to set window title: {error}");
        }
        // Window icons show in the Windows taskbar and on Linux; macOS
        // ignores them and shows the application icon in the Dock instead.
        match fetch_app_icon(&target) {
            Ok(png) => {
                match tauri::image::Image::from_bytes(&png) {
                    Ok(icon) => {
                        if let Err(error) = window.set_icon(icon.to_owned()) {
                            eprintln!("4C desktop shell: failed to set window icon: {error}");
                        }
                    }
                    Err(error) => eprintln!("4C desktop shell: app icon unreadable: {error}"),
                }
                // Without a custom icon the Dock keeps the bundle icon.
                #[cfg(target_os = "macos")]
                dock::set_icon(app, branding.has_custom_icon.then_some(png));
            }
            Err(error) => eprintln!("4C desktop shell: app icon unavailable: {error}"),
        }
        applied = Some((target, branding));
    }
}

fn page_policy(target: &Mutex<Option<WebTarget>>, url: &Url) -> TopLevelPolicy {
    let target = lock(target).clone();
    top_level_policy(
        target.as_ref(),
        url.scheme(),
        url.host_str(),
        url.port_or_known_default(),
    )
}

/// Top-level navigation policy, applied from page-load events.
///
/// Tauri's `on_navigation` hook also fires for iframes on macOS (WKWebView
/// asks for every frame without saying which), so filtering there would
/// break the Web UI's cross-origin frames (Connect remote workbenches,
/// presentation previews). Page-load events report only the main frame on
/// every platform, so the policy acts there: a top-level load that leaves
/// the app is stopped, handed to the system browser, and the window returns
/// to the last page it was allowed to show.
fn on_main_frame_load(window: &tauri::WebviewWindow, url: &Url, event: PageLoadEvent) {
    let app = window.app_handle();
    let state = app.state::<ShellState>();
    let policy = page_policy(&state.target, url);
    match (event, policy) {
        (PageLoadEvent::Finished, TopLevelPolicy::Allow) => {
            *lock(&state.last_allowed_url) = Some(url.clone());
            if !window.is_visible().unwrap_or(true) {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        (_, TopLevelPolicy::Allow) => {}
        (PageLoadEvent::Started, policy) => {
            if policy == TopLevelPolicy::OpenExternally {
                open_externally(app, url);
            }
            // Cancel the pending load while the current page is still
            // alive, so the Web UI keeps its state; if that did not take,
            // navigate back explicitly.
            let _ = window.eval("window.stop()");
            let back = lock(&state.last_allowed_url)
                .clone()
                .or_else(|| lock(&state.fallback_url).clone());
            let app = app.clone();
            let left = url.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
                    return;
                };
                let state = app.state::<ShellState>();
                let current = window.url().ok();
                let still_out = current.as_ref().is_some_and(|current| {
                    current == &left || page_policy(&state.target, current) != TopLevelPolicy::Allow
                });
                if still_out && let Some(back) = back {
                    let _ = window.navigate(back);
                }
            });
        }
        // The stop and the timed check above are only fast paths: if an
        // outside page still committed (stop ignored, or it committed after
        // the check), return as soon as it finishes. It was already handed
        // to the system browser when it started.
        (PageLoadEvent::Finished, _) => {
            let back = lock(&state.last_allowed_url)
                .clone()
                .or_else(|| lock(&state.fallback_url).clone());
            if let Some(back) = back {
                let _ = window.navigate(back);
            }
        }
    }
}

fn open_externally(app: &AppHandle, url: &Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto")
        && let Err(error) = app.opener().open_url(url.as_str(), None::<&str>)
    {
        eprintln!("4C desktop shell: failed to open {url} externally: {error}");
    }
}

/// Check for updates on startup and every six hours.
///
/// Downloads and installation are silent. The only user-visible step is the
/// restart prompt after an update has been installed. The updater verifies
/// the minisign signature against the public key in `tauri.conf.json`
/// before installing anything.
fn spawn_update_checker(app: AppHandle) {
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if pubkey.is_empty() || pubkey == PLACEHOLDER_UPDATER_PUBKEY {
        eprintln!(
            "4C desktop shell: updater disabled until the maintainer replaces the placeholder minisign public key"
        );
        return;
    }
    // A plain thread: the cadence is hours, so there is no reason to park
    // an async blocking-pool thread in a sleep between checks.
    std::thread::spawn(move || {
        loop {
            tauri::async_runtime::block_on(check_for_update(&app));
            std::thread::sleep(UPDATE_CHECK_INTERVAL);
        }
    });
}

async fn check_for_update(app: &AppHandle) {
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(error) => {
            eprintln!("4C desktop shell: updater unavailable: {error}");
            return;
        }
    };

    let update = match updater.check().await {
        Ok(Some(update)) => update,
        Ok(None) => return,
        Err(error) => {
            eprintln!("4C desktop shell: update check failed: {error}");
            return;
        }
    };

    {
        let state = app.state::<ShellState>();
        if lock(&state.installed_update_version).as_deref() == Some(update.version.as_str()) {
            // Already downloaded and installed in this process; do not
            // download again, but do re-offer the restart. Returning
            // silently would make one declined prompt a permanent dead
            // end for this version.
            prompt_to_restart(app, &update.version);
            return;
        }
    }

    eprintln!(
        "4C desktop shell: update available: {} -> {}",
        update.current_version, update.version
    );

    let result = update
        .download_and_install(
            |_chunk, _total| {},
            || eprintln!("4C desktop shell: update downloaded"),
        )
        .await;

    match result {
        Ok(()) => {
            let state = app.state::<ShellState>();
            *lock(&state.installed_update_version) = Some(update.version.clone());
            prompt_to_restart(app, &update.version);
        }
        Err(error) => {
            eprintln!("4C desktop shell: update install failed: {error}");
        }
    }
}

fn prompt_to_restart(app: &AppHandle, version: &str) {
    // After the restart the new shell compares the running daemon's
    // recorded version with its own and offers a controlled daemon restart
    // (see check_daemon_version), so the old Web UI does not linger.
    if let Err(error) = app.emit(UPDATE_READY_EVENT, version) {
        eprintln!("4C desktop shell: failed to emit update-ready event: {error}");
    }

    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        eprintln!("4C desktop shell: 4C {version} is installed; restart the shell to apply it");
        return;
    };

    let message = format!(
        "4C {version} has been downloaded and installed. Restart the desktop shell now to apply it? The daemon and agents will keep running."
    );
    let encoded = serde_json::to_string(&message).unwrap_or_else(|_| {
        "\"A 4C update has been installed. Restart the desktop shell now to apply it?\"".to_owned()
    });
    let restart_app = app.clone();
    let result = window.eval_with_callback(format!("window.confirm({encoded})"), move |result| {
        if result == "true" {
            restart_app.restart();
        }
    });
    if let Err(error) = result {
        eprintln!(
            "4C desktop shell: failed to show restart prompt ({error}); restart the shell to apply 4C {version}"
        );
    }
}

fn create_main_window(app: &AppHandle) -> Result<(), tauri::Error> {
    let new_window_app = app.clone();
    let window =
        WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
            .title(DEFAULT_TITLE)
            .inner_size(1280.0, 800.0)
            .min_inner_size(900.0, 600.0)
            // Hidden until the first page has painted: no blank white frame.
            .visible(false)
            .on_page_load(|window, payload| {
                on_main_frame_load(&window, payload.url(), payload.event());
            })
            // window.open / target=_blank: the shell has one window; links open
            // in the system browser.
            .on_new_window(move |url, _features| {
                open_externally(&new_window_app, &url);
                NewWindowResponse::Deny
            })
            .build()?;
    if let Ok(url) = window.url() {
        *lock(&app.state::<ShellState>().fallback_url) = Some(url);
    }
    // Safety net: never leave the window hidden if the load event is lost.
    let show_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_WINDOW_FALLBACK);
        if let Some(window) = show_app.get_webview_window(MAIN_WINDOW_LABEL)
            && !window.is_visible().unwrap_or(true)
        {
            let _ = window.show();
        }
    });
    Ok(())
}

/// Bring the existing window forward, recreating it (and re-running the
/// starter) when it was closed. Used by Dock reopen and second launches.
fn show_or_recreate_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    match create_main_window(app) {
        Ok(()) => spawn_daemon_starter(app.clone()),
        Err(error) => eprintln!("4C desktop shell: failed to recreate window: {error}"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), tauri::Error> {
    let app = tauri::Builder::default()
        // Must be registered first: a second launch hands over to the
        // running shell instead of opening another window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_or_recreate_window(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(ShellState::default())
        .setup(|app| {
            create_main_window(app.handle())?;
            spawn_daemon_starter(app.handle().clone());
            spawn_update_checker(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())?;

    app.run(|app, event| match event {
        // Returning to the window refreshes branding right away.
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Focused(true),
            ..
        } if label == MAIN_WINDOW_LABEL => wake_branding_watcher(app),
        // macOS keeps the app alive after the last window closes. Without
        // this, clicking the Dock icon afterwards does nothing and the
        // shell is a windowless dead end.
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => show_or_recreate_window(app),
        _ => {}
    });
    Ok(())
}

/// The macOS Dock icon.
///
/// AppKit has no safe binding for `-[NSApplication
/// setApplicationIconImage:]`, so this is the one place the shell uses
/// `unsafe`; the workspace denies it everywhere else.
#[cfg(target_os = "macos")]
mod dock {
    use objc2::rc::Retained;
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    use tauri::AppHandle;

    /// Show `png` as the Dock icon, or restore the bundle icon with `None`.
    pub(super) fn set_icon(app: &AppHandle, png: Option<Vec<u8>>) {
        let result = app.run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let image: Option<Retained<NSImage>> = match png {
                Some(png) => {
                    let data = NSData::with_bytes(&png);
                    match NSImage::initWithData(NSImage::alloc(), &data) {
                        Some(image) => Some(image),
                        // Undecodable data: keep whatever the Dock shows.
                        None => return,
                    }
                }
                None => None,
            };
            let application = NSApplication::sharedApplication(mtm);
            // SAFETY: called on the main thread (proved by `mtm`) with either
            // a valid, retained NSImage or nil, which restores the bundle
            // icon; AppKit retains the image it is given.
            #[expect(
                unsafe_code,
                reason = "AppKit exposes no safe binding for setting the Dock icon"
            )]
            unsafe {
                application.setApplicationIconImage(image.as_deref());
            }
        });
        if let Err(error) = result {
            eprintln!("4C desktop shell: failed to update the Dock icon: {error}");
        }
    }
}
