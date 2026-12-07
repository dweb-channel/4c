# Releasing the 4C Desktop Shell — Maintainer Runbook

This is the runbook for turning the desktop shell in `apps/desktop/` into
signed, auto-updating installers. The workflow already exists
(`.github/workflows/desktop-release.yml`); it is **inert until you supply
the signing keys**. Nothing in this document contains secret material, and
nothing you generate while following it should ever be committed.

Read [README.md](README.md) first for the shell architecture, the daemon
lifecycle, and the known limitations that are still release blockers (in
particular the post-update daemon handshake).

## How the release pipeline works

Two workflows trigger on the same `v*` tag:

- `.github/workflows/release.yml` (existing) builds the standalone `cccc`
  archives and **creates the GitHub release** with the notes from
  `docs/release/v<version>_release_notes.md`.
- `.github/workflows/desktop-release.yml` builds the desktop shell for
  macOS Apple Silicon, macOS Intel (cross-built from the Apple Silicon
  runner), Windows x64, and Linux x64. Each job builds the matching `cccc`
  daemon from the tagged commit, stages it as the Tauri sidecar, builds and
  minisign-signs the bundle, and uploads workflow artifacts. A single
  publish job then waits for the daemon release to exist, assembles
  `latest.json` from all four targets with
  `scripts/build_desktop_latest_json.py`, and uploads installers,
  signatures, `desktop-SHA256SUMS.txt`, and finally `latest.json` to that
  same release.

Design points worth knowing before you change anything:

- `latest.json` must be on the daemon release because the shell's updater
  endpoint is
  `https://github.com/dweb-channel/4c/releases/latest/download/latest.json`.
- `tauri-action` runs in build-only mode. It never creates a release and
  never uploads `latest.json` from parallel matrix jobs, where four writers
  would race and the last one would win with a partial manifest. The
  publish job is the single writer.
- The publish job uploads bundles and signatures first and `latest.json`
  last, so an updater never reads a manifest pointing at a missing asset.
- There is still an unavoidable window between `release.yml` publishing the
  release and the desktop publish job finishing, during which
  `releases/latest/download/latest.json` returns 404. Installed shells
  treat that as "no update" and retry at the next check (startup, then
  every 6 hours). Closing the window entirely means changing the daemon
  release to a draft-then-publish flow coordinated across both workflows;
  that is a maintainer decision, not something this workflow does alone.
- `workflow_dispatch` is a build-only dry run. It produces signed workflow
  artifacts for inspection (30-day retention) and **never** uploads to a
  release, even when dispatched from a tag. Only a `v*` tag push to
  `dweb-channel/4c` publishes.
- A prerelease tag (`-alpha`, `-beta`, `-rc`) gets desktop assets like any
  other tag, but GitHub's `releases/latest` excludes prereleases, so
  installed shells will not auto-update to it. Prereleases test manual
  installation, not the auto-update path.

### Inert until configured

The preflight job checks two things: the `TAURI_SIGNING_PRIVATE_KEY`
secret exists, and `plugins.updater.pubkey` in
`apps/desktop/src-tauri/tauri.conf.json` is a real minisign public key
rather than `PLACEHOLDER_REPLACE_WITH_MINISIGN_PUBLIC_KEY`.

| Private key secret | Public key in config | Tag push | Dispatch |
| --- | --- | --- | --- |
| missing | placeholder | inert notice, builds skipped | inert notice, builds skipped |
| present | placeholder | **fails loudly** | warning, builds skipped |
| missing | real | **fails loudly** | warning, builds skipped |
| present | real | builds and publishes | builds only |

Failing closed is deliberate: the workflow never produces unsigned desktop
artifacts, a half-finished key setup cannot silently ship a release with
no desktop assets, and the daemon release is never blocked by desktop
signing state. Preflight also rejects a public-key value that decodes to a
minisign *secret* key — if that ever triggers, the private key has been
committed to a public repository and must be treated as compromised (see
[Key loss, rotation, and compromise](#key-loss-rotation-and-compromise)).

Apple signing follows the same pattern at one level down: set all six
`APPLE_*` secrets or none. A partial set fails a tag build; none produces
unsigned macOS bundles (Gatekeeper will warn on first install, but the
updater still works).

## One-time setup, in order

Order matters: secret first, public key second. Reversing them makes every
tag fail until both are in place.

### 1. Generate the updater keypair

On a machine you trust, outside the repository checkout:

```bash
cargo install tauri-cli --version '^2' --locked
mkdir -p ~/.tauri
cargo tauri signer generate -w ~/.tauri/4c-updater.key
```

It prompts for a password. Use a strong, unique one from your password
manager; do not pass it as a command-line flag where it lands in shell
history. This creates:

- `~/.tauri/4c-updater.key` — the **private** key. Never commit it, never
  paste it anywhere except the CI secret and your backups.
- `~/.tauri/4c-updater.key.pub` — the public key. Its contents (a single
  base64 line) are what goes into `tauri.conf.json`.

Before the first real release, do a throwaway dry run in a scratch
directory outside the repo: generate a disposable keypair, sign a test
file, verify the signature, and confirm you understand which file is
which. Delete the throwaway keys afterwards. Never rehearse with the real
key in the repository tree.

### 2. Back up the private key before anything depends on it

Keep **at least two independent copies** of the private key file, for
example:

1. an entry in your password manager (key file contents plus password), and
2. offline media (encrypted USB drive or printed copy in a sealed
   envelope) stored somewhere that survives losing your laptop.

Store the key password so that no single copy is both the only key and the
only password, and make sure at least one other trusted person could
recover access if you are unavailable — decide who, and write down where
the copies are (not the secrets themselves) in your maintainer notes.
Verify a backup actually restores: copy it to a scratch location and sign
a test file with it. Repeat that check whenever custody changes.

### 3. Store the CI secrets

In the `dweb-channel/4c` repository settings, add these **repository**
secrets (the workflow reads repository secrets; see the environment note
below):

| Secret | Value |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | Contents of `4c-updater.key` (the file content, not a path) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The password chosen at generation |

The private key is passed only into the bundle-build step's environment.
Preflight reads only whether it is present and never prints it.

Optional hardening: put the build and publish jobs behind a GitHub
*environment* with required reviewers so a tag build pauses for a human
approval before the signing key is exposed to the runner. That requires
editing the workflow to name the environment on those jobs and moving the
secrets into the environment; until you do both, keep the secrets at
repository level or the workflow will see them as missing.

### 4. Replace the placeholder public key

In a normal pull request, set `plugins.updater.pubkey` in
`apps/desktop/src-tauri/tauri.conf.json` to the contents of
`4c-updater.key.pub`. Double-check with `git status` and the diff that the
private key file is nowhere in the change. From the moment this merges,
the next tag builds and publishes desktop installers, so merge it when you
are ready for that — or merge it together with the first desktop release's
version bump.

### 5. Dry-run with workflow_dispatch

Dispatch **Desktop Release** from the Actions tab on the branch containing
the real public key. Confirm:

- all four matrix jobs succeed, including the macOS Intel cross-build;
- each `desktop-<target>` artifact contains the installer(s), the updater
  bundle, and a `.sig` next to every updater bundle;
- decoding a `.sig` (it is base64 minisign output) shows a trusted comment
  carrying the release version — `requireSignedVersion` is on, so the
  client rejects a signature that does not bind the version;
- the sidecar is inside the bundle (install the artifact build on a test
  machine; the shell should start the bundled daemon with no `cccc` on
  `PATH`).

Dispatch artifacts are signed with the real key. Treat them like release
candidates: do not redistribute a dispatch build as if it were a release,
because its version number is whatever the branch said.

### 6. Apple Developer ID signing and notarization (macOS)

Without this, first install hits Gatekeeper warnings. You need:

1. An Apple Developer Program membership and a **Developer ID
   Application** certificate. Create it in the Apple Developer portal or
   Xcode, install it in your login keychain, and note the signing identity
   string, e.g. `Developer ID Application: Your Name (TEAMID)`.
2. Export the certificate **with its private key** as a `.p12` from
   Keychain Access, protected by a strong export password, then base64 it
   as a single line:

   ```bash
   openssl base64 -A -in DeveloperID.p12 -out DeveloperID-base64.txt
   ```

3. An **app-specific password** for notarization: appleid.apple.com →
   Sign-In and Security → App-Specific Passwords. This is not your Apple
   ID password. (The alternative is an App Store Connect API key —
   `APPLE_API_ISSUER` / `APPLE_API_KEY` / `APPLE_API_KEY_PATH`. The
   workflow currently wires the app-specific-password route; switching
   means editing the workflow to materialize the `.p8` key file on the
   runner and forwarding those variables instead. Decide once and document
   it here.)
4. Your 10-character Team ID from the Apple Developer account page.

Store all six as repository secrets; the workflow forwards them to Tauri's
bundler, which signs and notarizes during `tauri build`:

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | Single-line base64 of the `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID` | Apple ID email used for notarization |
| `APPLE_PASSWORD` | App-specific password |
| `APPLE_TEAM_ID` | Team ID |

Verify a dispatch build before tagging: `codesign --verify --deep
--strict` on the `.app`, `spctl --assess --type execute` for Gatekeeper
acceptance, and confirm the bundled `cccc` sidecar inside the app is
signed too (an unsigned sidecar inside a signed app fails notarization
and, worse, may fail to launch). Track certificate expiry; an expired
Developer ID certificate blocks releases until renewed, and notarization
credentials should be rotated when people leave.

### 7. Windows Authenticode signing

Without this, first install hits SmartScreen warnings. The workflow does
not wire Windows signing yet, because Tauri drives it from configuration,
not environment alone. Pick one route:

- **Azure Trusted Signing (now Artifact Signing)** — Microsoft's cloud
  service; no hardware token, identity validation through Azure, and the
  usual recommendation for small teams. Tauri integration is a
  `bundle.windows.signCommand` invoking `artifact-signing-cli` with your
  endpoint, account, and certificate profile, plus `AZURE_CLIENT_ID` /
  `AZURE_CLIENT_SECRET` / `AZURE_TENANT_ID` (or OIDC) credentials in the
  build step. Enabling it means: install the CLI in the Windows job, add
  the `signCommand` (checked-in config or a runner-local override like the
  `externalBin` flip), and pass the Azure credentials only to the build
  step.
- **OV certificate** — issued to an organization, increasingly delivered
  on hardware tokens or cloud HSMs, which complicates CI. Tauri's built-in
  route is importing the `.pfx` into the runner's certificate store and
  setting `bundle.windows.certificateThumbprint`, `digestAlgorithm`
  (`sha256`), and `timestampUrl` in `tauri.conf.json`.
- **EV certificate** — historically bought immediate SmartScreen
  reputation; since 2024 EV no longer guarantees that, so weigh it against
  Azure signing on cost and CI ergonomics, not reputation folklore.

Whichever route: always timestamp signatures (otherwise they die with the
certificate), sign both the NSIS installer and the MSI (the updater uses
the NSIS `-setup.exe`; users may download either), and verify with
`Get-AuthenticodeSignature` that the publisher name is your legal entity.
SmartScreen reputation accrues per publisher identity and per file hash,
so early releases may still warn even when correctly signed.

### 8. Pin actions by SHA

The workflow follows the repository's current tag-pinning style
(`actions/checkout@v7`, `tauri-apps/tauri-action@v1`, …). Before the first
signed release, strongly consider pinning every action — above all
`tauri-action`, which runs with the updater private key in its environment
— to a full commit SHA with a version comment, e.g.
`tauri-apps/tauri-action@<sha> # v1.x.y`, and let Dependabot or Renovate
propose bumps. A moved tag on any action in the build job is a path to
the signing key. The same applies to the Tauri CLI version `tauri-action`
installs when the project has no `package.json`: pin it (via
`tauriScript` pointing at a version-pinned CLI) once you have a known-good
combination, rather than floating on latest.

## Key loss, rotation, and compromise

- **Loss is permanent for existing installs.** The public key is baked
  into every installed shell. If the private key is lost, no future update
  can ever verify on those installs; users must manually download and
  reinstall a build carrying a new public key. This is why the backup step
  comes before the first release, not after.
- **Planned rotation** needs an intermediate release: ship version *N*
  signed with the **old** key but containing the **new** public key, wait
  for adoption, then sign version *N+1* onward with the new key. Users who
  skip the intermediate release cannot update past it and must reinstall
  manually — say so in the release notes.
- **Compromise** (key committed, leaked, or a runner/account breach) means
  anyone can sign updates your users will accept. Rotate immediately via
  the intermediate-release path, but understand its limit: the
  intermediate release itself is signed with the compromised key, so it
  only helps if you publish it before an attacker does. Announce through
  channels outside the updater (release notes, README, website) and be
  ready to tell users to reinstall manually. OS code signing
  (Apple/Windows) is a separate trust root and is not a substitute.

## First-release checklist

Do not tag the first desktop release until every box is checked:

- [ ] Updater keypair generated, backed up in two places, restore tested,
      secrets stored, public key merged (setup steps 1–4).
- [ ] Dispatch dry run green on all four targets; `.sig` trusted comments
      carry the version; sidecar present inside each bundle.
- [ ] Real icons: generate the full set from the 4C logo, add
      `icons/icon.icns` to `bundle.icon` in `tauri.conf.json`, replace the
      placeholder PNG/ICO files.
- [ ] Final `identifier` (`ai.dweb.4c.desktop`), `productName`, and
      installer formats decided. Changing the identifier later makes it a
      different app to the OS and breaks the update path; decide now.
- [ ] Post-update daemon handshake implemented and tested (see README):
      after an update, the new shell must not silently keep using the old
      daemon, and updating while the daemon is running must work on every
      OS — especially Windows, where a running `cccc.exe` sidecar can lock
      the file the passive installer replaces.
- [ ] `app.security.csp` and Tauri capabilities revisited for release.
- [ ] Apple signing/notarization configured, or an explicit decision to
      ship the first release unsigned on macOS with Gatekeeper friction.
- [ ] Windows signing route chosen and wired, or an explicit decision to
      ship with SmartScreen friction.
- [ ] Actions pinned by SHA (or an explicit decision not to).
- [ ] Version bumped in all three places (root `Cargo.toml`,
      `apps/desktop/Cargo.toml`, `tauri.conf.json`) —
      `scripts/check_release_versions.py` enforces parity — and
      `docs/release/v<version>_release_notes.md` written, since
      `release.yml` requires it.
- [ ] Clean-machine test per OS: install the previous desktop build (or a
      dispatch build of it), leave its daemon running, then update to the
      candidate and confirm shell **and** sidecar are the new version and
      agents/state survived.
- [ ] `latest.json` from a dispatch-equivalent assembly inspected: four
      platform entries (`darwin-aarch64`, `darwin-x86_64`,
      `windows-x86_64`, `linux-x86_64`), URLs under the release tag,
      signatures present. `scripts/build_desktop_latest_json.py` fails
      closed on missing/malformed pieces, but read one by eye anyway.

## Cutting a release

1. Land the version bump and release notes on `main`.
2. Tag `v<version>` and push the tag. Both workflows start.
3. Watch **Release CCCC** create the release and **Desktop Release**
   publish into it. The desktop publish job waits up to an hour for the
   daemon release; if it times out, fix the daemon workflow and re-run the
   failed jobs of the desktop run — do not move or re-push the tag.
4. Verify the release page: standalone archives, desktop installers,
   `.sig` files, `desktop-SHA256SUMS.txt`, and `latest.json` all present;
   download `latest.json` from
   `releases/latest/download/latest.json` and confirm it names the new
   version (for a stable tag).
5. Smoke-test the update path from the previous version on at least one
   machine per OS before announcing.

### Staged rollout and rollback

There is no percentage rollout: publishing a stable release makes it the
`latest` every shell sees within one check interval. Stage by time
instead — prerelease tag for manual-install testing, then the stable tag,
then watch issues before announcing widely. Rollback through the updater
does not exist: `requireSignedVersion` plus version comparison means
shells only move forward. A bad release is fixed by publishing a higher
patch version, never by deleting assets, replacing files under the same
tag, or moving the tag — all three break signature/version binding and
strand users who already updated.

## Troubleshooting

- **Tag build fails in preflight, "half-configured"** — exactly one of the
  private-key secret / real public key is in place, or the `APPLE_*` set
  is partial. Fix the configuration; do not bypass preflight.
- **Desktop workflow green but no desktop assets** — it was inert (check
  the preflight notice), a dispatch (build-only by design), or a fork tag
  (publish is upstream-only).
- **Publish job waits, then times out** — `release.yml` failed or the
  release is still a draft. The desktop job only uploads to a published
  release. Fix, then re-run failed jobs.
- **`latest.json` 404s right after tagging** — expected window until the
  desktop publish job finishes (see pipeline notes). If it persists after
  both workflows are green, check the asset list on the release.
- **macOS bundle unsigned despite Apple secrets** — check the preflight
  output: a partial `APPLE_*` set is treated as not configured on
  dispatch. Also confirm `APPLE_CERTIFICATE` is single-line base64
  (`openssl base64 -A`); multi-line values are rejected.
- **Updater rejects a downloaded bundle** — signature/public-key mismatch
  (wrong key signed it, or the installed shell carries a different public
  key), or the `.sig` trusted comment does not carry the version
  `latest.json` claims. Do not "fix" this by editing `latest.json` by
  hand; rebuild through the workflow.

## Maintainer decisions still open

- Apple notarization credential route: app-specific password (wired) vs
  App Store Connect API key (workflow edit).
- Windows signing route: Azure Trusted/Artifact Signing vs OV/EV
  certificate, and the workflow/config wiring it needs.
- SHA-pinning actions and the Tauri CLI version.
- Whether to gate signing behind a GitHub environment with required
  reviewers.
- Whether to close the `latest.json` 404 window with a coordinated
  draft-then-publish daemon release.
- Final bundle identifier, icons, installer formats, and whether macOS
  Intel and Linux `.rpm` stay in the matrix.
- Key custody: who holds backup copies and who can recover access.
