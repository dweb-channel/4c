#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

//! 4C desktop shell.
//!
//! The shell is a launcher, native window, and updater around the existing
//! daemon Web UI. It does not reimplement the UI: once
//! [`cccc_shell_core::ensure_daemon`] reports that the Web UI is ready, the
//! window navigates to the loopback daemon URL.
//!
//! Closing the shell does not kill the daemon. Agents keep working after
//! the window closes; stopping 4C entirely must remain an explicit action.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use cccc_shell_core::{DaemonConfig, EnsureOutcome, discover_binary_from_env, ensure_daemon};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_updater::UpdaterExt;

const MAIN_WINDOW_LABEL: &str = "main";
/// Update checks run on startup and then at this interval: frequent enough
/// that a long-running shell picks up releases the same day, rare enough
/// not to hammer GitHub Releases. It is a product cadence, not a workflow
/// threshold; nothing user-visible depends on the exact value.
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// How often the fallback page re-probes after a failed startup, so a
/// daemon that finishes starting late (or is started manually) still
/// replaces the error page without a shell restart.
const RECOVERY_PROBE_INTERVAL: Duration = Duration::from_secs(2);
const UPDATE_READY_EVENT: &str = "cccc://update-ready";
/// Placeholder in `tauri.conf.json` until the maintainer generates the
/// minisign keypair. While it is in place the update checker stays off:
/// the placeholder can never verify a signature, so checking would only
/// download installers that are then rejected.
const PLACEHOLDER_UPDATER_PUBKEY: &str = "PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY";

#[derive(Default)]
struct ShellState {
    installed_update_version: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn spawn_daemon_starter(app: AppHandle) {
    let config = DaemonConfig::from_env();
    // Even with no binary to spawn, an already-running daemon may answer;
    // ensure_daemon probes before it spawns, so only fail up front when
    // there is nothing to spawn *and* nothing answering. That check needs
    // the probe, so hand the missing-binary case to the starter task.
    let binary = discover_binary_from_env();
    match &binary {
        Some(binary) => eprintln!(
            "4C desktop shell: using daemon binary {} ({:?})",
            binary.path.display(),
            binary.source
        ),
        None => eprintln!("4C desktop shell: no cccc binary found to spawn"),
    }
    let binary_path = binary.map(|binary| binary.path);

    tauri::async_runtime::spawn(async move {
        let result = tauri::async_runtime::spawn_blocking(move || match &binary_path {
            Some(binary_path) => ensure_daemon(&config, binary_path),
            None if cccc_shell_core::probe_web_ui(config.port) => {
                Ok(EnsureOutcome::AlreadyRunning)
            }
            None => Err(cccc_shell_core::EnsureError::Spawn {
                binary: "cccc".into(),
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no cccc binary found next to the shell, in ~/.local/bin, or on PATH; install 4C or set CCCC_BIN",
                ),
            }),
        })
        .await;

        match result {
            Ok(Ok(EnsureOutcome::AlreadyRunning)) => {
                navigate_to_web_ui(&app, &config);
            }
            Ok(Ok(EnsureOutcome::Spawned(mut child))) => {
                let pid = child.id();
                eprintln!("4C desktop shell: spawned daemon process {pid}");
                // Reap the child if it exits while the shell is running.
                // Waiting does not own the daemon lifetime: if the shell
                // exits first, this thread disappears and the detached
                // daemon keeps running.
                std::thread::spawn(move || match child.wait() {
                    Ok(status) => {
                        eprintln!("4C desktop shell: daemon process {pid} exited with {status}");
                    }
                    Err(error) => {
                        eprintln!(
                            "4C desktop shell: failed waiting for daemon process {pid}: {error}"
                        );
                    }
                });
                navigate_to_web_ui(&app, &config);
            }
            Ok(Err(error)) => {
                eprintln!("4C desktop shell: {error}");
                // A saved Web Access host/port takes precedence over
                // CCCC_WEB_PORT in the daemon CLI, so the shell can be
                // probing a different address than the daemon bound.
                let message = format!(
                    "{error}. If you saved a custom Web Access host or port, the daemon may be listening there instead."
                );
                show_fallback_error(&app, &message);
                spawn_recovery_watcher(app.clone(), config);
            }
            Err(error) => {
                let message = format!("daemon startup task failed: {error}");
                eprintln!("4C desktop shell: {message}");
                show_fallback_error(&app, &message);
                spawn_recovery_watcher(app.clone(), config);
            }
        }
    });
}

fn navigate_to_web_ui(app: &AppHandle, config: &DaemonConfig) {
    let url = match config.web_url().parse::<tauri::Url>() {
        Ok(url) => url,
        Err(error) => {
            eprintln!("4C desktop shell: invalid Web UI URL: {error}");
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
    // The hostname guard keeps a late retry from writing into the daemon
    // Web UI if the recovery watcher navigated there in the meantime.
    let script = format!(
        "if (location.hostname !== '127.0.0.1') {{ \
         const status = document.getElementById('status'); \
         if (status) status.textContent = {encoded}; }}"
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

/// After a failed startup, keep probing in the background and navigate as
/// soon as the daemon answers. Covers a daemon that needed longer than
/// the ready timeout and one the user starts manually after fixing the
/// reported problem; without this the error page is a dead end.
fn spawn_recovery_watcher(app: AppHandle, config: DaemonConfig) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(RECOVERY_PROBE_INTERVAL);
            if cccc_shell_core::probe_web_ui(config.port) {
                navigate_to_web_ui(&app, &config);
                return;
            }
        }
    });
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
            "4C desktop shell: updater disabled until the maintainer replaces              the placeholder minisign public key"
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
    // Follow-up: restarting the shell does not restart an already-running
    // daemon. Before release, the shell needs a daemon version handshake so
    // a post-update shell can detect an older daemon and offer a controlled
    // daemon restart instead of silently opening the old Web UI.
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
    WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("4C")
        .inner_size(1280.0, 800.0)
        .min_inner_size(900.0, 600.0)
        .build()?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), tauri::Error> {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(ShellState::default())
        .setup(|app| {
            create_main_window(app.handle())?;
            spawn_daemon_starter(app.handle().clone());
            spawn_update_checker(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())?;

    app.run(|app, event| {
        // macOS keeps the app alive after the last window closes. Without
        // this, clicking the Dock icon afterwards does nothing and the
        // shell is a windowless dead end; recreate the window and re-run
        // the daemon starter so it lands on the Web UI again.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } = event
        {
            if app.get_webview_window(MAIN_WINDOW_LABEL).is_none() {
                match create_main_window(app) {
                    Ok(()) => spawn_daemon_starter(app.clone()),
                    Err(error) => {
                        eprintln!("4C desktop shell: failed to recreate window: {error}");
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
    Ok(())
}
