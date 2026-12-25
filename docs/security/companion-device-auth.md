# Companion Device Authentication, Revocation, and Wake-Only Push Security

This document summarizes the security design and threat boundaries of the
Phase 0 companion API (`Issue #22`): cross-group `Needs You` aggregation,
Ed25519 QR device pairing, least-privilege scopes, wake-only push payloads,
and offline-idempotent action receipts.

## 1. Local Credential & Metadata Storage (`0600` Atomic Writes)

All companion credentials are stored exclusively under `$CCCC_HOME` using
exclusive file locks (`fs2`) and atomic `0600` writes (`write_secret_yaml` /
`write_secret_json`):

| File | Contents | Sensitive Handling |
| --- | --- | --- |
| `companion_pairing_sessions.yaml` | Active QR pairing sessions (`pairing_id`, `code_hash`, `scopes`, `allowed_groups`, `expires_at`) | Pairing code stored only as SHA-256 hex; short TTL (default 300s, max 900s); single-use (removed atomically on redemption) |
| `companion_devices.yaml` | Paired device identities (`device_id`, `public_key`, `token_hash`, `scopes`, `allowed_groups`, `revoked_at`) | Bearer `dev_...` token is returned **once** at pairing exchange; only its SHA-256 hash is persisted |
| `push_devices.yaml` | Registered APNs/FCM/WebPush tokens bound to optional `device_id` | Desensitized views (`PushDeviceView`) never echo raw `device_token` back to API callers |
| `groups/{group_id}/state/action_idempotency.json` | Bounded (max 512) non-ledger control receipts keyed by `idempotency_key` + request SHA-256 fingerprint | Prevents duplicate permission/interaction approvals across offline retries |

## 2. QR Pairing & Per-Request Authentication

1. An administrator calls `POST /api/v1/devices/pairing` to mint a short-lived
   session bound to `host_id` (`InstanceIdentity::peer_id`), least-privilege
   `scopes` (`read`, `reply`, `approve`), and optional `allowed_groups`.
2. The companion client generates a per-device Ed25519 keypair locally (private
   key never leaves the device), signs
   `cccc-pair-v1:{pairing_id}:{pairing_code}:{host_id}`, and redeems via
   `POST /api/v1/devices/pairing/exchange`.
3. Once paired, the device may authenticate requests via either:
   - **Ed25519 signed request headers**: `X-CCCC-Device-Id`,
     `X-CCCC-Device-Timestamp` (enforced within a ±300s replay window), and
     `X-CCCC-Device-Signature` over
     `cccc-req-v1\n{METHOD}\n{PATH_AND_QUERY}\n{TIMESTAMP}`; or
   - **Per-device bearer token**: `Authorization: Bearer dev_<random>`.
4. `auth.rs` enforces a default-deny `DeviceScope` matrix on every request:
   - `GET/HEAD` and `/api/v1/push/devices*` require `read`;
   - `/reply`, `/send`, `/reply-request/answer`, and `/read` require `reply`;
   - `/headless/control` (permission / interaction / cancel) requires `approve`;
   - Admin endpoints (`/api/v1/devices`, `/api/v1/access-tokens`, terminal,
     filesystem, etc.) always reject companion devices with `403`.

## 3. Immediate Revocation Propagation

- Calling `DELETE /api/v1/devices/{device_id}` atomically sets `revoked_at`,
  wipes `token_hash`, and purges all push targets bound to that `device_id`
  from `push_devices.yaml`.
- Authentication reads `companion_devices.yaml` live on every request (and on
  long-lived SSE re-validation via `Principal::current`) with **no in-memory
  allowlist cache**, so both bearer tokens and Ed25519 signed headers are
  rejected with `401 Unauthorized` immediately after revocation.

## 4. Wake-Only Push Payload & APNs Coexistence (Zero Content Leakage)

- `PushWakePayload` (`crates/cccc-contracts/src/companion.rs`) is defined with
  `#[serde(deny_unknown_fields)]` and strictly two fields: `host_id` and
  `event_kind` (`waiting_reply` | `waiting_approval` | `member_error` |
  `done_unread`).
- Native iOS APNs notifications use `build_apns_wake_envelope` with
  `apns-push-type: alert` and `mutable-content: 1`, emitting a static generic
  fallback `aps.alert` derived solely from `event_kind` (e.g., `title: "4C"`,
  `body: "Approval needed" | "Reply needed" | "Member needs attention" | "New update"`,
  `sound: "default"`) plus `host_id` and `event_kind`. Zero message text, group
  title, or actor name ever leaves the host to APNs; the iOS Notification
  Service Extension wakes and fetches lightweight summaries from
  `GET /api/v1/needs-you` over the authenticated device channel.
- APNs credentials (`key_id`, `team_id`, `bundle_id`, `private_key_path` pointing
  to the Apple `.p8` file) are loaded silently in-process from
  `$CCCC_HOME/apns_config.yaml` (`0600`) or `CCCC_APNS_*` environment variables,
  never persisted in the repository or emitted in `Debug`/logs.
- Existing PWA `web_push` subscriptions and VAPID delivery remain 100% intact
  and operate independently alongside native APNs/FCM wake targets.

## 5. Offline Idempotency

- Message replies and structured `reply-request/answer` calls map
  `idempotency_key` onto the existing append-only ledger `client_id`
  deduplication path (no second state store).
- Non-ledger control calls (`headless_control` `permission` / `interaction` /
  `cancel`) persist `(action, SHA-256(payload)) -> receipt` in
  `action_idempotency.json`. Replaying the same `idempotency_key` with matching
  parameters returns the original receipt (`replayed: true`) without executing
  a second approval; reusing the key with different parameters returns
  `idempotency_conflict`.
