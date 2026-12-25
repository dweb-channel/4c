//! Wake-only push device registry for mobile/PWA companion clients.
//!
//! Security guarantee:
//! - Push device tokens are persisted in a `0600` file and never echoed back
//!   by listing or registration APIs.
//! - Outbound wake payloads (`PushWakePayload`) contain ONLY `host_id` and
//!   `event_kind` — zero message content, group names, or actor identities.

use cccc_contracts::companion::{
    PushDeviceRegisterRequest, PushDeviceView, PushPlatform, PushWakePayload,
};
use cccc_contracts::needs_you::NeedsYouKind;
use cccc_contracts::utc_now;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

use crate::HomeLayout;
use crate::fs::{read_yaml, with_exclusive_lock, write_secret_yaml};

const MAX_TOKEN_LEN: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPushDevice {
    push_device_id: String,
    #[serde(default)]
    device_id: Option<String>,
    platform: PushPlatform,
    token_hash: String,
    device_token: String,
    sandbox: bool,
    registered_at: String,
    updated_at: String,
}

impl StoredPushDevice {
    fn to_view(&self) -> PushDeviceView {
        PushDeviceView {
            push_device_id: self.push_device_id.clone(),
            device_id: self.device_id.clone(),
            platform: self.platform,
            sandbox: self.sandbox,
            registered_at: self.registered_at.clone(),
            updated_at: self.updated_at.clone(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PushDevicesDoc {
    #[serde(default)]
    devices: BTreeMap<String, StoredPushDevice>,
}

#[derive(Debug, Clone)]
pub struct PushDeviceStore {
    home: HomeLayout,
}

impl PushDeviceStore {
    pub fn new(home: HomeLayout) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        Ok(Self { home })
    }

    pub fn register(&self, request: PushDeviceRegisterRequest) -> io::Result<PushDeviceView> {
        let token = request.device_token.trim();
        if token.is_empty() || token.len() > MAX_TOKEN_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "device_token is required and must not exceed 4096 bytes",
            ));
        }
        let device_id = request
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let token_hash = sha256_hex(token);
        let now = utc_now();

        self.mutate(|doc| {
            // Upsert by (platform, token_hash) so re-registration stays idempotent.
            if let Some(existing) = doc
                .devices
                .values_mut()
                .find(|item| item.platform == request.platform && item.token_hash == token_hash)
            {
                existing.device_id = device_id.or_else(|| existing.device_id.clone());
                existing.sandbox = request.sandbox;
                existing.updated_at = now;
                return Ok(existing.to_view());
            }
            let push_device_id = format!("push_{}", Uuid::new_v4().simple());
            let entry = StoredPushDevice {
                push_device_id: push_device_id.clone(),
                device_id,
                platform: request.platform,
                token_hash,
                device_token: token.to_owned(),
                sandbox: request.sandbox,
                registered_at: now.clone(),
                updated_at: now,
            };
            let view = entry.to_view();
            doc.devices.insert(push_device_id, entry);
            Ok(view)
        })
    }

    pub fn unregister(&self, push_device_id: &str) -> io::Result<bool> {
        let id = push_device_id.trim();
        if id.is_empty() {
            return Ok(false);
        }
        self.mutate(|doc| Ok(doc.devices.remove(id).is_some()))
    }

    /// Removes all push targets bound to a companion `device_id` (called on device revocation).
    pub fn unregister_for_device(&self, device_id: &str) -> io::Result<usize> {
        let target = device_id.trim();
        if target.is_empty() {
            return Ok(0);
        }
        self.mutate(|doc| {
            let before = doc.devices.len();
            doc.devices
                .retain(|_, item| item.device_id.as_deref() != Some(target));
            Ok(before - doc.devices.len())
        })
    }

    pub fn list(&self) -> io::Result<Vec<PushDeviceView>> {
        let mut views: Vec<_> = self
            .load()?
            .devices
            .values()
            .map(StoredPushDevice::to_view)
            .collect();
        views.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
        Ok(views)
    }

    pub fn path(&self) -> PathBuf {
        self.home.root().join("push_devices.yaml")
    }

    fn load(&self) -> io::Result<PushDevicesDoc> {
        let path = self.path();
        if !path.exists() {
            return Ok(PushDevicesDoc::default());
        }
        read_yaml(&path)
    }

    fn mutate<T>(&self, edit: impl FnOnce(&mut PushDevicesDoc) -> io::Result<T>) -> io::Result<T> {
        let path = self.path();
        let lock = self.home.root().join("push_devices.lock");
        with_exclusive_lock(&lock, || {
            let mut doc = if path.exists() {
                read_yaml(&path)?
            } else {
                PushDevicesDoc::default()
            };
            let outcome = edit(&mut doc)?;
            write_secret_yaml(&path, &doc)?;
            Ok(outcome)
        })
    }
}

/// Constructs a strict wake-only payload guaranteed to carry zero message body.
#[must_use]
pub fn build_wake_payload(host_id: impl Into<String>, kind: NeedsYouKind) -> PushWakePayload {
    PushWakePayload::from_needs_you(host_id, kind)
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_payload_carries_only_host_id_and_event_kind_and_revocation_purges_tokens() {
        let payload = build_wake_payload("12D3KooWHost", NeedsYouKind::WaitingApproval);
        let serialized = serde_json::to_value(&payload).expect("serialize wake");
        let obj = serialized.as_object().expect("json object");
        assert_eq!(obj.len(), 2, "wake payload must contain only 2 fields");
        assert_eq!(
            obj.get("host_id").and_then(|v| v.as_str()),
            Some("12D3KooWHost")
        );
        assert_eq!(
            obj.get("event_kind").and_then(|v| v.as_str()),
            Some("waiting_approval")
        );

        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = PushDeviceStore::new(home).expect("store");
        let view = store
            .register(PushDeviceRegisterRequest {
                platform: PushPlatform::Apns,
                device_token: "apns-secret-token-xyz".into(),
                device_id: Some("dev_abc".into()),
                sandbox: true,
            })
            .expect("register");
        // Desensitized view never exposes raw device_token.
        let view_json = serde_json::to_string(&view).expect("view json");
        assert!(!view_json.contains("apns-secret-token-xyz"));

        assert_eq!(store.unregister_for_device("dev_abc").expect("purge"), 1);
        assert!(store.list().expect("list").is_empty());
    }
}
