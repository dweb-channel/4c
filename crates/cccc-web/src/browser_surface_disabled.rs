//! Stands in for `browser_surface.rs` in a build without the
//! `browser-automation` feature. No surface is ever open, and a request that
//! needs one gets one clear error.
#[path = "browser_surface/contract.rs"]
mod contract;

pub(crate) use contract::*;

use anyhow::{Result, bail};
use axum::extract::ws::{Message, WebSocket};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DISABLED: &str = "feature_disabled: this build of CCCC has no browser automation";

pub(crate) fn system_browser_path() -> Option<PathBuf> {
    None
}

pub(crate) mod held {
    use cccc_daemon::session_owner::browser::{
        BrowserLaunchSpec, BrowserLauncher, BrowserProcess, BrowserPrograms,
    };
    use futures_util::future::BoxFuture;

    pub(crate) struct Launcher;

    impl BrowserLauncher for Launcher {
        fn launch(
            &self,
            _: BrowserLaunchSpec,
            _: Option<BrowserPrograms>,
        ) -> BoxFuture<'_, anyhow::Result<Box<dyn BrowserProcess>>> {
            Box::pin(async { anyhow::bail!(super::DISABLED) })
        }
    }
}

#[derive(Default)]
pub struct BrowserSurfaces {
    stopping: std::sync::atomic::AtomicBool,
    /// Always empty: tests check that a request opened no surface.
    #[cfg(test)]
    pub(super) sessions: tokio::sync::Mutex<std::collections::HashMap<String, ()>>,
}

impl BrowserSurfaces {
    pub(crate) fn with_window_placements(_: &Path) -> Self {
        Self::default()
    }

    pub(crate) fn records_window_placements(&self) -> bool {
        false
    }

    pub(crate) async fn observe_window_placements(&self, _: &HashSet<String>) {}

    pub(crate) fn hold_shared_browsers(&self, _: cccc_client::DaemonClient) {}

    pub fn stop_opening(&self) {
        self.stopping
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub async fn shutdown_all(&self) -> Result<usize> {
        Ok(0)
    }

    pub async fn close_missing_groups(&self, _: &HashSet<String>) -> Result<usize> {
        Ok(0)
    }

    pub async fn close_missing_actors(&self, _: &cccc_core::GroupStore) -> Result<usize> {
        Ok(0)
    }

    pub async fn close_prefixes(&self, _: &[String]) -> Result<usize> {
        Ok(0)
    }

    pub async fn close(&self, _: &str) -> Result<bool> {
        Ok(false)
    }

    pub async fn info(&self, _: &str) -> Value {
        idle()
    }

    pub async fn command(&self, _: &str, _: &Value) -> Result<()> {
        bail!(DISABLED)
    }

    pub async fn open_presentation(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: u32,
        _: u32,
        _: bool,
    ) -> Result<Value> {
        bail!(DISABLED)
    }

    pub async fn ensure_open_shared_system(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: u32,
        _: u32,
    ) -> Result<Value> {
        bail!(DISABLED)
    }

    pub async fn ensure_open_shared_actor(
        &self,
        _: &str,
        _: &Path,
        _: &str,
        _: (u32, u32),
        _: &str,
        _: &str,
    ) -> Result<Value> {
        bail!(DISABLED)
    }

    pub(crate) async fn navigate_to_url(&self, _: &str, _: &str) -> Result<String> {
        bail!(DISABLED)
    }

    pub(crate) async fn align_chatgpt_conversation_target(
        &self,
        _: &str,
        _: &str,
        _: Duration,
    ) -> Result<String> {
        bail!(DISABLED)
    }

    pub(crate) async fn wait_for_conversation_url(
        &self,
        _: &str,
        _: &str,
        _: Duration,
    ) -> Result<Option<String>> {
        bail!(DISABLED)
    }

    pub(crate) async fn prompt_readiness(&self, _: &str) -> Result<Value> {
        bail!(DISABLED)
    }

    pub(crate) async fn inspect_delivery_receipt(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Option<Value>> {
        bail!(DISABLED)
    }

    pub(crate) async fn inspect_staged_prompt(&self, _: &str, _: &str, _: &str) -> Result<Value> {
        bail!(DISABLED)
    }

    pub(crate) async fn submit_delivery_prompt(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: Option<&str>,
    ) -> Result<PromptSubmissionOutcome> {
        bail!(DISABLED)
    }

    pub(crate) async fn submit_pairing_prompt(
        &self,
        _: &str,
        _: &PairingPage,
        _: &str,
    ) -> Result<PromptSubmissionOutcome> {
        bail!(DISABLED)
    }

    pub(crate) async fn pairing_page(&self, _: &str) -> Result<PairingPage> {
        bail!(DISABLED)
    }
}

/// Never built: `pairing_page` always fails.
pub(crate) enum PairingPage {}

impl PairingPage {
    pub(crate) async fn receipt_url(
        &self,
        _: &BrowserSurfaces,
        _: &str,
        _: &str,
        _: Option<&str>,
    ) -> Result<Option<String>> {
        match *self {}
    }
}

pub async fn serve_socket(
    socket: WebSocket,
    _: &BrowserSurfaces,
    _: &str,
    _: &str,
    _: tokio::sync::broadcast::Receiver<()>,
) {
    close_socket(socket).await;
}

pub async fn serve_vnc_socket(
    socket: WebSocket,
    _: &BrowserSurfaces,
    _: &str,
    _: tokio::sync::broadcast::Receiver<()>,
) {
    close_socket(socket).await;
}

async fn close_socket(mut socket: WebSocket) {
    let _ = socket.send(Message::Close(None)).await;
}
