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
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

use crate::HomeLayout;
use crate::fs::{read_yaml, with_exclusive_lock, write_secret_yaml};

const MAX_TOKEN_LEN: usize = 4096;
const APNS_PRODUCTION_ORIGIN: &str = "https://api.push.apple.com";
const APNS_SANDBOX_ORIGIN: &str = "https://api.sandbox.push.apple.com";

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
        self.unregister_checked(push_device_id, None)
    }

    /// Unregisters a push target, enforcing device ownership when called by a
    /// paired companion device (`owner_device_id = Some(...)`).
    pub fn unregister_checked(
        &self,
        push_device_id: &str,
        owner_device_id: Option<&str>,
    ) -> io::Result<bool> {
        let id = push_device_id.trim();
        if id.is_empty() {
            return Ok(false);
        }
        self.mutate(|doc| {
            let Some(existing) = doc.devices.get(id) else {
                return Ok(false);
            };
            if let Some(caller_device) = owner_device_id
                && existing.device_id.as_deref() != Some(caller_device)
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "cannot unregister another device's push token",
                ));
            }
            doc.devices.remove(id);
            Ok(true)
        })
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

    /// Returns internal APNs delivery targets for in-process wake dispatch.
    /// Raw tokens stay inside the host process and are never returned to HTTP callers.
    pub fn apns_targets(&self) -> io::Result<Vec<ApnsDeliveryTarget>> {
        Ok(self
            .load()?
            .devices
            .into_values()
            .filter(|item| item.platform == PushPlatform::Apns)
            .map(|item| ApnsDeliveryTarget {
                push_device_id: item.push_device_id,
                device_id: item.device_id,
                device_token: item.device_token,
                sandbox: item.sandbox,
            })
            .collect())
    }

    /// Returns APNs targets authorized to receive wake notifications for `group_id`.
    /// Companion-bound targets are filtered against active (non-revoked) devices and
    /// their `allowed_groups` scope to prevent cross-group wake metadata leakage.
    pub fn apns_targets_for_group(&self, group_id: &str) -> io::Result<Vec<ApnsDeliveryTarget>> {
        let targets = self.apns_targets()?;
        if targets.is_empty() {
            return Ok(targets);
        }
        let devices = crate::companion_devices::CompanionDeviceStore::new(self.home.clone())?
            .list()?
            .into_iter()
            .map(|device| (device.device_id.clone(), device))
            .collect::<std::collections::HashMap<_, _>>();
        Ok(targets
            .into_iter()
            .filter(|target| match target.device_id.as_deref() {
                None => true,
                Some(device_id) => devices.get(device_id).is_some_and(|device| {
                    device.revoked_at.is_none()
                        && (device.allowed_groups.is_empty()
                            || device
                                .allowed_groups
                                .iter()
                                .any(|allowed| allowed == "*" || allowed == group_id))
                }),
            })
            .collect())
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

/// Constructs the standard iOS APNs wake-only JSON envelope for
/// `apns-push-type: alert` + `UNNotificationServiceExtension` (`mutable-content: 1`).
///
/// Apple requires a non-empty `aps.alert` object to invoke the Notification
/// Service Extension; this alert is strictly a static generic string derived
/// solely from `event_kind` — zero message body, zero group title, and zero
/// actor name ever leave the host to APNs.
#[must_use]
pub fn build_apns_wake_envelope(host_id: impl Into<String>, kind: NeedsYouKind) -> Value {
    let wake = build_wake_payload(host_id, kind);
    let fallback_body = match kind {
        NeedsYouKind::WaitingApproval => "Approval needed",
        NeedsYouKind::WaitingReply => "Reply needed",
        NeedsYouKind::MemberError => "Member needs attention",
        NeedsYouKind::DoneUnread => "New update",
    };
    json!({
        "aps": {
            "alert": {
                "title": "4C",
                "body": fallback_body,
            },
            "sound": "default",
            "content-available": 1,
            "mutable-content": 1,
        },
        "host_id": wake.host_id,
        "event_kind": wake.event_kind,
    })
}

/// Internal APNs target record used only by in-process wake dispatchers.
#[derive(Clone, PartialEq, Eq)]
pub struct ApnsDeliveryTarget {
    pub push_device_id: String,
    pub device_id: Option<String>,
    pub device_token: String,
    pub sandbox: bool,
}

impl ApnsDeliveryTarget {
    #[must_use]
    pub fn endpoint_url(&self) -> String {
        let origin = if self.sandbox {
            APNS_SANDBOX_ORIGIN
        } else {
            APNS_PRODUCTION_ORIGIN
        };
        format!("{origin}/3/device/{}", self.device_token)
    }
}

impl fmt::Debug for ApnsDeliveryTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApnsDeliveryTarget")
            .field("push_device_id", &self.push_device_id)
            .field("device_id", &self.device_id)
            .field("sandbox", &self.sandbox)
            .field("device_token", &"[redacted]")
            .finish()
    }
}

/// Local-only APNs sender configuration. The `.p8` private key is referenced by
/// path (never stored inline in config or emitted in Debug/logs) and loaded
/// silently in-process from `$CCCC_HOME/apns_config.yaml` (`0600`) or env vars
/// (`CCCC_APNS_KEY_ID`, `CCCC_APNS_TEAM_ID`, `CCCC_APNS_BUNDLE_ID`,
/// `CCCC_APNS_P8_PATH`).
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApnsConfig {
    pub key_id: String,
    pub team_id: String,
    pub bundle_id: String,
    pub private_key_path: PathBuf,
}

impl fmt::Debug for ApnsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApnsConfig")
            .field("key_id", &self.key_id)
            .field("team_id", &self.team_id)
            .field("bundle_id", &self.bundle_id)
            .field("private_key_path", &"[redacted]")
            .finish()
    }
}

impl ApnsConfig {
    /// Loads APNs configuration silently from `$CCCC_HOME/apns_config.yaml` or
    /// process environment variables. Returns `Ok(None)` when APNs is not
    /// configured (Web Push continues operating independently).
    pub fn load(home: &HomeLayout) -> io::Result<Option<Self>> {
        let env_key_id = std::env::var("CCCC_APNS_KEY_ID")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let env_team_id = std::env::var("CCCC_APNS_TEAM_ID")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let env_bundle_id = std::env::var("CCCC_APNS_BUNDLE_ID")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let env_p8 = std::env::var("CCCC_APNS_P8_PATH")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        if let (Some(key_id), Some(team_id), Some(bundle_id), Some(private_key_path)) =
            (env_key_id, env_team_id, env_bundle_id, env_p8)
        {
            return Ok(Some(Self {
                key_id,
                team_id,
                bundle_id,
                private_key_path,
            }));
        }

        let path = home.root().join("apns_config.yaml");
        if !path.exists() {
            return Ok(None);
        }
        let cfg: Self = read_yaml(&path)?;
        if cfg.key_id.trim().is_empty()
            || cfg.team_id.trim().is_empty()
            || cfg.bundle_id.trim().is_empty()
            || cfg.private_key_path.as_os_str().is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "incomplete apns_config.yaml: key_id, team_id, bundle_id, and private_key_path are required",
            ));
        }
        Ok(Some(cfg))
    }

    /// Reads the `.p8` private key PEM bytes strictly in-process.
    pub fn read_private_key_pem(&self) -> io::Result<String> {
        let pem = std::fs::read_to_string(&self.private_key_path)?;
        if !pem.contains("BEGIN PRIVATE KEY") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "APNs .p8 file must contain a PKCS#8 PRIVATE KEY block",
            ));
        }
        Ok(pem)
    }
}

/// Pluggable transport abstraction for dispatching wake-only APNs notifications
/// alongside the existing `web_push` subsystem without coupling callers to HTTP/2.
pub trait ApnsWakeTransport: Send + Sync {
    fn send_wake(
        &self,
        config: &ApnsConfig,
        target: &ApnsDeliveryTarget,
        envelope: &Value,
    ) -> io::Result<()>;
}

/// Dispatches a wake-only APNs notification to every registered APNs device
/// when local APNs config is present; returns the count attempted.
pub fn dispatch_apns_wake(
    home: &HomeLayout,
    host_id: &str,
    kind: NeedsYouKind,
    transport: &dyn ApnsWakeTransport,
) -> io::Result<usize> {
    let Some(config) = ApnsConfig::load(home)? else {
        return Ok(0);
    };
    let targets = PushDeviceStore::new(home.clone())?.apns_targets()?;
    if targets.is_empty() {
        return Ok(0);
    }
    let envelope = build_apns_wake_envelope(host_id, kind);
    let mut sent = 0usize;
    for target in &targets {
        transport.send_wake(&config, target, &envelope)?;
        sent += 1;
    }
    Ok(sent)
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

        let apns = build_apns_wake_envelope("12D3KooWHost", NeedsYouKind::WaitingReply);
        let apns_obj = apns.as_object().expect("apns object");
        assert_eq!(
            apns_obj.len(),
            3,
            "APNs envelope must carry only aps/host_id/event_kind"
        );
        assert_eq!(apns["aps"]["alert"]["title"], "4C");
        assert_eq!(apns["aps"]["alert"]["body"], "Reply needed");
        assert_eq!(apns["aps"]["sound"], "default");
        assert_eq!(apns["aps"]["content-available"], 1);
        assert_eq!(apns["aps"]["mutable-content"], 1);
        assert_eq!(apns["host_id"], "12D3KooWHost");
        assert_eq!(apns["event_kind"], "waiting_reply");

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

        let targets = store.apns_targets().expect("targets");
        assert_eq!(targets.len(), 1);
        assert!(targets[0].endpoint_url().starts_with(APNS_SANDBOX_ORIGIN));
        assert!(!format!("{:?}", targets[0]).contains("apns-secret-token-xyz"));

        assert_eq!(store.unregister_for_device("dev_abc").expect("purge"), 1);
        assert!(store.list().expect("list").is_empty());
    }

    #[test]
    fn apns_targets_for_group_enforces_companion_allowed_groups_and_revocation() {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use base64::Engine;
        use cccc_contracts::companion::{
            DeviceScope, PairingExchangeRequest, PairingSessionCreateRequest,
            pairing_signing_material,
        };

        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("init");
        let devices =
            crate::companion_devices::CompanionDeviceStore::new(home.clone()).expect("devices");
        let pair_device = |seed: u8, allowed_groups: Vec<String>| -> String {
            let session = devices
                .create_pairing_session(PairingSessionCreateRequest {
                    label: "Phone".into(),
                    scopes: vec![DeviceScope::Read],
                    allowed_groups,
                    ttl_seconds: Some(120),
                    base_url: None,
                })
                .expect("session");
            let keypair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("keypair");
            let pk = base64::engine::general_purpose::STANDARD.encode(keypair.public_key());
            let sig = base64::engine::general_purpose::STANDARD.encode(keypair.sign(
                &pairing_signing_material(
                    &session.pairing_id,
                    &session.pairing_code,
                    &session.host_id,
                ),
            ));
            devices
                .exchange_pairing(PairingExchangeRequest {
                    pairing_id: session.pairing_id,
                    pairing_code: session.pairing_code,
                    device_name: "Phone".into(),
                    public_key: pk,
                    signature: sig,
                    issue_device_token: Some(false),
                })
                .expect("exchange")
                .device
                .device_id
        };

        let dev_a = pair_device(1, vec!["g_a".into()]);
        let dev_all = pair_device(2, vec![]);
        let push = PushDeviceStore::new(home).expect("push");
        push.register(PushDeviceRegisterRequest {
            platform: PushPlatform::Apns,
            device_token: "token-group-a".into(),
            device_id: Some(dev_a.clone()),
            sandbox: true,
        })
        .expect("reg a");
        push.register(PushDeviceRegisterRequest {
            platform: PushPlatform::Apns,
            device_token: "token-all-groups".into(),
            device_id: Some(dev_all),
            sandbox: true,
        })
        .expect("reg all");

        // 群 g_b 的唤醒绝不能推给仅授权 g_a 的设备。
        let for_b = push.apns_targets_for_group("g_b").expect("targets g_b");
        assert_eq!(for_b.len(), 1);
        assert_eq!(for_b[0].device_token, "token-all-groups");

        // 群 g_a 两台设备都可收到；撤销 dev_a 后立即排除。
        assert_eq!(
            push.apns_targets_for_group("g_a")
                .expect("targets g_a")
                .len(),
            2
        );
        devices.revoke(&dev_a).expect("revoke a");
        let after_revoke = push.apns_targets_for_group("g_a").expect("after revoke");
        assert_eq!(after_revoke.len(), 1);
        assert_eq!(after_revoke[0].device_token, "token-all-groups");
    }
}
