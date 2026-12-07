from __future__ import annotations

import hashlib
import json
from pathlib import Path

import pytest

from scripts.build_desktop_latest_json import build_latest_json, main

VERSION = "0.4.65"
TAG = "v0.4.65"
REPOSITORY = "dweb-channel/4c"
PUB_DATE = "2026-12-07T00:00:00Z"
SIGNATURE = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQ=="

UPDATER_BUNDLES = {
    "desktop-aarch64-apple-darwin": f"4C_{VERSION}_aarch64.app.tar.gz",
    "desktop-x86_64-apple-darwin": f"4C_{VERSION}_x64.app.tar.gz",
    "desktop-x86_64-pc-windows-msvc": f"4C_{VERSION}_x64-setup.exe",
    "desktop-x86_64-unknown-linux-gnu": f"4C_{VERSION}_amd64.AppImage",
}


def _artifacts(root: Path) -> Path:
    artifacts = root / "artifacts"
    for directory, bundle in UPDATER_BUNDLES.items():
        target_dir = artifacts / directory
        target_dir.mkdir(parents=True)
        (target_dir / bundle).write_bytes(f"bundle:{bundle}".encode())
        (target_dir / f"{bundle}.sig").write_text(SIGNATURE + "\n", encoding="utf-8")
    # Human-facing installers ride along but are not updater targets.
    (artifacts / "desktop-aarch64-apple-darwin" / f"4C_{VERSION}_aarch64.dmg").write_bytes(b"dmg")
    (artifacts / "desktop-x86_64-pc-windows-msvc" / f"4C_{VERSION}_x64_en-US.msi").write_bytes(b"msi")
    (artifacts / "desktop-x86_64-unknown-linux-gnu" / f"4C_{VERSION}_amd64.deb").write_bytes(b"deb")
    return artifacts


def test_manifest_covers_every_platform_with_signed_tag_urls(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)

    manifest, assets = build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)

    assert manifest["version"] == VERSION
    assert manifest["pub_date"] == PUB_DATE
    platforms = manifest["platforms"]
    assert set(platforms) == {
        "darwin-aarch64",
        "darwin-x86_64",
        "windows-x86_64",
        "linux-x86_64",
    }
    for platform, entry in platforms.items():
        assert entry["signature"] == SIGNATURE, platform
        assert entry["url"].startswith(
            f"https://github.com/{REPOSITORY}/releases/download/{TAG}/"
        ), platform
        assert VERSION in entry["url"], platform
    # Windows updates through NSIS, not the MSI.
    assert platforms["windows-x86_64"]["url"].endswith("-setup.exe")
    assert {p.name for p in assets} >= {f"4C_{VERSION}_aarch64.dmg"}


def test_main_writes_manifest_checksums_and_asset_list(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    output = artifacts / "latest.json"
    checksums = artifacts / "desktop-SHA256SUMS.txt"
    asset_list = artifacts / "desktop-assets.txt"

    result = main(
        [
            "--artifacts", str(artifacts),
            "--version", VERSION,
            "--tag", TAG,
            "--repository", REPOSITORY,
            "--output", str(output),
            "--checksums-output", str(checksums),
            "--asset-list-output", str(asset_list),
            "--pub-date", PUB_DATE,
        ]
    )

    assert result == 0
    assert json.loads(output.read_text(encoding="utf-8"))["version"] == VERSION
    bundle = artifacts / "desktop-aarch64-apple-darwin" / UPDATER_BUNDLES["desktop-aarch64-apple-darwin"]
    expected = hashlib.sha256(bundle.read_bytes()).hexdigest()
    assert f"{expected}  {bundle.name}" in checksums.read_text(encoding="utf-8")
    names = asset_list.read_text(encoding="utf-8").splitlines()
    assert "latest.json" in names
    assert "desktop-SHA256SUMS.txt" in names


def test_tag_must_match_version(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    with pytest.raises(ValueError, match="tag/version mismatch"):
        build_latest_json(artifacts, VERSION, "v9.9.9", REPOSITORY, PUB_DATE)


def test_missing_signature_fails_closed(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    bundle = UPDATER_BUNDLES["desktop-x86_64-unknown-linux-gnu"]
    (artifacts / "desktop-x86_64-unknown-linux-gnu" / f"{bundle}.sig").unlink()
    with pytest.raises(ValueError, match="missing updater signature"):
        build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)


def test_malformed_signature_fails_closed(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    bundle = UPDATER_BUNDLES["desktop-aarch64-apple-darwin"]
    sig = artifacts / "desktop-aarch64-apple-darwin" / f"{bundle}.sig"
    sig.write_text("not a signature!\n", encoding="utf-8")
    with pytest.raises(ValueError, match="malformed updater signature"):
        build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)


def test_stale_bundle_version_fails_closed(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    target_dir = artifacts / "desktop-x86_64-apple-darwin"
    stale = "4C_0.4.64_x64.app.tar.gz"
    (target_dir / UPDATER_BUNDLES["desktop-x86_64-apple-darwin"]).rename(target_dir / stale)
    (target_dir / f"{UPDATER_BUNDLES['desktop-x86_64-apple-darwin']}.sig").rename(
        target_dir / f"{stale}.sig"
    )
    with pytest.raises(ValueError, match="does not carry version"):
        build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)


def test_asset_name_collision_fails_closed(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    # Same installer name in two target directories would collide as
    # release assets even though each updater bundle is unambiguous.
    for directory in ("desktop-aarch64-apple-darwin", "desktop-x86_64-apple-darwin"):
        (artifacts / directory / f"4C_{VERSION}.dmg").write_bytes(b"collision")
    with pytest.raises(ValueError, match="collision"):
        build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)


def test_missing_target_fails_closed(tmp_path: Path) -> None:
    artifacts = _artifacts(tmp_path)
    target_dir = artifacts / "desktop-x86_64-pc-windows-msvc"
    for path in target_dir.iterdir():
        path.unlink()
    target_dir.rmdir()
    with pytest.raises(ValueError, match="missing artifact directory"):
        build_latest_json(artifacts, VERSION, TAG, REPOSITORY, PUB_DATE)
