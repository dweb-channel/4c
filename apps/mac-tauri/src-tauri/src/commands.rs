//! Tauri IPC command handlers for the macOS desktop shell.

use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::AppState;
use crate::background::{apply_daemon_status, navigate_main_window, refresh_needs_you_once};
use crate::client_bridge::{
    ActionRequest, ActionViewDto, GroupSummary, HostViewDto, NeedsYouSnapshot, RemoteInboxDto,
    RemoteMessageDto,
};
use crate::config::DaemonMode;
use crate::hosts::{self, WorkspaceHost};
use crate::sidecar::DaemonStatus;
use crate::stage;
use crate::updater::{self, UpdateCheckResult};
use crate::workspace_switcher;

#[tauri::command]
pub(crate) fn get_shell_status(state: State<'_, AppState>) -> DaemonStatus {
    state.sidecar.status()
}

#[tauri::command]
pub(crate) async fn get_needs_you(
    app: AppHandle,
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> Result<NeedsYouSnapshot, String> {
    if refresh.unwrap_or(false) {
        let _ = state.bridge.refresh_hosts(None).await;
        let snapshot = refresh_needs_you_once(&app, &state).await;
        return Ok(snapshot);
    }
    Ok(state.current_needs_you())
}

#[tauri::command]
pub(crate) async fn list_groups(state: State<'_, AppState>) -> Result<Vec<GroupSummary>, String> {
    let local_base = state.sidecar.active_base_url();
    state.bridge.fetch_groups(local_base.as_deref()).await
}

#[tauri::command]
pub(crate) async fn switch_daemon_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: DaemonMode,
    external_url: Option<String>,
) -> Result<DaemonStatus, String> {
    state.notifications.reset_baseline();
    let status = state.sidecar.switch_mode(mode, external_url).await?;
    apply_daemon_status(&app, &state, &status);
    state.refresh_notify.notify_one();
    Ok(status)
}

#[tauri::command]
pub(crate) async fn restart_managed_daemon(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DaemonStatus, String> {
    state.notifications.reset_baseline();
    let status = state.sidecar.restart_managed().await?;
    apply_daemon_status(&app, &state, &status);
    state.refresh_notify.notify_one();
    Ok(status)
}

#[tauri::command]
pub(crate) fn open_logs_dir(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let dir = state.sidecar.ensure_logs_dir()?;
    let path_str = dir.display().to_string();
    app.opener()
        .open_path(&path_str, None::<&str>)
        .map_err(|err| format!("打开日志目录失败: {err}"))?;
    Ok(path_str)
}

#[tauri::command]
pub(crate) async fn focus_main_window(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<(), String> {
    if let Some(target_path) = path.as_deref().map(str::trim).filter(|p| !p.is_empty())
        && let Some(base_url) = state.sidecar.active_base_url()
    {
        let suffix = target_path.trim_start_matches('/');
        let target_url = format!("{}/{suffix}", base_url.trim_end_matches('/'));
        navigate_main_window(&app, &state, &target_url);
    }
    workspace_switcher::switch_to_host(&app, &state, hosts::LOCAL_HOST_ID).await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn check_for_updates(app: AppHandle) -> UpdateCheckResult {
    updater::check_for_updates(&app).await
}

// ============================================================================
// 共享 ClientCore 多 Host Tauri Commands（配对 / 签名请求 / 离线队列 / mark_read）
// ============================================================================

#[tauri::command]
pub(crate) async fn pair_remote_host(
    app: AppHandle,
    state: State<'_, AppState>,
    base_url: Option<String>,
    qr_payload: String,
    device_name: Option<String>,
    label: Option<String>,
    relay_auth_token: Option<String>,
) -> Result<HostViewDto, String> {
    let host = state
        .bridge
        .pair_host(
            base_url,
            qr_payload,
            device_name.unwrap_or_default(),
            label.unwrap_or_default(),
            relay_auth_token,
        )
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(host)
}

#[tauri::command]
pub(crate) fn list_remote_hosts(state: State<'_, AppState>) -> Result<Vec<HostViewDto>, String> {
    state.bridge.list_hosts()
}

#[tauri::command]
pub(crate) async fn set_remote_host_address(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    base_url: String,
) -> Result<(), String> {
    state.bridge.set_host_address(host_id, base_url).await?;
    workspace_switcher::sync_hosts_ui(&app, &state);
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_remote_host_relay(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    relay_url: Option<String>,
    relay_auth_token: Option<String>,
) -> Result<(), String> {
    state
        .bridge
        .set_host_relay(host_id, relay_url, relay_auth_token)
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn remove_remote_host(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
) -> Result<(), String> {
    workspace_switcher::delete_workspace_host(&app, &state, &hosts::paired_workspace_id(&host_id))
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn refresh_remote_hosts(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: Option<String>,
) -> Result<NeedsYouSnapshot, String> {
    let _ = state.bridge.refresh_hosts(host_id).await?;
    Ok(refresh_needs_you_once(&app, &state).await)
}

#[tauri::command]
pub(crate) fn get_remote_inbox(state: State<'_, AppState>) -> Result<RemoteInboxDto, String> {
    state.bridge.remote_inbox()
}

#[tauri::command]
pub(crate) async fn get_remote_messages(
    state: State<'_, AppState>,
    host_id: String,
    group_id: String,
    limit: Option<u32>,
    sync: Option<bool>,
) -> Result<Vec<RemoteMessageDto>, String> {
    state
        .bridge
        .remote_messages(host_id, group_id, limit.unwrap_or(50), sync.unwrap_or(true))
        .await
}

#[tauri::command]
pub(crate) async fn mark_remote_read(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    group_id: String,
    event_id: String,
) -> Result<(), String> {
    state.bridge.mark_read(host_id, group_id, event_id).await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn submit_remote_action(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    request: ActionRequest,
    idempotency_key: Option<String>,
) -> Result<ActionViewDto, String> {
    let view = state
        .bridge
        .submit_action(host_id, request, idempotency_key)
        .await?;
    let _ = refresh_needs_you_once(&app, &state).await;
    Ok(view)
}

#[tauri::command]
pub(crate) fn list_remote_actions(
    state: State<'_, AppState>,
    host_id: String,
) -> Result<Vec<ActionViewDto>, String> {
    state.bridge.list_actions(host_id)
}

#[tauri::command]
pub(crate) fn discard_remote_action(
    state: State<'_, AppState>,
    host_id: String,
    action_id: String,
) -> Result<bool, String> {
    state.bridge.discard_action(host_id, action_id)
}

// ============================================================================
// 桌面端多 CCCC 主机查看与秒切 Commands（供本地 host-manager 弹窗安全调用）
// ============================================================================

#[tauri::command]
pub(crate) fn list_workspace_hosts(state: State<'_, AppState>) -> Vec<WorkspaceHost> {
    workspace_switcher::current_workspace_hosts(&state)
}

#[tauri::command]
pub(crate) async fn switch_workspace_host(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
) -> Result<WorkspaceHost, String> {
    workspace_switcher::switch_to_host(&app, &state, &host_id).await
}

#[tauri::command]
pub(crate) async fn open_workspace_host_in_new_window(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
) -> Result<(), String> {
    workspace_switcher::open_host_in_new_window(&app, &state, &host_id).await
}

#[tauri::command]
pub(crate) async fn add_workspace_host(
    app: AppHandle,
    state: State<'_, AppState>,
    input: String,
    label: Option<String>,
    switch_immediately: Option<bool>,
) -> Result<WorkspaceHost, String> {
    workspace_switcher::add_workspace_host(
        &app,
        &state,
        &input,
        label,
        switch_immediately.unwrap_or(true),
    )
    .await
}

#[tauri::command]
pub(crate) fn rename_workspace_host(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    label: String,
) -> Result<(), String> {
    workspace_switcher::rename_workspace_host(&app, &state, &host_id, &label)
}

#[tauri::command]
pub(crate) async fn delete_workspace_host(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
) -> Result<(), String> {
    workspace_switcher::delete_workspace_host(&app, &state, &host_id).await
}

#[tauri::command]
pub(crate) fn get_host_stage(state: State<'_, AppState>) -> bool {
    stage::enabled(&state)
}

#[tauri::command]
pub(crate) fn set_host_stage(app: AppHandle, state: State<'_, AppState>, on: bool) {
    stage::set_enabled(&app, &state, on);
}

#[tauri::command]
pub(crate) fn set_host_on_stage(
    app: AppHandle,
    state: State<'_, AppState>,
    host_id: String,
    on: bool,
) -> Result<(), String> {
    stage::set_host_shown(&app, &state, &host_id, on)
}

// ============================================================================
// 应用入口与生命周期协调
// ============================================================================
