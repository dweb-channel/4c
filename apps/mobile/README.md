# 4C mobile shell (approval surface)

A Tauri 2 mobile app (iOS/Android) that does one job: show what is
waiting for the user and let them answer it from the phone. It is not a
second Web UI. Stacks on the desktop shell (`apps/desktop/`, PR #7).

## What exists today

- `crates/cccc-client-core/` — pure Rust, no GUI/network deps:
  pairing-payload parsing and endpoint validation, the versioned
  persisted pairing record (`stored.rs`; loading re-runs every pairing
  rule), the Waiting queue model (including each Group's summary
  `revision`), branding parsing, and request construction for the
  daemon's existing HTTP API (`GET /api/v1/reply-requests/summary`,
  `GET /api/v1/groups/{id}/reply-requests/pending`,
  `POST /api/v1/groups/{id}/messages/{event}/reply-request/answer`,
  `GET /api/v1/branding` and its same-origin logo asset).
  Structured questions follow `crates/cccc-contracts/src/reply_question.rs`;
  a malformed question degrades to free-text only.
- `src-tauri/` — commands `status` / `pair` / `unpair` / `waiting` /
  `branding` / `answer`. The bearer token never enters the webview:
  pairing is parsed in Rust, persisted in the platform secret store
  (see Security model), requests are built and sent in Rust, and the UI
  receives only display data and the queue model. Agent text is
  rendered with `textContent` only.
  - One `reqwest` client (rustls, 15s total timeout, redirects refused,
    2 MiB response cap) lives for the app's lifetime, so TLS sessions
    and connections to the tunnel are reused.
  - `waiting` fetches per-Group pending pages concurrently (up to 4,
    summary order kept) and reuses a Group's last page while its summary
    `revision` is unchanged; a Group that fails to load degrades to
    "state unknown" instead of blanking the queue.
- `ui/index.html` — single page: paste pairing code (skipped when a
  saved pairing loads), Waiting list, one-tap option buttons
  (recommended marked), free-text reply, Unpair. It refreshes on
  returning to the foreground and every 15s while visible (nothing polls
  in the background); refreshes never overlap. Rendering is keyed and
  incremental: an unchanged queue touches no DOM, an answered item is
  removed at once without re-rendering the others, and a reply draft
  survives a refresh. QR scanning is not wired yet; the payload format
  is identical.
- Branding: after pairing, the header shows the daemon's configured
  product name and logo (`GET /api/v1/branding`). The logo is fetched in
  Rust with the token — only same-origin branding asset paths, only
  `image/*` types, at most 512 KiB — and handed to the webview as a
  `data:` URL; it is refetched only when branding `updated_at` changes.
  **The OS launcher (home-screen) icon stays the bundled one**: iOS and
  Android fix it at build time.

Like the desktop shell, `apps/mobile/` is a separate Cargo workspace
excluded from the root, so root builds and CI need no mobile SDKs.
Versions are pinned to the release identity by
`scripts/check_release_versions.py`.

## Pairing

The desktop/Web UI shows a QR code; the phone scans (or pastes) it:

```
cccc://pair?v=1&endpoint=<url-encoded https origin>&token=<access token>&name=<label>
```

- The token is an existing daemon access token (Bearer auth); pairing
  mints nothing new. **The QR is a bearer credential** — a screenshot
  of it is a password. The daemon side should show it only to an
  authenticated admin, briefly, and ideally mint a dedicated
  phone-scoped token that can be revoked independently (access tokens
  already support per-token group scoping and revocation).
- Endpoint must be `https` (the tunnel — Cloudflare Tunnel, Tailscale,
  or Connect — terminates TLS); plain `http` is accepted only for
  loopback dev. Userinfo, paths, unknown keys, and oversized payloads
  are refused.
- No 4C cloud: the phone talks directly to the user's daemon through
  their tunnel.

## Security model

- Token storage: the pairing record (endpoint, token, name) survives
  app restarts and is never put in webview storage.
  - iOS (and macOS dev builds): the Keychain, via the `keyring` crate's
    Apple-native backend.
  - Android: **not yet Keystore-backed.** The record is a `0600` file
    in the app-private data directory (sandboxed per app, but not
    encrypted with a Keystore key). Moving it under the Android Keystore
    is a release blocker for Android.
  - A saved record that is unreadable, from a newer app, or that fails
    the pairing rules is not used; the app shows why and asks to pair
    again. Unpair removes it from memory and storage.
- Transport: TLS via the tunnel; the app pins nothing today — decide
  whether tunnel hostnames are stable enough to pin.
- The webview gets no filesystem/shell capabilities (`core:default`
  only) and a CSP that allows connections only to https/loopback and
  images only from the app itself or `data:` URLs.

## Push notifications (design, not implemented)

The daemon already has Web Push (VAPID) for browsers
(`crates/cccc-web/src/web_push/`). Native push is different plumbing:

- iOS needs APNs, Android needs FCM; both need a sender identity
  (Apple Developer account + APNs key, Firebase project) and a relay
  the daemon can reach — the daemon cannot hold APNs/FCM credentials
  for every self-hoster, so this implies either a small 4C-operated
  relay (device token in, wake-up ping out, no message content) or
  per-user credentials. That is a product decision, not a detail.
- Payloads should carry no question text: a silent wake-up, then the
  app fetches the queue over the tunnel. Notification actions
  (approve from the lock screen) come after that.
- Until then: poll on foreground/refresh. The summary endpoint is
  cheap and revision-aware.

## Distribution constraints

- Apple/Google review, signing identities, and store listings are
  maintainer-owned, like desktop signing. TestFlight / Play internal
  testing first.
- Store builds cannot use the desktop updater; updates ship through
  the stores, so the app must tolerate daemon versions newer and older
  than itself (the API envelope check already refuses foreign shapes).

## Build

Prerequisites: Rust 1.92+ (`apps/mobile/rust-toolchain.toml` pins Rust
1.94.0 for this workspace, overriding the root 1.91.0 pin; `rustup`
installs it automatically), Tauri CLI, Xcode (iOS) or Android SDK/NDK.
`cargo tauri ios init` / `cargo tauri android init` generate the
platform projects (not checked in yet); then `cargo tauri ios dev` /
`cargo tauri android dev`. The pure core verifies anywhere:
`cargo test -p cccc-client-core`. Release builds use the workspace
`[profile.release]` (opt-level 3, thin LTO, one codegen unit, stripped;
panics still unwind so Tauri can turn a command panic into an error).

## Remaining before release

1. Android Keystore encryption of the saved pairing; QR camera scanning.
2. Daemon-side pairing QR + phone-scoped token minting/revocation UX.
3. Push relay decision + APNs/FCM wiring; lock-screen actions.
4. Icons, store metadata, signing, review.
5. Task status view (read-only) if the approval surface proves out.
