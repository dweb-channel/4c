"""Exercise the shared folder contract on macOS, Linux and Windows."""

import json
import os
import re
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from http.client import HTTPConnection
from pathlib import Path

DEFAULT = Path("target/debug", "cccc.exe" if os.name == "nt" else "cccc")
BRANCH = "agent-bob-dev"
SEED = {
    "src/example.txt": b"original\n",
    "empty.txt": b"",
    "docs/示例.bin": b"\x00\xff\r\n",
    "vendor/shared-lib/src/lib.rs": b"pub fn fixture() {}\n",
}


def wait_for(description, check):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        time.sleep(0.3)
    raise TimeoutError(description)


def environment(root):
    keys = ("PATH", "SystemRoot", "SystemDrive", "WINDIR", "COMSPEC", "PATHEXT", "ProgramFiles")
    env = {k: os.environ[k] for k in keys if k in os.environ}
    env.update(HOME=str(root), USERPROFILE=str(root), CCCC_HOME=str(root / "c"),
               TEMP=str(root), TMP=str(root), TMPDIR=str(root), GIT_CONFIG_NOSYSTEM="1")

    if os.name == "nt":
        # Windows resolves both known folders during HomeLayout startup,
        # including when the application's own home is explicitly set.
        for key, child in (("APPDATA", "Roaming"), ("LOCALAPPDATA", "Local")):
            folder = root / "AppData" / child
            folder.mkdir(parents=True, exist_ok=True)
            env[key] = str(folder)
        for key in ("USERNAME", "USERDOMAIN", "COMPUTERNAME", "ProgramData", "ProgramW6432"):
            if key in os.environ:
                env[key] = os.environ[key]
    return env


@contextmanager
def instance(root):
    root.mkdir()
    env = environment(root)

    def cli(*args):
        return json.loads(subprocess.check_output([BINARY, *args], env=env, cwd=root, timeout=30))

    home = subprocess.check_output([BINARY, "home"], cwd=root, env=env, timeout=30,
                                   encoding="utf-8").strip()
    if Path(home).resolve() != (root / "c").resolve():
        raise RuntimeError("Test instance selected an unexpected home")

    log = root / "server.log"
    with log.open("wb") as output:
        web = subprocess.Popen([BINARY, "web", "--host", "127.0.0.1", "--port", "0"],
                               cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=output, stderr=output)

    def ready():
        if web.poll() is not None:
            # Only before authentication or the first invitation. Never dump
            # a running instance's logs, environment or credentials.
            details = []
            for source in (log, root / "c/daemon/ccccd.log"):
                if source.is_file():
                    for line in source.read_text(errors="replace").splitlines()[-12:]:
                        if re.search(r"error:|panicked|overflow|failed|denied", line, re.I):
                            if not re.search(r"key|token|secret|password|bearer", line, re.I):
                                details.append(line[:300])
            code = web.returncode & 0xffffffff
            raise RuntimeError(f"Isolated web server exited (0x{code:08x}): {details}")
        return re.search(r"http://127\.0\.0\.1:([1-9]\d*)", log.read_text(errors="replace"))

    headers = {"Content-Type": "application/json"}

    def post(route, **fields):
        connection = HTTPConnection("127.0.0.1", port, timeout=75)
        try:
            connection.request("POST", "/api/v1/" + route, json.dumps(fields), headers)
            data = json.load(connection.getresponse())
        finally:
            connection.close()
        if not data["ok"]:
            raise RuntimeError(fields.get("action", route) + ": " + data["error"]["message"])
        return data["result"]

    try:
        port = int(wait_for("web startup", ready)[1])
        bootstrap = (root / "c/web_bootstrap_token").read_text().strip()
        result = post("access-tokens", user_id="tester", is_admin=True, bootstrap_token=bootstrap)
        headers["Authorization"] = "Bearer " + result["access_token"]["token"]
        yield cli, lambda action, **fields: post("shared-groups", action=action, **fields)
    finally:
        if web.poll() is None:
            try:
                subprocess.run([BINARY, "daemon", "stop"], cwd=root, env=env, timeout=15,
                               stdout=subprocess.DEVNULL)
                web.wait(timeout=5)
            except subprocess.TimeoutExpired:
                web.kill()
                web.wait()


def verify(path, files):
    folder = Path(path)
    actual = {p.relative_to(folder).as_posix(): p.read_bytes() for p in folder.rglob("*") if p.is_file()}
    if actual != files:
        raise AssertionError(f"Checkout differs from fixture in {folder.name}")


def run(root):
    project = root / "source"
    for name, content in SEED.items():
        file = project / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content)
    for args in (["init", "-q"], ["add", "."], ["commit", "-qm", "fixture"]):
        subprocess.run(["git", "-c", "core.autocrlf=false", "-c", "user.name=Test",
                        "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false", *args],
                       cwd=project, env=environment(root), check=True)
    with instance(root / "owner") as (owner, host), instance(root / "member") as (member, peer):
        group = owner("attach", project)["group_id"]
        owner("shared", "share", group, "--name", "alice")
        main = host("workspace_status", group_id=group)["main"]
        def invite():
            try:
                return host("invite", group_id=group)["key"]
            except RuntimeError as error:
                if "endpoint is still starting" not in str(error):
                    raise

        key = wait_for("shared group endpoint", invite)
        if "#workspace=" not in key:
            raise AssertionError("Missing workspace endpoint")
        joined = peer("join", key=key, name="bob")
        local = joined["group_id"]
        if joined["workspace"].get("revision") != main or not main:
            raise AssertionError("Joined the wrong revision")
        original = joined["workspace"]["path"]
        replica = member("group", "show", local)["group"]
        scope = next(s for s in replica["scopes"] if s["scope_key"] == replica["active_scope_key"])
        expected = root / "member/c/workspaces" / group / "project"
        if not expected.samefile(original) or not expected.samefile(scope["url"]):
            raise AssertionError("The downloaded folder must be the new Group's working directory")
        verify(original, SEED)
        member("actor", "add", "bob-dev", "--group", local, "--runtime", "custom", "--command", "git --version")

        def auto_draft(cli, group_id, actor):
            def current():
                doc = cli("group", "show", group_id)["group"]
                key = next(a for a in doc["actors"] if a["id"] == actor).get("default_scope_key")
                return next((Path(s["url"]) for s in doc["scopes"] if s["scope_key"] == key), None)
            return wait_for("automatic draft for " + actor, current)

        draft = auto_draft(member, local, "bob-dev")
        verify(draft, SEED)
        owner("actor", "add", "alice-dev", "--group", group, "--runtime", "custom", "--command", "git --version")
        own = auto_draft(owner, group, "alice-dev")

        def preview(side, actor, branch, name, expected):
            def read():
                for file in (root / side / "c/state/lan_workspace").glob("*/agent-" + actor + ".updates.json"):
                    for update in json.loads(file.read_text()):
                        if update["branch"] == branch and update.get("preview_path"):
                            path = Path(update["preview_path"]) / name
                            if path.is_file() and path.read_bytes() == expected:
                                return path
                return None
            path = wait_for("automatic preview " + name, read)
            if path.stat().st_mode & 0o222:
                raise AssertionError("Writable preview")

        (own / "empty.txt").write_bytes(b"first")
        preview("member", "bob-dev", "agent-alice-dev", "empty.txt", b"first")
        (own / "empty.txt").write_bytes(b"updated")
        wait_for("updated text", lambda: "updated" in host("workspace_review", group_id=group, branch="agent-alice-dev")["review"]["diff"])
        (own / "second.txt").write_bytes(b"next")
        wait_for("second file", lambda: "second.txt" in host("workspace_review", group_id=group, branch="agent-alice-dev")["review"]["files"])
        preview("member", "bob-dev", "agent-alice-dev", "second.txt", b"next")
        preview("member", "bob-dev", "agent-alice-dev", "empty.txt", b"updated")
        verify(draft, SEED)

        def review(text):
            (draft / "src/example.txt").write_bytes(text.encode() + b"\n")

            def changed():
                result = host("workspace_review", group_id=group, branch=BRANCH)["review"]
                return result if "+" + text in result["diff"] else None

            result = wait_for("review of " + text, changed)
            if result["expected"] != main or result["truncated"] or result["files"] != ["src/example.txt"]:
                raise AssertionError("Wrong reviewed changes")
            return dict(group_id=group, branch=BRANCH, at=result["at"], expected=main)

        stale = review("draft")
        preview("owner", "alice-dev", BRANCH, "src/example.txt", b"draft\n")
        if (own / "src/example.txt").read_bytes() != SEED["src/example.txt"]:
            raise AssertionError("Local draft overwritten")
        current = review("approved")
        try:
            host("workspace_publish", **stale)
        except RuntimeError as error:
            if "stale review" not in str(error):
                raise
        else:
            raise AssertionError("Published a superseded revision")
        published = host("workspace_publish", **current)
        if not published["main"] or published["main"] == main:
            raise AssertionError("Publication did not change main")
        latest = peer("workspace_fetch", group_id=local, branch="main")
        verify(latest["path"], {**SEED, "src/example.txt": b"approved\n"})
        verify(original, SEED)
        peer("leave", group_id=local)
        wait_for("managed checkout cleanup", lambda: not draft.exists() and not Path(original).exists())
        verify(latest["path"], {**SEED, "src/example.txt": b"approved\n"})
        host("stop_sharing", group_id=group)
        if not (project / "src/example.txt").is_file():
            raise AssertionError("Original project was removed")


if __name__ == "__main__":
    BINARY = (Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="ws-", dir=None if os.name == "nt" else "/tmp") as tmp:
        run(Path(tmp).resolve())
    print("OK: automatic checkout, agent drafts, peer changes, review, publication and leave cleanup")
