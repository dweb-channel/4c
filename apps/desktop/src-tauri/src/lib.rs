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

/// Clears `starter_running` however the starter thread ends.
struct StarterGuard(AppHandle);

impl Drop for StarterGuard {
    fn drop(&mut self) {
        self.0
            .state::<ShellState>()
            .starter_running
            .store(false, Ordering::Release);
    }
}

fn daemon_log_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_log_dir()
        .ok()
        .map(|dir| dir.join("daemon-spawn.log"))
}

fn spawn_daemon_starter(app: AppHandle) {
    if app
        .state::<ShellState>()
        .starter_running
        .swap(true, Ordering::AcqRel)
    {
        return;
    }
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
        // Show the local page while the Web UI is down, instead of the
        // daemon page failing to reload.
        let fallback = lock(&app.state::<ShellState>().fallback_url).clone();
        if let Some(fallback) = fallback {
            navigate_to(&app, fallback.as_str());
        }
        match stop_daemon_keeping_agents(&binary, DAEMON_STOP_TIMEOUT) {
            Ok(true) => {}
            Ok(false) => eprintln!("4C desktop shell: daemon stop reported failure"),
            Err(error) => eprintln!("4C desktop shell: daemon stop failed: {error}"),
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
        // shows the bundle icon in the Dock and ignores window icons.
        match fetch_app_icon(&target).and_then(|png| {
            tauri::image::Image::from_bytes(&png)
                .map(|image| image.to_owned())
                .map_err(std::io::Error::other)
        }) {
            Ok(icon) => {
                if let Err(error) = window.set_icon(icon) {
                    eprintln!("4C desktop shell: failed to set window icon: {error}");
                }
            }
            Err(error) => eprintln!("4C desktop shell: app icon unavailable: {error}"),
        }
        applied = Some((target, branding));
    }
}

/// Navigation policy: the window shows the bundled fallback page and the
/// daemon Web UI. Every other http(s)/mailto link opens in the system
/// browser instead of replacing the app with a page it cannot leave.
fn navigation_allowed(app: &AppHandle, target: &Mutex<Option<WebTarget>>, url: &Url) -> bool {
    if is_app_url(url) || is_daemon_url(target, url) {
        return true;
    }
    open_externally(app, url);
    false
}

fn is_app_url(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "asset" | "about" => true,
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    }
}

fn is_daemon_url(target: &Mutex<Option<WebTarget>>, url: &Url) -> bool {
    let Some(target) = lock(target).clone() else {
        return false;
    };
    let host = url
        .host_str()
        .map(|host| host.trim_start_matches('[').trim_end_matches(']'));
    url.scheme() == "http"
        && url.port_or_known_default() == Some(target.port)
        && (host == Some(target.host.as_str())
            || (target.is_loopback() && host.is_some_and(is_loopback_host)))
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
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
    let target = Arc::clone(&app.state::<ShellState>().target);
    let navigation_app = app.clone();
    let new_window_app = app.clone();
    let window =
        WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
            .title(DEFAULT_TITLE)
            .inner_size(1280.0, 800.0)
            .min_inner_size(900.0, 600.0)
            // Hidden until the first page has painted: no blank white frame.
            .visible(false)
            .on_page_load(|window, payload| {
                if payload.event() == PageLoadEvent::Finished
                    && !window.is_visible().unwrap_or(true)
                {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            })
            .on_navigation(move |url| navigation_allowed(&navigation_app, &target, url))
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
