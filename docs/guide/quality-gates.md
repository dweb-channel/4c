# Contributor Quality Gates

CCCC keeps the product implementation native while using small Python scripts
only for release packaging and repository-contract checks. Pull requests cover
source correctness; slower native-distribution checks run nightly and again on
the exact release artifacts.

## Local Commands

Run the impacted gate while developing:

```bash
scripts/quality_gate.sh fast
```

It selects checks from changed files:

- Rust changes run formatting, focused Clippy, `cargo check --tests` for affected
  crates, and fast `--lib` unit tests for impacted light/medium crates. Heavy
  process/integration suites (such as `cccc-pair-daemon` and `cccc-pair-runtime`)
  are skipped by default locally and run in `full` mode (`CCCC_PRE_COMMIT_FULL=1`
  or `scripts/quality_gate.sh full`) and GitHub CI.
- Web changes run format, lint, TypeScript checks, and impacted frontend tests
  via `npm -C web run test:changed` (exits `0` in ~0s when no frontend tests are
  affected).
- Release scripts, repository tests, workflows, and contract documentation run
  the small Python tooling suite. This suite does not import or launch a CCCC
  Python product implementation.

Local Cargo checks default to two build jobs to reduce memory pressure. Override
the bound on machines with more memory:

```bash
CCCC_CARGO_JOBS=4 scripts/quality_gate.sh fast
```

Inspect selection without running it:

```bash
scripts/pre_commit_checks.sh --dry-run
```

The impacted gate reports elapsed time against a 60-second feedback target.
Override the reporting threshold with `CCCC_PRECOMMIT_BUDGET_SECONDS`. A warning
does not hide a successful check.

Before handing off a broad change, run:

```bash
scripts/quality_gate.sh full
```

Full mode adds all Web tests, a production Web build, every release-tool and
repository-contract test, and the full Rust pre-commit scope.

Individual commands remain available:

```bash
npm -C web run check
npm -C web run test:changed
npm -C web test
npm -C web run build
uvx ruff check scripts tests
uv run --no-project --with pytest --with pyyaml python -m pytest -q
```

## Web Toolchain

Install the locked Web dependencies and invoke tools through npm so they resolve
the project-local Vite+ binaries:

```bash
npm ci --prefix web
npm -C web run check
```

The native product embeds `web/dist`. `npm -C web run build` is sufficient before
rebuilding the Rust executable; `scripts/build_web.sh` and
`scripts/build_web.ps1` are convenience wrappers. `./scripts/build_package.sh`
builds both the frontend and the native archive. Restart the running CCCC process
with the resulting executable to load the new embedded UI.

### Live Disk `web/dist` Mode (Skip Re-linking Rust During Frontend Dev)

Production `release` builds always serve embedded `rust-embed` assets by default
so single-binary distribution behavior stays unchanged. When iterating on the
frontend locally, you can serve `web/dist` directly from disk without relinking
the Rust binary:

```bash
npm -C web run build
CCCC_WEB_DIST_DIR="$PWD/web/dist" cccc web
```

- Setting `CCCC_WEB_DIST_DIR` to a directory containing `index.html` serves
  updated files directly from disk with `Cache-Control: no-cache` and strict
  path-traversal / symlink-escape protection.
- Debug builds (`debug_assertions`) also auto-enable `./web/dist` when
  `CCCC_WEB_DIST_DIR` is unset and `./web/dist/index.html` exists.
- Set `CCCC_WEB_EMBED_ONLY=1` to force embedded `rust-embed` assets (for
  example, when verifying embedded bundle output in a debug build).

### Web Crate Without IM SDKs and Browser Automation

`cccc-pair-web` puts its heaviest dependencies behind two default features:
`im-channels` (Telegram, Discord, Feishu, DingTalk, Weixin) and
`browser-automation`. When you work on anything else, you can leave them out:

```bash
cargo test -p cccc-pair-web --no-default-features --lib auth
```

This helps a first or clean build, which skips 64 dependencies. Rebuilding after
an edit takes about as long either way. Requests that need a missing feature fail
with `feature_disabled`. Releases, CI and the quality gate keep both features on.

### Multi-Worktree Build Cache & Cleanup

Each linked Git worktree defaults to its own `target/` directory, which can
multiply disk usage and cold Rust compile times across parallel branches:

- **Share compilation artifacts with `sccache`** (recommended, no repo config
  changes required): install `sccache` and opt in locally per command or shell:

  ```bash
  RUSTC_WRAPPER=sccache cargo test --locked -p cccc-pair-web --lib
  ```

- **Prune finished worktrees regularly** to reclaim duplicate `target/` space:

  ```bash
  git worktree list
  git worktree remove <worktree-path>
  git worktree prune
  ```

The Web build script tracks inputs and exports its asset directory relative to
the current Rust package. This also applies when checkouts share a Cargo target
directory. `tests/test_web_build_paths.py` runs real Cargo builds across two
checkouts, including frontend-only updates and packaged assets. For release
verification, compare the new executable's HTTP-served `/ui/index.html` and
`/ui/assets/` files with the intended `web/dist`; a successful frontend build
alone does not prove which assets the executable contains.

CI pins Node 24.19.0. `npm run check` runs Vite+ Oxfmt/Oxlint followed by the
independent TypeScript 5.9 `tsc --noEmit` check. Type-aware Vite+ checks remain
disabled until their diagnostics and supported scope match this project.

## Browser Acceptance

The repository no longer carries the Playwright fixture harness or browser-test
CI jobs. For UI changes, verify the affected flow in a real browser (prefer
ego-browser), including desktop, narrow layouts, and keyboard interaction as
appropriate. Record the observed behavior and any integration boundaries in the
handoff. Do not describe unit tests or a successful bundle build as browser
acceptance. Native Rust browser/session tests remain part of their crate tests.

## Pull-Request Jobs

| Job | Responsibility |
| --- | --- |
| `quality` | Ruff plus release-tool, workflow, documentation, and packaging contract tests |
| `web` | Vite+ checks, TypeScript, all Web tests, and the production bundle |
| `package` | Deterministic standalone archive tooling and release-set verification |
| `rust-linux` | Rust formatting, workspace Clippy/tests, Unix installer contracts, and serial combined-process lifecycle coverage |
| `windows-smoke` | Focused native Windows process-lifecycle checks |
| `ci-required` | Stable branch-protection aggregate; fails when any required job fails or is skipped |

The Rust job installs no Python product runtime. Its formatting, linting, tests,
and lifecycle checks reuse one checkout and Cargo target directory. Combined
daemon/Web process tests run last with one test thread to avoid lifecycle races.

Python in `quality` and `package` is a build/test interpreter only. There is no
Python daemon job, engine matrix, or cross-engine interoperability job.

## Nightly Native Verification

| Job | Responsibility |
| --- | --- |
| `web-bundle` | Build the exact frontend embedded by native artifacts |
| `rust-dist` | Release-build the Rust workspace and run Unix installation/replacement smoke |
| `windows-installer` | Build the Windows standalone target and verify installer ownership and PATH handling |
| `macos-release-cache` | Fill a missing Apple Silicon release dependency cache |

The default branch also supplies dependency caches to release tags. Linux uses the
release's manylinux 2.28 image, Windows uses Server 2022 and the explicit MSVC
target, and `macos-release-cache` warms Apple Silicon release dependencies on an
exact cache miss. The native build toolchain, target and standalone feature must
match the release. Cargo still compiles workspace sources and embeds the Web
bundle for the requested revision. Tags read these caches from the default branch.

`rust-dist` runs `scripts/tests/smoke_rust_replacement.sh` against the built
executable in a fresh `CCCC_HOME`. It verifies daemon lifecycle, a scoped Web
Model actor, MCP initialization, a real `cccc_code_exec` cell, and clean stop.

Release verification repeats installation and same-version replacement against
the exact Linux, Apple Silicon macOS, and Windows artifacts. Linux artifacts
must satisfy the manylinux 2.28 dependency boundary; the macOS artifact declares
macOS 11.0; Windows builds target Server 2022. Publication requires three
standalone archives, their checksums, version-bound installers, release notes,
and platform installer verification.

The release workflow packages the native executable into standalone archives
and publishes them to GitHub Releases only. It does not build a Python wheel or
sdist, publish to PyPI, or publish a second Rust registry distribution.

### Staging a release

To prepare an official release before tagging, dispatch **Release CCCC** on the
default branch of `dweb-channel/4c`. Supply the future tag in `candidate_tag`,
for example `v0.4.65` for a checkout whose version is 0.4.65. This checks the
manifest and release notes, builds release-mode binaries with the official-update
setting, and installs the exact archived payload on all three platforms. A
successful staging run records the immutable payload artifact ID after verification.
An empty input keeps the ordinary manual rehearsal and development-build behavior.

```bash
gh workflow run release.yml --repo dweb-channel/4c --ref main -f candidate_tag=v0.4.65
```


A subsequent tag on that exact commit can publish the staged bytes. Lookup is
limited to successful dispatches of this workflow in the same repository and
default branch, with a matching tag marker for the artifact ID. The tag job
checks the download digest, release identity, six-file release set and notes
before publishing. Missing, expired, unmarked or different-commit candidates take
the usual build and three-platform verification path. If an artifact disappears
after lookup, the download fails closed; rerun the workflow to select a fresh
candidate or build the tag.

Measure cold build-to-publication and verified-candidate-to-publication
separately. Staging moves the compilation and platform checks before the tag.
A cache hit shortens the build itself. Neither operation removes those checks.

The Pages build uses its workflow token to resolve complete stable/RC releases,
then publishes `releases.json` alongside installers that resolve GitHub's latest
stable release at execution time. Website installers must not pin the build-time
version; release-asset installers remain version-bound for reproducibility. It must
fail before deployment if resolution fails or VitePress does not preserve that
index. For the first rollout, deploy Pages and verify
`https://dweb-channel.github.io/4c/releases.json` before distributing the CLI that
uses it. Subsequent successful release workflows refresh Pages automatically;
`Deploy Docs` can also be rerun manually. Older clients blocked by API rate
limits can upgrade through the original installation command after the fixed
release is published. Installation and checksum verification remain unchanged.

## Design Boundary

- Formatting, linting, type checks, tests, and builds validate the current tree.
- Historical migration verifiers do not become permanent product dependencies.
- File length is a review signal, not a proxy for architecture quality. Refactor
  when cohesion, ownership, testing, or change risk provides concrete evidence.
