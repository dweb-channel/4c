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
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const UPDATE_READY_EVENT: &str = "cccc://update-ready";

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
    let binary = discover_binary_from_env();
    eprintln!(
        "4C desktop shell: using daemon binary {} ({:?})",
        binary.path.display(),
        binary.source
    );

    tauri::async_runtime::spawn(async move {
        let binary_path = binary.path.clone();
        let result =
            tauri::async_runtime::spawn_blocking(move || ensure_daemon(&config, &binary_path))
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
                show_fallback_error(&app, &error.to_string());
            }
            Err(error) => {
                let message = format!("daemon startup task failed: {error}");
                eprintln!("4C desktop shell: {message}");
                show_fallback_error(&app, &message);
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
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let encoded = serde_json::to_string(message)
        .unwrap_or_else(|_| "\"The 4C daemon could not be started.\"".to_owned());
    let script = format!(
        "const status = document.getElementById('status'); \
         if (status) status.textContent = {encoded};"
    );
    if let Err(error) = window.eval(script) {
        eprintln!("4C desktop shell: failed to show startup error: {error}");
    }
}

/// Check for updates on startup and every six hours.
///
/// Downloads and installation are silent. The only user-visible step is the
/// restart prompt after an update has been installed. The updater verifies
/// the minisign signature against the public key in `tauri.conf.json`
/// before installing anything.
fn spawn_update_checker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            check_for_update(&app).await;
            sleep(UPDATE_CHECK_INTERVAL).await;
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

async fn sleep(duration: Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(duration)).await;
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), tauri::Error> {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(ShellState::default())
        .setup(|app| {
            WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
                .title("4C")
                .inner_size(1280.0, 800.0)
                .min_inner_size(900.0, 600.0)
                .build()?;

            spawn_daemon_starter(app.handle().clone());
            spawn_update_checker(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
}
