//! What Swift and Kotlin need beyond the shared API.

use std::sync::Arc;

use cccc_contracts::companion::{DeviceScope, PushPlatform};
use cccc_contracts::needs_you::NeedsYouKind;
use tokio::sync::Mutex;
use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::{ClientCore, CoreEvent, SecureStoreError};

#[uniffi::remote(Enum)]
pub enum NeedsYouKind {
    WaitingReply,
    WaitingApproval,
    MemberError,
    DoneUnread,
}

#[uniffi::remote(Enum)]
pub enum DeviceScope {
    Read,
    Reply,
    Approve,
}

#[uniffi::remote(Enum)]
pub enum PushPlatform {
    Apns,
    Fcm,
    WebPush,
}

impl From<uniffi::UnexpectedUniFFICallbackError> for SecureStoreError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            detail: error.reason,
        }
    }
}

/// A stream of changes for one listener.
#[derive(uniffi::Object)]
pub struct EventListener(Mutex<Receiver<CoreEvent>>);

#[uniffi::export]
impl ClientCore {
    pub fn listen(&self) -> Arc<EventListener> {
        Arc::new(EventListener(Mutex::new(self.subscribe())))
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl EventListener {
    /// Waits for the next change; `None` once the client is gone.
    pub async fn next(&self) -> Option<CoreEvent> {
        match self.0.lock().await.recv().await {
            Ok(event) => Some(event),
            Err(RecvError::Lagged(_)) => Some(CoreEvent::Resync),
            Err(RecvError::Closed) => None,
        }
    }
}
