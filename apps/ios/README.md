# CCCC iOS Companion (`apps/ios`)

Native SwiftUI companion client for CCCC (iOS 17+, Swift 6).
Strict companion boundary: no daemon, no local agent runtime, and no transcript pre-fetching.

## Architecture

- **`CCCCCompanionCore`** (Swift Package target):
  - Data contracts aligned 1:1 with Issue #22 (`NeedsYouItem`, `NeedsYouSummary`, `DevicePairingPayload`, `PairingExchangeRequest/Response`, `PushWakePayload`, `IdempotentActionReceipt`).
  - `ClientCoreAdapter` protocol boundary: ships with `LANHTTPClientAdapter` (Ed25519 request signing + Keychain bearer token + legacy fallback), `PreviewClientAdapter`, and `CompositeClientAdapter`. Replacing the transport with UniFFI bindings from Issue #23 (`crates/cccc-client-core`) requires only a new `ClientCoreAdapter` implementation with zero UI changes.
  - `DeviceIdentityStore` (CryptoKit Ed25519 + Keychain), `QRPairingParser`, `HostStore`, `OfflineActionQueue` (disk-persisted, idempotency-keyed, host-isolated), `CompanionStore`, `WakeNotificationEnricher`, and `SharedSnapshotBridge`.
- **`CCCCCompanionUI`** (Swift Package target):
  - Cross-host `Needs You` inbox (`Needs you` / `Working` / `Settled`), host/group filters, search, virtualized `LazyVStack`.
  - One-tap Approve/Deny, quick choice chips, text + on-device Speech dictation quick reply, and collapsed on-demand group context loading.
  - AVFoundation QR pairing scanner, host & scope management with isolated single-host revocation, Face ID/Touch ID lock (`LocalAuthentication`), APNs wake-only + interactive notifications (`NEEDS_YOU_APPROVAL` / `NEEDS_YOU_REPLY`) + badge count sync, WidgetKit & ActivityKit Live Activity views.
- **`CCCCCompanion.xcodeproj`**:
  - `CCCCCompanion` (iOS App)
  - `CCCCCompanionNotificationService` (`UNNotificationServiceExtension`: enriches wake-only APNs payloads directly from the paired host)
  - `CCCCCompanionWidgets` (Home Screen / Lock Screen Widget + Dynamic Island / Lock Screen Live Activity)

## Signing & APNs Setup

Never commit real Team IDs, provisioning profiles, certificates, or `.p8` keys.
Create `apps/ios/Config/Signing.local.xcconfig` (gitignored) with your Apple Developer settings:

```xcconfig
DEVELOPMENT_TEAM = YOUR_TEAM_ID
CCCC_BUNDLE_ID_PREFIX = com.yourorg.cccc.companion
CCCC_APP_GROUP_ID = group.com.yourorg.cccc.companion
CCCC_APS_ENVIRONMENT = development
```

## Build & Verify

```bash
# Core unit tests (Ed25519 signing, QR parsing, offline idempotent queue, multi-host isolation)
cd apps/ios && swift test

# Full iOS App + NotificationServiceExtension + WidgetExtension build (iOS Simulator)
xcodebuild -project apps/ios/CCCCCompanion.xcodeproj \
  -scheme CCCCCompanion \
  -destination 'generic/platform=iOS Simulator' \
  CODE_SIGNING_ALLOWED=NO \
  build
```
