//! Client logic shared by the Mac, iOS and Android apps: pairing and request
//! signing, the "Needs You" inbox across Hosts, a per-Host cache, and a queue
//! of actions taken offline.
//!
//! Each paired computer is a Host. Every stored row, credential and background
//! task belongs to exactly one Host, so one that is offline or revoked never
//! holds back another. The daemon stays the source of truth: everything here
//! can be fetched again, except actions still waiting to be sent.
//!
//! The Mac app calls [`ClientCore`] directly. The `mobile` feature exports the
//! same type to Swift and Kotlin.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod actions;
mod api;
mod client;
mod credentials;
mod error;
#[cfg(feature = "mobile")]
mod ffi;
mod live;
mod model;
mod relay;
mod sse;
mod store;

pub use actions::{ActionRequest, ActionState, ActionView};
pub use client::ClientCore;
pub use credentials::{PairingQr, SecureStore, SecureStoreError};
pub use error::ClientError;
pub use model::{
    Approval, CoreEvent, GroupSummary, HostStatus, HostView, Inbox, InboxEntry, Message,
    TransportMode,
};

#[cfg(feature = "mobile")]
uniffi::setup_scaffolding!("cccc_client_core");
