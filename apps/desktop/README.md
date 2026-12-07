# 4C Desktop Shell

A native Tauri 2 shell around the existing 4C Web UI. The shell does not
reimplement the UI: it makes sure the daemon is running, then opens a native
window onto the Web UI served by that daemon. The Web UI assets are embedded
in the `cccc` binary (`crates/cccc-web`, `rust-embed` over the Vite build in
`web/dist`).

This is an initial shell structure, not yet a release-ready
desktop distribution. The maintainer-supplied signing keys, real icons,
sidecar packaging, and release workflow listed below are still required
before publishing installers.

## Architecture

```text
┌──────────────────────────────┐       http://127.0.0.1:8848
│ Tauri shell                  │ ─────────────────────────► ┌──────────────┐
│                              │                            │ cccc daemon  │
│  cccc-shell-core             │   spawn `cccc --headless`  │ + Web UI     │
│  - discover cccc binary      │ ─────────────────────────► │ (embedded    │
│  - probe /api/v1/ready       │      only if down          │  web/dist)   │
│  - wait until ready          │                            └──────────────┘
│                              │
│  src-tauri                   │
│  - native window             │
│  - updater + restart prompt  │
└──────────────────────────────┘
```

| Path | Contents |
| --- | --- |
| `crates/cccc-shell-core/` | Pure Rust daemon lifecycle logic with no GUI dependencies |
| `src-tauri/` | Tauri 2 application: window and updater |
| `ui/index.html` | Local fallback page shown while the daemon starts or if startup fails |
| `src-tauri/icons/` | Placeholder icons ported from the prototype |

The shell is a launcher plus window, not a second client. State,
authentication, and realtime updates remain in the daemon and Web UI.

## Why a separate Cargo workspace?

`apps/desktop/` is a separate Cargo workspace and is listed in the root
workspace's `exclude` array. That keeps the root workspace independent from
desktop GUI system libraries:

- Root `cargo build --workspace`, Clippy, tests, and existing CI do not need
  GTK, WebKitGTK, WebView2, or macOS GUI frameworks.
- The desktop app has its own `Cargo.lock`, so Tauri dependency updates do
  not churn the daemon lockfile.
- `cccc-shell-core` is the desktop workspace's default member, so ordinary
  desktop-workspace test commands exercise the pure Rust lifecycle logic
  without building Tauri.
- Current Tauri 2 releases require Rust 1.92 or newer, while the root
  workspace pins Rust 1.91. `apps/desktop/rust-toolchain.toml` pins Rust
  1.94.0 for this workspace; `cccc-shell-core` itself stays Rust
  1.91-compatible.

The tradeoff is deliberate duplication: the desktop version must be bumped
with the root version, and desktop CI must be added separately when the
maintainer is ready to own GUI runners. See [Proposed CI](#proposed-ci).

## Daemon lifecycle

On startup the shell:

1. Finds the Web UI address: the binding the daemon recorded (see
   [Finding the live binding](#finding-the-live-binding)), then the port
   from `CCCC_WEB_PORT`, defaulting to `8848`. Missing, malformed, and
   zero values fall back to `8848`.
2. Probes `GET http://<host>:<port>/api/v1/ready` and parses the
   standard success envelope as JSON, requiring `"web":"ready"` in the
   result. An unrelated HTTP service occupying the port — including one
   that merely quotes those strings — is therefore not mistaken for 4C.
3. If the probe fails, discovers the `cccc` binary and spawns
   `cccc --headless`, passing the resolved port through `CCCC_WEB_PORT`
   (a saved Web Access setting still takes precedence in the daemon).
4. Polls readiness for up to 30 seconds, re-reading the recorded binding
   each round, then navigates the window from the local fallback page to
   the address that answered. By default that is
   `http://127.0.0.1:8848/`. If the spawned daemon exits first (home-lock
   race, port taken, startup crash), the shell fails fast with the exit
   status instead of probing for the full timeout; if the Web UI answers
   anyway, another shell or daemon won the race and that counts as success.
5. If startup fails, leaves the fallback page visible with the error and
   keeps probing every 2 seconds, navigating as soon as the daemon
   answers — a daemon that needed longer than the ready timeout, or one
   started manually after fixing the reported problem, still replaces
   the error page without a shell restart.

Binary discovery order:

1. `$CCCC_BIN`
2. Bundled sidecar named `cccc` (`cccc.exe` on Windows) next to the shell
   executable
3. `~/.local/bin/cccc` (`cccc.exe` on Windows)
4. `PATH`

An explicit `$CCCC_BIN` is used even if it does not exist, so a
misconfiguration fails against the configured path instead of silently
starting a different daemon binary. Candidates must be executable files.
Relative `PATH` entries (including the empty entry, which means the
current directory) are skipped, and there is no bare-name fallback: on
Windows a bare name resolves through the current directory before `PATH`,
so a planted `cccc.exe` where the shell was launched from must not win.
When nothing is found and no daemon is answering, the fallback page says
so and points at `CCCC_BIN`.

**Closing the shell does not kill the daemon.** The spawned daemon is
detached from the shell's process group and console, and the shell contains
no exit handler that stops it. Agents keep working after the window closes.
A future “Quit 4C entirely” action must stop the daemon explicitly.

### Finding the live binding

The daemon CLI resolves its Web binding from flags, the saved Web Access
host/port setting, `CCCC_WEB_HOST`/`CCCC_WEB_PORT`, then the default, and
records what it actually bound in `<CCCC_HOME>/daemon/web_runtime.json`
(`CCCC_HOME` defaults to `~/.cccc`). On every probe round the shell reads
that record first and falls back to the environment/default loopback
port, so a saved custom port or host is followed without the shell
re-implementing the precedence. Wildcard (`0.0.0.0`, `::`) and `localhost`
bindings are opened on `127.0.0.1`.

### Shell behavior

- **Startup output:** a spawned daemon's stdout/stderr go to
  `<app log dir>/daemon-spawn.log` (truncated per spawn); when startup
  fails, its last lines are shown on the fallback page.
- **Single instance:** a second launch focuses the existing window
  (`tauri-plugin-single-instance`). At most one starter/recovery watcher
  runs at a time; the watcher stops when the window is closed. On macOS,
  clicking the Dock icon after closing the window recreates it.
- **Navigation policy:** the window shows only the bundled fallback page
  and the daemon Web UI origin as its top-level page. A top-level load of
  any other `http(s)`/`mailto` URL is stopped, opened in the system
  browser, and the window returns to the page it was on;
  `window.open`/`target=_blank` also open in the system browser. The policy
  is applied from main-frame page-load events, not `on_navigation`: on
  macOS WKWebView reports iframe navigations there too, and the Web UI's
  cross-origin frames (Connect remote workbenches, presentation previews)
  must keep working. The decision itself is the tested
  `cccc_shell_core::navigation::top_level_policy`.
- **Version handshake:** the daemon records its `version` in
  `web_runtime.json`. When a bundled-sidecar shell finds an already-running
  daemon that is *older* (semver) or has no recorded version, it offers a
  restart: `cccc daemon stop --keep-agents`, then the normal start. A newer
  daemon is never restarted onto the older bundled one. If the stop fails
  (daemons predating `--keep-agents` refuse it), the shell says so and
  leaves the running daemon alone. With a daemon from `CCCC_BIN`/PATH
  (development) the mismatch is only logged, since a restart could start
  the same old binary.
- **Branding:** the window title follows the Web UI product name and the
  icon follows the branding PNG (`/apple-touch-icon.png`), re-read every 5s
  and on focus; the icon is refetched only when branding changes. Window
  icons show in the Windows taskbar and on Linux. On macOS the Dock icon
  follows a custom logo/favicon and returns to the bundle icon when it is
  cleared; this is the shell's single `unsafe` call
  (`-[NSApplication setApplicationIconImage:]`, under a local `#[expect]`;
  the workspace denies `unsafe` and `cccc-shell-core` forbids it). A custom
  logo that is not PNG (SVG, JPEG) leaves the default icon, matching the
  daemon's touch-icon route.
- **Smooth start:** the window stays hidden until the fallback page has
  painted (no blank frame), readiness is polled every 100ms, and release
  builds use LTO with one codegen unit.

### Known lifecycle limitations

- Tray icon, Waiting-count badge, native notifications, deep links, and
  package-manager distribution are not implemented yet.
- Links that must complete a sign-in inside the window would now open in
  the system browser; no such flow exists in the Web UI today.

## Development

### Pure Rust core

These commands run headlessly, with the toolchain pinned in
`apps/desktop/rust-toolchain.toml`:

```bash
cd apps/desktop
cargo test -p cccc-shell-core --locked
cargo fmt --all --check
cargo clippy -p cccc-shell-core --all-targets --locked -- -D warnings
```

### Tauri application

The GUI package requires Rust 1.92 or newer; `apps/desktop/rust-toolchain.toml`
pins 1.94.0, which `rustup` installs automatically:

```bash
cd apps/desktop
cargo check -p cccc-desktop --locked
```

Install the Tauri CLI once if you want `cargo tauri dev` / `cargo tauri
build`:

```bash
cargo install tauri-cli --version '^2' --locked
cd apps/desktop
cargo tauri dev
```

During development the shell finds `cccc` through `$CCCC_BIN`, a sidecar
next to the shell executable, `~/.local/bin/cccc`, or `PATH`. Set
`CCCC_BIN=/path/to/cccc` to test a specific daemon build.

### Per-OS build prerequisites

- **Linux:** Rust 1.92+, a C toolchain, GTK 3 and WebKitGTK 4.1 development
  packages, and librsvg. On Debian/Ubuntu:

  ```bash
  sudo apt install build-essential libgtk-3-dev libwebkit2gtk-4.1-dev librsvg2-dev
  ```

  AppImage bundling may also require `patchelf` and the usual Tauri Linux
  bundling tools for the target distribution.

- **macOS:** Rust 1.92+, Xcode Command Line Tools, and the Rust target for
  the architecture being built (`aarch64-apple-darwin` and/or
  `x86_64-apple-darwin`).

- **Windows:** Rust 1.92+ with the MSVC target, Microsoft C++ Build Tools
  with the desktop C++ workload, and the Microsoft Edge WebView2 runtime.

## Bundling the `cccc` sidecar

Release builds should ship one versioned bundle: the shell installer
contains the matching `cccc` daemon as a Tauri sidecar, and an update
replaces both together. Separate shell and daemon update channels would let
the two drift across protocol changes.

`bundle.externalBin` is intentionally empty in the checked-in
`tauri.conf.json`, so development builds do not fail when no sidecar binary
has been staged. A release build must stage the daemon with Tauri's
target-triple suffix and enable `externalBin` for that build:

```bash
cd apps/desktop
mkdir -p src-tauri/binaries
cp /path/to/cccc src-tauri/binaries/cccc-aarch64-apple-darwin
cargo tauri build \
  --config '{"bundle":{"externalBin":["binaries/cccc"]}}'
```

Use the actual target triple for the build, for example
`cccc-x86_64-unknown-linux-gnu`, `cccc-x86_64-apple-darwin`, or
`cccc-x86_64-pc-windows-msvc.exe` on Windows. Tauri installs the sidecar as
`cccc` (`cccc.exe` on Windows) next to the shell executable, which is where
`cccc-shell-core` looks after `$CCCC_BIN`.

Staged sidecar binaries are build artifacts and must not be committed;
`apps/desktop/.gitignore` ignores `src-tauri/binaries/`.

## Auto-update

The updater is wired through `tauri-plugin-updater`. No JavaScript
capability is granted yet; update checks and the restart prompt are driven
from Rust. While the placeholder public key is in place (below), the
update checker does not run at all: the placeholder can never verify a
signature, so checking would only download installers that are then
rejected.

- **Endpoint:**
  `https://github.com/dweb-channel/4c/releases/latest/download/latest.json`
- **Check cadence:** on startup, then every 6 hours.
- **UX:** silent download and install in the background. After installation,
  the shell emits `cccc://update-ready` and shows a restart prompt. If the
  user declines, the same version is not downloaded again in that process,
  but the restart is re-offered at the next check instead of one declined
  prompt becoming a permanent dead end.
- **Signed version required:** `requireSignedVersion` is `true`. The
  endpoint response is not itself signed, so without this a crafted
  `latest.json` could pair an inflated version with an older genuine
  artifact's URL and signature and force a downgrade. It is enabled from
  the start, before any release exists that would need re-signing.
- **Windows:** the Tauri updater launches the passive installer and exits
  the shell, so the in-window restart prompt may not be shown there.
- **Updater artifacts:** `bundle.createUpdaterArtifacts` is `true`.
- **Public key:** `plugins.updater.pubkey` in `tauri.conf.json` is the
  clearly marked placeholder
  `PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY`. Updates cannot verify
  until the maintainer replaces it with the real minisign public key.

### Updater signing custody

Tauri updater artifacts are minisign-signed. The maintainer must generate
the keypair, for example with:

```bash
cargo tauri signer generate
```

Then:

1. Put the public key in `src-tauri/tauri.conf.json` under
   `plugins.updater.pubkey`.
2. Store the private key and its password in CI secrets
   (`TAURI_SIGNING_PRIVATE_KEY` and
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`).
3. Keep an offline backup under maintainer custody.

Losing the private key means existing installs can never verify another
auto-update. Rotating it requires shipping an intermediate release signed
with the old key that contains the new public key; plan custody before the
first public desktop release.

Updater signing is separate from operating-system code signing:

- macOS still needs an Apple Developer ID certificate and notarization, or
  first install hits Gatekeeper warnings.
- Windows still needs Authenticode signing, or first install hits
  SmartScreen warnings.
- Linux package repositories, if added later, have their own signing keys.

Verified updates do not remove first-install OS trust prompts.

## Post-update daemon handshake

The shell reads the daemon's identity from `CCCC_HOME` rather than from a
public endpoint: the daemon records its `version` (and `runtime_id`) in
`daemon/web_runtime.json`, which only the local user can read. Nothing new
is disclosed over HTTP.

When a bundled-sidecar shell finds an already-running daemon whose record
names a different version, or no version (it predates the field), and the
record describes the address that answered, it asks once per daemon start
whether to restart the daemon. Accepting runs `cccc daemon stop
--keep-agents` with the bundled binary, shows the fallback page, and starts
the bundled daemon; agents keep running. Declining leaves the old daemon in
place. The shell never restarts the daemon silently. On Windows there is an additional packaging
risk: a running sidecar `cccc.exe` may lock the file the passive updater
installer needs to replace. Release testing must cover updating while the
daemon is running on every OS.

## Versioning

Ship one versioned bundle. The shell, sidecar daemon, installer, and
updater metadata all carry the same product version.

The version currently appears in three places and must be bumped together:

- root `Cargo.toml` → `workspace.package.version`
- `apps/desktop/Cargo.toml` → `workspace.package.version`
- `apps/desktop/src-tauri/tauri.conf.json` → `version`

All three are `0.4.65` in this change, and
`scripts/check_release_versions.py` now rejects drift between them (with
contract tests in `tests/test_release_versions.py`), so a version bump
that forgets the desktop shell fails the existing release check.

The root README is intentionally not modified here. The shell is not yet
downloadable or signed, so this file is the entry point until the release
workflow exists; user-facing install instructions belong in the root README
only once there is a real installer to link to.

## Release workflow outline

No release workflow is added in this change. The proposed workflow, to be
owned by the maintainer with the signing secrets, is:

1. Trigger on the same version tag as the standalone `cccc` release, or on
   a maintainer-approved desktop release tag that maps to the same product
   version.
2. Build the Web UI and `cccc` sidecar from the tagged commit for each
   target: macOS Apple Silicon, macOS Intel if supported, Windows x64, and
   Linux x64.
3. Stage each sidecar under `apps/desktop/src-tauri/binaries/` with its
   target-triple suffix.
4. Build and bundle the shell with `tauri-apps/tauri-action`, passing the
   `externalBin` config override shown above.
5. Sign updater artifacts with the minisign CI secrets; sign and notarize
   macOS bundles; Authenticode-sign Windows installers.
6. Upload installers, updater artifacts, `latest.json`, and checksums to a
   draft GitHub Release. Coordinate asset names with the existing
   standalone-archive release so neither workflow overwrites the other.
7. Install the previous desktop version, leave its daemon running, and
   verify the update path on each OS before publishing the draft.
8. Publish the release. The updater endpoint resolves through GitHub's
   `releases/latest/download/latest.json`, so `latest.json` must be present
   on the published latest release.

## Proposed CI

`.github/workflows/shells.yml` runs the pure cores of both shells
(`cccc-shell-core` here, `cccc-client-core` in `apps/mobile`) on Linux for
changes under `apps/`: `cargo fmt --all --check`, Clippy with
`-D warnings`, and tests, using each workspace's pinned toolchain. It is
not part of `ci-required` yet. The remaining proposed jobs are:

| Job | Runner | Checks |
| --- | --- | --- |
| `desktop-core` | macOS, Windows (Linux runs in `shells.yml`) | Pinned Rust (1.94.0); `cargo fmt --all --check`; Clippy and tests for `cccc-shell-core` |
| `desktop-gui` | Linux with GTK/WebKitGTK, macOS, Windows | Pinned Rust (1.94.0); `cargo check -p cccc-desktop --locked`; Clippy for `cccc-desktop` |
| `desktop-bundle` | Same GUI matrix, nightly or manual first | Stage a sidecar, run `cargo tauri build`, verify the installed sidecar sits next to the shell |

Start `desktop-gui` and `desktop-bundle` as non-required jobs, fix platform
flakiness, then promote the stable subset to required checks. The existing
root CI remains unchanged and does not need GUI libraries.

## Icons

The PNG and ICO files under `src-tauri/icons/` are placeholders ported from
the prototype. There is no `icon.icns` yet, and it is intentionally not
referenced in `tauri.conf.json` until a real file exists. Before release,
generate the full icon set from the real 4C logo, including `.icns` for
macOS and the final `.ico` for Windows, and add `icons/icon.icns` back to
the bundle icon list.

## Security notes for release review

- `app.security.csp` is currently `null`, inherited from the prototype,
  because the window's real content is the daemon Web UI served from
  loopback. The local fallback page is static. Revisit CSP and Tauri
  capabilities before release, especially before granting the Web UI any
  Tauri JavaScript commands.
- The updater endpoint is HTTPS on GitHub Releases and artifacts must
  verify against the minisign public key before installation.
- The shell probes only loopback. It does not expose the daemon on a new
  network interface.

## Mobile reuse path

Tauri 2 can target iOS and Android from the same Rust application shell, but
the mobile product should be an approval surface, not a full desktop
client: Waiting queue, one-tap approve/reply, and task status, connected to
the home daemon through the existing Connect/Tunnel/Tailscale path with QR
pairing and APNs/FCM push.

The shared piece to extract first is a future `cccc-client-core` crate:
daemon API client, event subscription, and Waiting-queue state model. That
crate would serve desktop tray/notifications and mobile alike.
`cccc-shell-core` is intentionally narrower: desktop daemon discovery,
readiness probing, and process startup do not map directly to a phone,
where the daemon runs elsewhere.

## Maintainer must supply

Before a public desktop release, the maintainer must provide or decide:

1. Minisign updater keypair, public key in `tauri.conf.json`, private key
   and password in CI secrets, and offline backup/custody policy.
2. Apple Developer ID signing and notarization credentials.
3. Windows Authenticode signing credentials.
4. Real application icons, including `icon.icns`.
5. Release workflow using `tauri-action` or equivalent, including sidecar
   staging, `latest.json` publication, and coordination with the existing
   standalone release assets.
6. Desktop CI runners and required-check policy.
7. Release testing of the post-update daemon restart prompt while the old
   daemon is running, on every OS.
8. Final bundle identifier, product name, installer formats, and supported
   OS/architecture matrix.
