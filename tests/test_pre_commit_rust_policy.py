from __future__ import annotations

import os
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def test_production_roots_enforce_audited_process_constructors() -> None:
    roots = sorted(ROOT.glob("crates/*/src/lib.rs")) + sorted(ROOT.glob("crates/*/src/main.rs"))
    assert roots
    for root in roots:
        assert "#![cfg_attr(not(test), deny(clippy::disallowed_methods))]" in root.read_text(), root


def _stand_in_cargo(directory: Path, *, nextest: bool, failing: str = "") -> Path:
    """Put a cargo on PATH that records each call and answers whether nextest
    is installed; a call whose arguments start with `failing` exits 1."""
    import sys
    import textwrap

    directory.mkdir(parents=True, exist_ok=True)
    cargo = directory / "cargo"
    cargo.write_text(
        f"#!{sys.executable}\n" + textwrap.dedent(f"""\
        import os
        import sys
        args = " ".join(sys.argv[1:])
        if args == "nextest --version":
            sys.exit(0 if {nextest!r} else 101)
        with open(os.environ["CARGO_CALLS"], "a", encoding="utf-8") as calls:
            calls.write(args + "\\n")
        sys.exit(1 if {failing!r} and args.startswith({failing!r}) else 0)
        """),
        encoding="utf-8",
    )
    cargo.chmod(0o755)
    return directory


def _hook_env(binaries: Path, calls: Path) -> dict[str, str]:
    env = os.environ.copy()
    for key in [key for key in env if key.startswith("CCCC_")]:
        env.pop(key)
    env["PATH"] = str(binaries) + os.pathsep + env["PATH"]
    env["CARGO_CALLS"] = str(calls)
    # The default follows the computer.
    env["CCCC_CARGO_JOBS"] = "2"
    return env


def _rust_precommit_plan(
    tmp_path: Path, *changed_files: str, nextest: bool = False, full: bool = False
) -> dict[str, str]:
    binaries = _stand_in_cargo(tmp_path / "bin", nextest=nextest)
    cmd = ["scripts/pre_commit_rust.sh", "--dry-run"]
    if full:
        cmd.append("--full")
    cmd.extend(["--", *changed_files])
    result = subprocess.run(
        cmd,
        cwd=ROOT,
        env=_hook_env(binaries, tmp_path / "calls"),
        check=True,
        capture_output=True,
        text=True,
    )
    return dict(
        line.split("=", 1) for line in result.stdout.splitlines() if "=" in line
    )


def test_fast_precommit_compiles_heavy_suites_and_runs_fast_lib_tests(
    tmp_path: Path,
) -> None:
    daemon = _rust_precommit_plan(
        tmp_path / "daemon",
        "crates/cccc-daemon/src/lib.rs",
        "crates/cccc-daemon/tests/message_delivery.rs",
        nextest=True,
    )
    assert daemon["rust_targets"] == "fast"
    assert (
        "cargo clippy --package cccc-pair-daemon --locked --jobs 2 -- -D warnings"
        in daemon["rust_clippy"]
    )
    assert (
        "cargo check --package cccc-pair-daemon --tests --locked --jobs 2"
        in daemon["rust_test_compile"]
    )
    assert "rust_daemon_test" not in daemon
    assert "rust_runtime_test" not in daemon
    assert "rust_test" not in daemon
    assert (
        "cargo check --package cccc-pair-daemon --test message_delivery --locked --jobs 2"
        in daemon["rust_changed_test[cccc-pair-daemon:message_delivery]"]
    )

    contracts = _rust_precommit_plan(
        tmp_path / "contracts",
        "crates/cccc-contracts/src/actor.rs",
    )
    assert (
        "cargo test --package cccc-pair-contracts --lib --locked --jobs 2"
        in contracts["rust_fast_lib_test"]
    )


def test_full_gate_isolates_runtime_and_daemon_suites_and_uses_nextest(
    tmp_path: Path,
) -> None:
    without_nextest = _rust_precommit_plan(
        tmp_path / "without", "Cargo.toml", nextest=False, full=True
    )
    with_nextest = _rust_precommit_plan(
        tmp_path / "with", "Cargo.toml", nextest=True, full=True
    )

    assert (
        "cargo test --workspace --exclude cccc-pair-daemon --exclude cccc-pair-runtime --locked"
        in without_nextest["rust_test"]
    )
    assert (
        "cargo test --package cccc-pair-runtime --locked"
        in without_nextest["rust_runtime_test"]
    )
    assert "-- --test-threads=1" in without_nextest["rust_runtime_test"]
    assert (
        "cargo test --package cccc-pair-daemon --locked"
        in without_nextest["rust_daemon_test"]
    )
    assert "-- --test-threads=1" in without_nextest["rust_daemon_test"]
    assert "rust_daemon_doc_test" not in without_nextest

    # One process per test, matching CI's 4-core runners.
    assert with_nextest["rust_daemon_test"].split() == [
        "cargo", "nextest", "run", "--package", "cccc-pair-daemon", "--locked",
        "--build-jobs", "2", "--test-threads", "4",
    ]
    assert with_nextest["rust_daemon_doc_test"].split() == [
        "cargo", "test", "--package", "cccc-pair-daemon", "--doc", "--locked", "--jobs", "2",
    ]
    for key in ("rust_clippy", "rust_test", "rust_runtime_test"):
        assert with_nextest[key] == without_nextest[key]


def test_a_failing_nextest_run_fails_the_full_gate_without_falling_back(
    tmp_path: Path,
) -> None:
    def run(failing: str) -> tuple[subprocess.CompletedProcess[str], list[str]]:
        case = tmp_path / (failing.replace(" ", "-") or "passing")
        case.mkdir()
        binaries = _stand_in_cargo(case / "bin", nextest=True, failing=failing)
        calls = case / "calls"
        result = subprocess.run(
            ["scripts/pre_commit_rust.sh", "--full", "--", "crates/cccc-daemon/src/lib.rs"],
            cwd=ROOT,
            env=_hook_env(binaries, calls),
            capture_output=True,
            text=True,
        )
        return result, calls.read_text(encoding="utf-8").splitlines()

    passed, passed_calls = run("")
    assert passed.returncode == 0, passed.stdout + passed.stderr

    def daemon_runs(calls: list[str]) -> list[str]:
        return [
            call for call in calls
            if call.startswith(("nextest run --package cccc-pair-daemon",
                                "test --package cccc-pair-daemon"))
        ]

    assert daemon_runs(passed_calls) == [
        "nextest run --package cccc-pair-daemon --locked --build-jobs 2 --test-threads 4",
        "test --package cccc-pair-daemon --doc --locked --jobs 2",
    ]

    failed, failed_calls = run("nextest run")
    assert failed.returncode != 0
    assert daemon_runs(failed_calls) == [
        "nextest run --package cccc-pair-daemon --locked --build-jobs 2 --test-threads 4"
    ]

    failed_docs, _ = run("test --package cccc-pair-daemon --doc")
    assert failed_docs.returncode != 0


def test_rust_checks_isolate_fixture_git_commands_from_hook_repository(tmp_path: Path) -> None:
    import shutil
    import shlex
    import sys
    import textwrap

    # Cargo is the subprocess boundary; its stand-in performs real Git work so
    # this proves isolation without recompiling Rust in a Python tooling test.
    clean_env = os.environ.copy()
    local_vars = subprocess.check_output(
        ["git", "rev-parse", "--local-env-vars"], cwd=ROOT, text=True
    ).splitlines()
    for key in local_vars:
        clean_env.pop(key, None)
    project = tmp_path / "project"
    project.mkdir()
    subprocess.run(["git", "init", "-q", str(project)], env=clean_env, check=True)
    subprocess.run(
        ["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
         "commit", "--allow-empty", "-qm", "seed"], cwd=project, env=clean_env, check=True,
    )
    worktree = tmp_path / "linked"
    subprocess.run(
        ["git", "worktree", "add", "--detach", str(worktree)],
        cwd=project, env=clean_env, check=True, capture_output=True,
    )
    scripts = worktree / "scripts"
    scripts.mkdir()
    shutil.copy2(ROOT / "scripts/pre_commit_rust.sh", scripts / "pre_commit_rust.sh")
    binaries = tmp_path / "bin"
    binaries.mkdir()
    cargo = binaries / "cargo"
    cargo.write_text(
        f"#!{sys.executable}\n" + textwrap.dedent("""\
        import os
        import subprocess
        from pathlib import Path
        fixture = Path(os.environ["PRECOMMIT_GIT_FIXTURE"])
        fixture.mkdir(exist_ok=True)
        subprocess.run(["git", "init", "--bare", "-q"], cwd=fixture, check=True)
        assert subprocess.check_output(
            ["git", "--git-dir", str(fixture), "config", "--get", "core.bare"], text=True
        ).strip() == "true"
        """),
        encoding="utf-8",
    )
    cargo.chmod(0o755)
    hook_env = dict(
        clean_env,
        PATH=str(binaries) + os.pathsep + clean_env["PATH"],
        PRECOMMIT_GIT_FIXTURE=str(tmp_path / "fixture.git"),
    )
    hook = project / ".git/hooks/pre-commit"
    hook.write_text(
        "#!/bin/sh\nexec " + shlex.quote(str(scripts / "pre_commit_rust.sh")) + " -- Cargo.toml\n",
        encoding="utf-8",
    )
    hook.chmod(0o755)
    result = subprocess.run(
        ["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.test",
         "commit", "--allow-empty", "-qm", "exercise real hook environment"], cwd=worktree,
        env=hook_env, text=True, capture_output=True,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    assert subprocess.check_output(
        ["git", "--git-dir", str(project / ".git"), "config", "--get", "core.bare"],
        env=clean_env, text=True,
    ).strip() == "false"
