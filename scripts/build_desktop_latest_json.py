#!/usr/bin/env python3
"""Assemble the Tauri updater manifest (``latest.json``) for a desktop release.

The desktop release workflow builds one bundle set per target in parallel
matrix jobs, then a single publish job downloads all of them and runs this
script. Assembling the manifest in exactly one place (instead of letting
each matrix job upload its own ``latest.json``) means the manifest can never
be a partial, last-writer-wins merge of whichever jobs finished first.

Input layout (one directory per build target, as uploaded by the workflow)::

    artifacts/
      desktop-aarch64-apple-darwin/4C_<version>_aarch64.app.tar.gz[.sig]
      desktop-x86_64-apple-darwin/4C_<version>_x64.app.tar.gz[.sig]
      desktop-x86_64-pc-windows-msvc/4C_<version>_x64-setup.exe[.sig]
      desktop-x86_64-unknown-linux-gnu/4C_<version>_amd64.AppImage[.sig]
      ... plus the human-facing installers (.dmg/.msi/.deb/.rpm) and sigs

The script fails closed: a missing target, a missing or malformed signature,
a version/tag mismatch, or two assets that would collide under the same
release-asset name all abort the publish instead of producing a manifest
that points at the wrong thing. It never sees any signing key; signatures
were produced by the build jobs and are only copied into the manifest.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from datetime import UTC, datetime
from pathlib import Path
from urllib.parse import quote

# Tauri updater platform key -> (artifact directory, updater bundle glob).
# Windows deliberately prefers the NSIS installer: the shell is configured
# with passive install mode, which is the NSIS updater path. Linux updates
# through the AppImage; .deb/.rpm are install-only formats.
PLATFORMS: dict[str, tuple[str, str]] = {
    "darwin-aarch64": ("desktop-aarch64-apple-darwin", "*.app.tar.gz"),
    "darwin-x86_64": ("desktop-x86_64-apple-darwin", "*.app.tar.gz"),
    "windows-x86_64": ("desktop-x86_64-pc-windows-msvc", "*-setup.exe"),
    "linux-x86_64": ("desktop-x86_64-unknown-linux-gnu", "*.AppImage"),
}

_VERSION_RE = re.compile(r"^\d+\.\d+\.\d+(?:-(?:alpha|beta|rc)\d+)?$")
_REPOSITORY_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
# A Tauri .sig file is a single line of base64 (the minisign signature).
_SIGNATURE_RE = re.compile(r"^[A-Za-z0-9+/]+={0,2}$")


def _updater_bundle(artifacts: Path, directory: str, pattern: str, version: str) -> Path:
    target_dir = artifacts / directory
    if not target_dir.is_dir():
        raise ValueError(f"missing artifact directory: {target_dir}")
    matches = sorted(p for p in target_dir.glob(pattern) if p.is_file())
    if len(matches) != 1:
        raise ValueError(
            f"expected exactly one updater bundle matching {pattern!r} in "
            f"{target_dir}, found {[p.name for p in matches]}"
        )
    bundle = matches[0]
    if version not in bundle.name:
        raise ValueError(
            f"updater bundle {bundle.name!r} does not carry version {version!r}; "
            "refusing to publish a possibly stale artifact"
        )
    return bundle


def _signature(bundle: Path) -> str:
    sig_path = bundle.with_name(bundle.name + ".sig")
    if not sig_path.is_file():
        raise ValueError(f"missing updater signature: {sig_path}")
    signature = sig_path.read_text(encoding="utf-8").strip()
    if not _SIGNATURE_RE.fullmatch(signature):
        raise ValueError(f"malformed updater signature in {sig_path}")
    return signature


def _all_assets(artifacts: Path) -> list[Path]:
    assets: list[Path] = []
    for directory, _pattern in PLATFORMS.values():
        target_dir = artifacts / directory
        if not target_dir.is_dir():
            raise ValueError(f"missing artifact directory: {target_dir}")
        assets.extend(sorted(p for p in target_dir.iterdir() if p.is_file()))
    names = [p.name for p in assets]
    # The publish job uploads with shell globs; a space in an asset name
    # would split into bogus paths instead of failing here, clearly.
    spaced = sorted(name for name in names if any(c.isspace() for c in name))
    if spaced:
        raise ValueError(f"release asset names must not contain whitespace: {spaced}")
    duplicates = sorted({name for name in names if names.count(name) > 1})
    if duplicates:
        raise ValueError(
            f"release asset name collision across targets: {duplicates}; "
            "rename the bundles so every uploaded asset name is unique"
        )
    if not assets:
        raise ValueError(f"no desktop assets found under {artifacts}")
    return assets


def build_latest_json(
    artifacts: Path,
    version: str,
    tag: str,
    repository: str,
    pub_date: str,
) -> tuple[dict[str, object], list[Path]]:
    """Return the updater manifest and every asset file to upload."""
    if not _VERSION_RE.fullmatch(version):
        raise ValueError(f"unsupported desktop version {version!r}")
    if tag != f"v{version}":
        raise ValueError(f"tag/version mismatch: expected 'v{version}', got {tag!r}")
    if not _REPOSITORY_RE.fullmatch(repository):
        raise ValueError(f"unsupported repository {repository!r}")

    platforms: dict[str, dict[str, str]] = {}
    for platform, (directory, pattern) in PLATFORMS.items():
        bundle = _updater_bundle(artifacts, directory, pattern, version)
        platforms[platform] = {
            "signature": _signature(bundle),
            "url": (
                f"https://github.com/{repository}/releases/download/"
                f"{quote(tag, safe='')}/{quote(bundle.name, safe='')}"
            ),
        }

    manifest: dict[str, object] = {
        "version": version,
        "notes": (
            f"4C {version}. See https://github.com/{repository}/releases/tag/{tag}"
        ),
        "pub_date": pub_date,
        "platforms": platforms,
    }
    return manifest, _all_assets(artifacts)


def _checksums(assets: list[Path]) -> str:
    lines = []
    for asset in sorted(assets, key=lambda p: p.name):
        digest = hashlib.sha256(asset.read_bytes()).hexdigest()
        lines.append(f"{digest}  {asset.name}")
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--output", type=Path, required=True, help="latest.json path")
    parser.add_argument("--checksums-output", type=Path, required=True)
    parser.add_argument(
        "--asset-list-output",
        type=Path,
        required=True,
        help="one uploaded asset name per line, for post-upload verification",
    )
    parser.add_argument(
        "--pub-date",
        default="",
        help="RFC 3339 publication date; defaults to now (UTC)",
    )
    args = parser.parse_args(argv)

    pub_date = args.pub_date or datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    manifest, assets = build_latest_json(
        args.artifacts, args.version, args.tag, args.repository, pub_date
    )

    args.output.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    args.checksums_output.write_text(_checksums(assets), encoding="utf-8")
    asset_names = sorted([p.name for p in assets] + [args.output.name, args.checksums_output.name])
    args.asset_list_output.write_text("\n".join(asset_names) + "\n", encoding="utf-8")
    print(f"desktop latest.json: version={args.version} assets={len(asset_names)}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except ValueError as error:
        print(error, file=sys.stderr)
        raise SystemExit(1) from None
