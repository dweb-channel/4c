# CCCC Android Companion (`apps/android`)

Native Kotlin / Jetpack Compose companion client for CCCC (Android 8.0 / API 26+, targetSdk 35).
Strict companion boundary: no local daemon or agent runtime runs on the phone.

## Features

- **Shared Rust Core (`crates/cccc-client-core` via UniFFI)**: Ed25519 request signing (no plaintext bearer tokens), automatic `LAN -> Direct -> E2EE Relay` routing with DHCP self-healing, isolated per-host state and revocation, and SQLite-backed offline idempotent action queues.
- **Cross-Host `Needs You` Inbox**: Prioritized `Waiting approval`, `Waiting reply`, `Member error`, and `Done unread` items with inline approve/reject, option chips, quick reply, voice input, and reply-request dismissal.
- **Group Chat Access**: Tap any item or group to lazily load recent messages and send instructions directly to `@foreman`. While a message is being submitted, you can keep drafting the next one. The send button is disabled for that group until the submission returns. The app distinguishes queued offline messages from confirmed sends.
- **Native Device Capabilities**: CameraX + ZXing QR pairing (no Google Play Services hard dependency), `cccc://pair` deep links, Android Keystore AES-256-GCM secret storage, BiometricPrompt app lock, Jetpack Glance home-screen widget, and `en` / `zh-CN` / `ja` localization.

See [PARITY.md](PARITY.md) for detailed iOS/Android contract alignment.

## Installing a Built APK

1. Copy the built `.apk` to your Android phone and open it to install (allow installing from unknown sources if prompted), or install over USB:
   ```bash
   adb install -r dist/android/4C-companion-0.1.0-arm64-v8a-release.apk
   ```
2. Open CCCC on your computer, generate a Companion Pairing QR code, and scan it in the Android app (or paste the `cccc://pair?...` link / JSON).

## Building from Source

### Prerequisites

- **JDK 17 or 21** (e.g., `brew install openjdk@21`)
- **Android SDK** with `platforms;android-35`, `build-tools;35.0.0`, and **Android NDK** (e.g., r27d)
- **Rust toolchain** matching `rust-toolchain.toml`, plus Android targets and `cargo-ndk`:
  ```bash
  rustup target add aarch64-linux-android x86_64-linux-android
  cargo install cargo-ndk --locked
  ```

### One-Command APK Build

```bash
# Universal debug APK (arm64-v8a + x86_64, includes Rust JNI core + unit tests)
./apps/android/scripts/build-apk.sh --debug

# Compact arm64-v8a APK for physical Android devices
./apps/android/scripts/build-apk.sh --release --abi arm64-v8a
```

For a debug JNI library only, run `./apps/android/scripts/build-rust-jni.sh --debug --abi arm64-v8a`. The APK builder uses optimized Rust libraries for both APK variants.

APK outputs are staged to `dist/android/` (gitignored) along with `SHA256SUMS`.

### Release Signing (Self-Signed or Distribution Keystore)

Android requires release APKs to be signed before installation. Keep your keystore **outside the repository** (never commit `*.jks`, `*.keystore`, or `signing.properties`).

1. Generate a local release keystore once:
   ```bash
   mkdir -p ~/.cccc/android-signing
   keytool -genkeypair -v \
     -keystore ~/.cccc/android-signing/4c-companion-release.jks \
     -alias 4c-companion \
     -keyalg RSA -keysize 2048 -validity 10000
   ```
2. Pass credentials via environment variables (or a gitignored `apps/android/signing.properties`):
   ```bash
   export CCCC_ANDROID_KEYSTORE_FILE="$HOME/.cccc/android-signing/4c-companion-release.jks"
   export CCCC_ANDROID_KEYSTORE_PASSWORD="your-store-password"
   export CCCC_ANDROID_KEY_ALIAS="4c-companion"
   export CCCC_ANDROID_KEY_PASSWORD="your-key-password"

   ./apps/android/scripts/build-apk.sh --release --abi arm64-v8a
   ```

Keep the same keystore for future updates so users can upgrade in place without losing paired hosts.

## Running Unit Tests

```bash
./apps/android/gradlew -p apps/android testDebugUnitTest --no-daemon
```

## Optional: Firebase Cloud Messaging (FCM) Wake-Only Push

`CcccWakePushMessagingService` ships as a zero-secret wake-only service skeleton. To wire a private Firebase project:
1. Place your `google-services.json` in `apps/android/app/` (already gitignored).
2. Add the Google Services Gradle plugin and `firebase-messaging` dependency, switch `CcccWakePushMessagingService` to extend `FirebaseMessagingService`, and forward `onNewToken` / `onMessageReceived` to `adapter.registerWakePushToken` / `WakePushCoordinator.handleWakeSignal`.
