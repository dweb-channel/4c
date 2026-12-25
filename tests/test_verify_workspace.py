from __future__ import annotations

from pathlib import Path

import pytest

from scripts.verify_workspace import (
    assert_no_temp_files,
    contents,
    private_temp_files,
)


def test_contents_skips_cccc_temp_files_without_reading_them(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (tmp_path / "src").mkdir()
    (tmp_path / "src" / "example.txt").write_bytes(b"ok\n")
    (tmp_path / "src" / ".cccc-old-11f8ad13deadbeef").write_bytes(b"stale\n")
    (tmp_path / "src" / ".cccc-tmp-abcdef").write_bytes(b"staged\n")
    (tmp_path / ".cccc" / "conflicts" / "c1").mkdir(parents=True)
    (tmp_path / ".cccc" / "conflicts" / "c1" / "README.md").write_bytes(b"conflict\n")

    # Simulate a transient .cccc-old-* file disappearing between rglob and read.
    real_read_bytes = Path.read_bytes

    def racing_read_bytes(self: Path) -> bytes:
        if self.name.startswith(".cccc-"):
            raise FileNotFoundError(self)
        return real_read_bytes(self)

    monkeypatch.setattr(Path, "read_bytes", racing_read_bytes)

    assert contents(tmp_path) == {"src/example.txt": b"ok\n"}


def test_contents_does_not_swallow_missing_regular_files(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    regular = tmp_path / "src" / "example.txt"
    regular.parent.mkdir()
    regular.write_bytes(b"ok\n")

    real_read_bytes = Path.read_bytes

    def missing_regular(self: Path) -> bytes:
        if self == regular:
            raise FileNotFoundError(self)
        return real_read_bytes(self)

    monkeypatch.setattr(Path, "read_bytes", missing_regular)

    with pytest.raises(FileNotFoundError):
        contents(tmp_path)


def test_assert_no_temp_files_detects_leftover_private_entries(tmp_path: Path) -> None:
    clean_dir = tmp_path / "clean"
    clean_dir.mkdir()
    (clean_dir / "example.txt").write_bytes(b"ok\n")
    (clean_dir / ".cccc").mkdir()
    (clean_dir / ".cccc" / "meta.json").write_bytes(b"{}")

    dirty_dir = tmp_path / "dirty"
    (dirty_dir / "src").mkdir(parents=True)
    (dirty_dir / "src" / ".cccc-old-11f8ad13deadbeef").write_bytes(b"leftover\n")
    (dirty_dir / ".cccc-tmp-123456").write_bytes(b"staged\n")

    assert private_temp_files(clean_dir) == []
    assert_no_temp_files([clean_dir])

    assert private_temp_files(dirty_dir) == [
        ".cccc-tmp-123456",
        "src/.cccc-old-11f8ad13deadbeef",
    ]
    with pytest.raises(AssertionError, match=r"\.cccc-old-11f8ad13deadbeef"):
        assert_no_temp_files([clean_dir, dirty_dir])
