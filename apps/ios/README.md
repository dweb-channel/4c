# CCCC iOS Companion (`apps/ios`)

Native SwiftUI companion client for CCCC (iOS 17+, Swift 6).
Strict companion boundary: no daemon, no local agent runtime, and no transcript pre-fetching.

## Architecture

- **`CCCCCompanionCore`** (Swift Package target):
  - Data contracts aligned 1:1 with Issue #22 (`NeedsYouItem`, `NeedsYouSummary`, `DevicePairingPayload`, `PairingExchangeRequest/Response`, `PushWakePayload`, `IdempotentActionReceipt`).
  - `ClientCoreAdapter` protocol boundary:
    - **`RustClientCoreAdapter`** (enabled automatically when `Frameworks/CcccClientCoreFFI.xcframework` is built): bridges `KeychainSecretStore` to Rust `SecureStore` callbacks (shared App/Extension access group, pure Ed25519 signing without plaintext bearer tokens, 401 clock-skew/identity verification, SQLite offline idempotent queue, `pair(baseUrl:qrPayload:...)`, `markRead`, and push registration).
    - **`LANHTTPClientAdapter`** (automatic fallback on clean checkouts without prebuilt XCFramework): pure Ed25519 request signing with 401 host-identity clock-skew retry, `issue_device_token: false` support, `POST /api/v1/groups/{group_id}/inbox/user/read`, and disk-persisted `OfflineActionQueue`.
    - **`PreviewClientAdapter`** + **`CompositeClientAdapter`** for multi-host isolation and offline preview.
- **`CCCCCompanionUI`** (Swift Package target):
  - Cross-host `Needs You` inbox (`Needs you` / `Working` / `Settled`), host/group filters, search, virtualized `LazyVStack`.
  - One-tap Approve/Deny, quick choice chips, text + on-device Speech dictation quick reply, and collapsed on-demand group context loading.
  - AVFoundation QR pairing scanner (auto-reads reachable `base_url` from QR with optional override), host & scope management with isolated single-host revocation, Face ID/Touch ID lock (`LocalAuthentication`), APNs wake-only + interactive notifications (`NEEDS_YOU_APPROVAL` / `NEEDS_YOU_REPLY`) + badge count sync, WidgetKit & ActivityKit Live Activity views.
- **`CCCCCompanion.xcodeproj`**:
  - `CCCCCompanion` (iOS App)
  - `CCCCCompanionNotificationService` (`UNNotificationServiceExtension`: enriches wake-only APNs payloads directly from the paired host)
  - `CCCCCompanionWidgets` (Home Screen / Lock Screen Widget + Dynamic Island / Lock Screen Live Activity)

## Building Rust `cccc-client-core` XCFramework (Optional)

Clean checkouts compile out-of-the-box without prebuilt Rust binaries (falling back to `LANHTTPClientAdapter`).
To link the shared Rust `crates/cccc-client-core` UniFFI engine:

```bash
# Install iOS Rust targets once
rustup target add aarch64-apple-ios aarch64-apple-ios-sim

# Build CcccClientCoreFFI.xcframework and stage CcccClientCore.swift
./apps/ios/scripts/build-rust-xcframework.sh
```

`apps/ios/Package.swift` automatically detects `Frameworks/CcccClientCoreFFI.xcframework` and enables `RustClientCoreAdapter` with zero UI changes.

## Signing & APNs Setup

Never commit real Team IDs, provisioning profiles, certificates, or `.p8` keys.
Create `apps/ios/Config/Signing.local.xcconfig` (gitignored) with your Apple Developer settings:

```xcconfig
DEVELOPMENT_TEAM = YOUR_TEAM_ID
CCCC_BUNDLE_ID_PREFIX = com.yourorg.cccc.companion
CCCC_APP_GROUP_ID = group.com.yourorg.cccc.companion
CCCC_KEYCHAIN_GROUP_SUFFIX = com.yourorg.cccc.companion.shared
CCCC_APS_ENVIRONMENT = development
```

## Build & Verify

```bash
# Core unit tests (Ed25519 signing, QR parsing, offline idempotent queue, multi-host isolation, RustClientCoreAdapter bridge)
cd apps/ios && swift test

# Full iOS App + NotificationServiceExtension + WidgetExtension build (iOS Simulator)
xcodebuild -project apps/ios/CCCCCompanion.xcodeproj \
  -scheme CCCCCompanion \
  -destination 'generic/platform=iOS Simulator' \
  CODE_SIGNING_ALLOWED=NO \
  build
```
