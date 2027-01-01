#!/usr/bin/env python3
"""Enforce repository-wide codebase guardrails with a strict ratchet baseline.

Guardrails enforced across Web, Rust crates, macOS Tauri, iOS, and Android:
1. Production file line-count ratchet (800 lines for code, 500 lines for CSS).
   Inline Rust `#[cfg(test)] mod ... { ... }` blocks are excluded so adding unit
   tests is never penalized.
2. Web CSS `!important` count ratchet (0 allowed outside grandfathered files).
3. Unidirectional Web layer dependency boundaries (`components/ui`, `services`,
   and `utils` must not depend upward on higher UI/feature/page layers).

Existing debt is locked in `scripts/guardrails_baseline.json` so it can only
shrink over time. Run with `--tighten` after refactoring to lock in reductions.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
from pathlib import Path, PurePosixPath
import re
import sys


BASELINE_REL_PATH = PurePosixPath("scripts/guardrails_baseline.json")

CODE_LINE_LIMIT = 800
CSS_LINE_LIMIT = 500

EXCLUDED_DIR_NAMES = frozenset({
    ".git",
    "__tests__",
    "build",
    "dist",
    "examples",
    "fixtures",
    "gen",
    "generated",
    "mocks",
    "node_modules",
    "target",
    "test",
    "test_support",
    "tests",
    "Tests",
    "third-party",
})

EXCLUDED_FILE_SUFFIXES = (
    "_test.rs",
    "_tests.rs",
    ".test.ts",
    ".test.tsx",
    ".spec.ts",
    ".spec.tsx",
    ".d.ts",
    "Test.swift",
    "Tests.swift",
    "Test.kt",
    "Tests.kt",
    "Test.java",
    "Tests.java",
)

EXCLUDED_FILE_NAMES = frozenset({"tests.rs"})


@dataclass(frozen=True)
class LineScope:
    name: str
    root_rel: str
    extensions: frozenset[str]
    limit: int
    exclude_rust_test_mods: bool = False


LINE_SCOPES: tuple[LineScope, ...] = (
    LineScope("web_code", "web/src", frozenset({".ts", ".tsx"}), CODE_LINE_LIMIT),
    LineScope("web_css", "web/src", frozenset({".css"}), CSS_LINE_LIMIT),
    LineScope(
        "rust_crates",
        "crates",
        frozenset({".rs"}),
        CODE_LINE_LIMIT,
        exclude_rust_test_mods=True,
    ),
    LineScope(
        "mac_tauri",
        "apps/mac-tauri/src-tauri/src",
        frozenset({".rs"}),
        CODE_LINE_LIMIT,
        exclude_rust_test_mods=True,
    ),
    LineScope("ios_swift", "apps/ios/Sources", frozenset({".swift"}), CODE_LINE_LIMIT),
    LineScope(
        "android_code",
        "apps/android/app/src/main",
        frozenset({".kt", ".java"}),
        CODE_LINE_LIMIT,
    ),
)

# Web unidirectional layer rules: prefix under `web/src/` -> forbidden top-level
# directories under `web/src/`.
WEB_BOUNDARY_RULES: tuple[tuple[str, frozenset[str], str], ...] = (
    (
        "web/src/components/ui/",
        frozenset({"features", "pages", "services", "stores"}),
        "UI primitives must stay stateless/reusable; pass callbacks or data via props instead.",
    ),
    (
        "web/src/services/",
        frozenset({"components", "hooks", "pages"}),
        "Services must not depend on React UI layers; move shared helpers to web/src/utils/ or types.ts.",
    ),
    (
        "web/src/utils/",
        frozenset({"components", "features", "pages"}),
        "Utilities must stay layer-independent; move pure helpers out of components/ into web/src/utils/.",
    ),
)

_CFG_TEST_RE = re.compile(r"^#\[cfg\((?P<expr>.+)\)\]\s*(?://.*)?$")
_INLINE_MOD_RE = re.compile(
    r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{"
)
_CSS_COMMENT_RE = re.compile(r"/\*.*?\*/", re.DOTALL)
_CSS_IMPORTANT_RE = re.compile(r"!important\b", re.IGNORECASE)
_JS_IMPORT_FROM_RE = re.compile(
    r"""(?:^|[\s;{}])(?:import|export)\s+(?:type\s+)?[^"'`;]*?\s+from\s+["']([^"']+)["']""",
    re.MULTILINE,
)
_JS_SIDE_EFFECT_IMPORT_RE = re.compile(
    r"""(?:^|[\s;{}])import\s+["']([^"']+)["']""",
    re.MULTILINE,
)
_JS_DYNAMIC_IMPORT_RE = re.compile(r"""\bimport\s*\(\s*["']([^"']+)["']\s*\)""")


def _is_excluded(rel: PurePosixPath) -> bool:
    # build-rust-xcframework.sh stages this generated UniFFI file on developer Macs.
    if rel.as_posix() == "apps/ios/Sources/CcccClientCoreBindings/CcccClientCore.swift":
        return True
    if any(part in EXCLUDED_DIR_NAMES for part in rel.parts):
        return True
    name = rel.name
    if name in EXCLUDED_FILE_NAMES:
        return True
    return name.endswith(EXCLUDED_FILE_SUFFIXES)


def _is_cfg_test_attr(line: str) -> bool:
    match = _CFG_TEST_RE.match(line)
    if not match:
        return False
    expr = match.group("expr")
    if re.search(r"\bnot\s*\(\s*test\b", expr):
        return False
    return bool(re.search(r"\btest\b", expr))


def _match_rust_raw_string_open(line: str, idx: int) -> tuple[int, int] | None:
    """If `line[idx:]` starts a Rust raw string (`r#*"` / `br#*"` / `cr#*"`),
    return `(hash_count, next_index_after_quote)`. Otherwise return None."""
    n = len(line)
    pos = idx
    if line[pos] in ("b", "c") and pos + 1 < n and line[pos + 1] == "r":
        pos += 2
    elif line[pos] == "r":
        pos += 1
    else:
        return None
    # Make sure this isn't the middle of an identifier (e.g. `foo_r#` or `bar"`).
    if idx > 0 and (line[idx - 1].isalnum() or line[idx - 1] == "_"):
        return None
    hashes = 0
    while pos < n and line[pos] == "#":
        hashes += 1
        pos += 1
    if pos < n and line[pos] == '"':
        return hashes, pos + 1
    return None


def count_rust_production_lines(text: str) -> int:
    """Return line count excluding top-level `#[cfg(test)] mod <name> { ... }` blocks."""
    lines = text.splitlines()
    total = len(lines)
    excluded = 0
    i = 0
    while i < total:
        if _is_cfg_test_attr(lines[i]):
            j = i + 1
            while j < total:
                stripped = lines[j].strip()
                if not stripped or stripped.startswith("//") or stripped.startswith("#["):
                    j += 1
                    continue
                break
            if j < total and _INLINE_MOD_RE.match(lines[j]):
                depth = 0
                found_open = False
                in_block_comment = 0
                in_string = False
                raw_hashes: int | None = None
                k = j
                while k < total:
                    s = lines[k]
                    idx = 0
                    n = len(s)
                    while idx < n:
                        ch = s[idx]
                        nxt = s[idx + 1] if idx + 1 < n else ""
                        if in_block_comment > 0:
                            if ch == "/" and nxt == "*":
                                in_block_comment += 1
                                idx += 2
                            elif ch == "*" and nxt == "/":
                                in_block_comment -= 1
                                idx += 2
                            else:
                                idx += 1
                            continue
                        if raw_hashes is not None:
                            if ch == '"':
                                close = "#" * raw_hashes
                                if s[idx + 1 : idx + 1 + raw_hashes] == close:
                                    idx += 1 + raw_hashes
                                    raw_hashes = None
                                    continue
                            idx += 1
                            continue
                        if in_string:
                            if ch == "\\":
                                idx += 2
                                continue
                            if ch == '"':
                                in_string = False
                            idx += 1
                            continue
                        if ch == "/" and nxt == "/":
                            break
                        if ch == "/" and nxt == "*":
                            in_block_comment += 1
                            idx += 2
                            continue
                        raw_open = _match_rust_raw_string_open(s, idx)
                        if raw_open is not None:
                            raw_hashes, idx = raw_open
                            continue
                        if ch == '"':
                            in_string = True
                            idx += 1
                            continue
                        if ch == "'":
                            # Distinguish char literals ('a', '\n', '\x7f', '\u{...}') from lifetimes ('a).
                            if idx + 1 < n and s[idx + 1] == "\\":
                                end = s.find("'", idx + 2)
                                if end != -1:
                                    idx = end + 1
                                    continue
                            elif idx + 2 < n and s[idx + 2] == "'":
                                idx += 3
                                continue
                            idx += 1
                            continue
                        if ch == "{":
                            depth += 1
                            found_open = True
                        elif ch == "}":
                            depth -= 1
                        idx += 1
                    k += 1
                    if found_open and depth <= 0:
                        break
                excluded += k - i
                i = k
                continue
        i += 1
    return total - excluded


def strip_js_comments(text: str) -> str:
    """Strip JS/TS comments while preserving quoted strings and template literals."""
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if ch in ('"', "'", "`"):
            quote = ch
            out.append(ch)
            i += 1
            while i < n:
                c = text[i]
                out.append(c)
                if c == "\\" and i + 1 < n:
                    out.append(text[i + 1])
                    i += 2
                    continue
                i += 1
                if c == quote:
                    break
            continue
        if ch == "/" and nxt == "/":
            i += 2
            while i < n and text[i] != "\n":
                i += 1
            continue
        if ch == "/" and nxt == "*":
            i += 2
            while i + 1 < n and not (text[i] == "*" and text[i + 1] == "/"):
                if text[i] == "\n":
                    out.append("\n")
                i += 1
            i = min(i + 2, n)
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def _normalize_posix(path: PurePosixPath) -> PurePosixPath:
    parts: list[str] = []
    for part in path.parts:
        if part in ("", "."):
            continue
        if part == "..":
            if parts:
                parts.pop()
        else:
            parts.append(part)
    return PurePosixPath(*parts)


def resolve_web_import(source_rel: PurePosixPath, specifier: str) -> PurePosixPath | None:
    """Resolve a local TS/TSX import specifier into a `web/src/...` relative path."""
    if specifier.startswith("@/"):
        return _normalize_posix(PurePosixPath("web/src") / specifier[2:])
    if specifier.startswith("."):
        return _normalize_posix(source_rel.parent / specifier)
    return None


def scan_repository(
    root: Path,
) -> tuple[dict[str, tuple[int, int]], dict[str, int], list[tuple[str, str, str]]]:
    """Scan the repository and return:
    - `over_limit_files`: rel_path -> (actual_lines, limit) for every file exceeding its limit
    - `css_important`: rel_path -> count for every non-test CSS file with `!important` > 0
    - `web_boundary_hits`: sorted list of `(source_rel, target_rel, guidance)`
    """
    over_limit_files: dict[str, tuple[int, int]] = {}
    css_important: dict[str, int] = {}
    web_boundary_hits: set[tuple[str, str, str]] = set()

    for scope in LINE_SCOPES:
        base = root / scope.root_rel
        if not base.exists():
            continue
        for path in sorted(base.rglob("*")):
            if not path.is_file() or path.suffix not in scope.extensions:
                continue
            rel = PurePosixPath(path.relative_to(root).as_posix())
            if _is_excluded(rel):
                continue
            text = path.read_text(encoding="utf-8", errors="replace")
            if scope.exclude_rust_test_mods:
                line_count = count_rust_production_lines(text)
            else:
                line_count = len(text.splitlines())
            if line_count > scope.limit:
                over_limit_files[rel.as_posix()] = (line_count, scope.limit)

            if scope.name == "web_css":
                uncommented = _CSS_COMMENT_RE.sub("", text)
                count = len(_CSS_IMPORTANT_RE.findall(uncommented))
                if count > 0:
                    css_important[rel.as_posix()] = count

            if scope.name == "web_code":
                rel_str = rel.as_posix()
                for prefix, forbidden_layers, guidance in WEB_BOUNDARY_RULES:
                    if not rel_str.startswith(prefix):
                        continue
                    stripped = strip_js_comments(text)
                    specifiers = (
                        _JS_IMPORT_FROM_RE.findall(stripped)
                        + _JS_SIDE_EFFECT_IMPORT_RE.findall(stripped)
                        + _JS_DYNAMIC_IMPORT_RE.findall(stripped)
                    )
                    for spec in specifiers:
                        resolved = resolve_web_import(rel, spec)
                        if resolved is None:
                            continue
                        parts = resolved.parts
                        if len(parts) >= 3 and parts[0] == "web" and parts[1] == "src":
                            if parts[2] in forbidden_layers:
                                web_boundary_hits.add((rel_str, resolved.as_posix(), guidance))

    return over_limit_files, css_important, sorted(web_boundary_hits)


def load_baseline(baseline_path: Path) -> dict:
    if not baseline_path.exists():
        raise FileNotFoundError(
            f"Missing guardrails baseline: {baseline_path}. "
            "Run `python3 scripts/check_codebase_guardrails.py --init-baseline` to generate it."
        )
    data = json.loads(baseline_path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError(f"Invalid baseline JSON object in {baseline_path}")
    return data


def format_baseline(
    file_lines: dict[str, int],
    css_important: dict[str, int],
    web_boundary_allowlist: list[str],
) -> dict:
    return {
        "schema_version": 1,
        "limits": {
            "code_lines": CODE_LINE_LIMIT,
            "css_lines": CSS_LINE_LIMIT,
            "css_important": 0,
        },
        "file_lines": dict(sorted(file_lines.items())),
        "css_important": dict(sorted(css_important.items())),
        "web_boundary_allowlist": sorted(set(web_boundary_allowlist)),
    }


def evaluate(root: Path, baseline: dict) -> tuple[list[str], list[str], dict]:
    """Compare live repository scan against the ratchet baseline.

    Returns `(violations, tighten_notes, tightened_baseline)`.
    """
    over_limit_files, css_important, web_boundary_hits = scan_repository(root)

    base_lines: dict[str, int] = {
        str(k): int(v) for k, v in (baseline.get("file_lines") or {}).items()
    }
    base_important: dict[str, int] = {
        str(k): int(v) for k, v in (baseline.get("css_important") or {}).items()
    }
    base_boundaries: set[str] = {
        str(item) for item in (baseline.get("web_boundary_allowlist") or [])
    }

    violations: list[str] = []
    tighten_notes: list[str] = []

    # 1. File line-count ratchet
    for rel_str, (actual, limit) in sorted(over_limit_files.items()):
        allowed = base_lines.get(rel_str)
        if allowed is None:
            violations.append(
                f"[file-lines] {rel_str}: {actual} lines exceeds limit {limit} "
                f"(new oversized file). Split responsibilities into focused sub-modules instead."
            )
        elif actual > allowed:
            violations.append(
                f"[file-lines] {rel_str}: {actual} lines exceeds ratchet baseline {allowed} "
                f"(limit {limit}, +{actual - allowed} lines). Extract cohesive helpers/components "
                f"instead of growing this file."
            )
        elif actual < allowed:
            tighten_notes.append(f"file_lines: {rel_str} {allowed} -> {actual}")

    for rel_str, allowed in sorted(base_lines.items()):
        if rel_str not in over_limit_files:
            tighten_notes.append(f"file_lines: {rel_str} {allowed} -> removed (<= limit or deleted)")

    # 2. CSS `!important` ratchet
    for rel_str, actual in sorted(css_important.items()):
        allowed = base_important.get(rel_str, 0)
        if actual > allowed:
            if allowed == 0:
                violations.append(
                    f"[css-important] {rel_str}: found {actual} `!important` override(s) "
                    "(limit 0). Use semantic CSS variables or component-scoped selectors instead."
                )
            else:
                violations.append(
                    f"[css-important] {rel_str}: {actual} `!important` overrides exceeds "
                    f"ratchet baseline {allowed} (+{actual - allowed}). Avoid adding new `!important` rules."
                )
        elif actual < allowed:
            tighten_notes.append(f"css_important: {rel_str} {allowed} -> {actual}")

    for rel_str, allowed in sorted(base_important.items()):
        if rel_str not in css_important:
            tighten_notes.append(f"css_important: {rel_str} {allowed} -> 0 (removed)")

    # 3. Web layer dependency boundaries
    live_edges: set[str] = set()
    for source_rel, target_rel, guidance in web_boundary_hits:
        edge = f"{source_rel} -> {target_rel}"
        live_edges.add(edge)
        if edge not in base_boundaries:
            violations.append(f"[web-boundary] {edge}: forbidden upward import. {guidance}")

    for edge in sorted(base_boundaries - live_edges):
        tighten_notes.append(f"web_boundary_allowlist: {edge} -> removed")

    # Compute strictly tightened baseline (never raises any limit or adds new entries).
    tightened_lines = {
        rel_str: min(actual, base_lines[rel_str])
        for rel_str, (actual, _limit) in over_limit_files.items()
        if rel_str in base_lines
    }
    tightened_important = {
        rel_str: min(actual, base_important[rel_str])
        for rel_str, actual in css_important.items()
        if rel_str in base_important
    }
    tightened_boundaries = sorted(base_boundaries & live_edges)
    tightened = format_baseline(tightened_lines, tightened_important, tightened_boundaries)

    return violations, tighten_notes, tightened


def write_baseline(baseline_path: Path, data: dict) -> None:
    baseline_path.parent.mkdir(parents=True, exist_ok=True)
    baseline_path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="Repository root directory (default: repo containing this script).",
    )
    parser.add_argument(
        "--baseline",
        type=Path,
        default=None,
        help="Optional explicit path to guardrails_baseline.json.",
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--tighten",
        action="store_true",
        help="Shrink or prune baseline entries after refactoring (never raises limits).",
    )
    mode.add_argument(
        "--init-baseline",
        action="store_true",
        help="Generate a fresh baseline snapshot from the current repository (initial setup only).",
    )
    args = parser.parse_args(argv)

    root = args.root.resolve()
    baseline_path = (args.baseline or (root / BASELINE_REL_PATH)).resolve()

    if args.init_baseline:
        over_limit_files, css_important, web_boundary_hits = scan_repository(root)
        snapshot = format_baseline(
            {rel: actual for rel, (actual, _limit) in over_limit_files.items()},
            css_important,
            [f"{src} -> {dst}" for src, dst, _guidance in web_boundary_hits],
        )
        write_baseline(baseline_path, snapshot)
        print(
            f"Wrote baseline to {baseline_path} "
            f"({len(snapshot['file_lines'])} oversized files, "
            f"{sum(snapshot['css_important'].values())} CSS !important across "
            f"{len(snapshot['css_important'])} files, "
            f"{len(snapshot['web_boundary_allowlist'])} web boundary exceptions)."
        )
        return 0

    try:
        baseline = load_baseline(baseline_path)
    except (OSError, ValueError) as error:
        print(str(error), file=sys.stderr)
        return 2

    violations, tighten_notes, tightened = evaluate(root, baseline)
    if violations:
        print("Codebase guardrails check FAILED:", file=sys.stderr)
        for item in violations:
            print(f"  - {item}", file=sys.stderr)
        print(
            f"\nFound {len(violations)} guardrail violation(s). "
            "Keep files under the 800-line code / 500-line CSS limits, avoid new `!important` "
            "overrides, and respect Web layer boundaries.",
            file=sys.stderr,
        )
        return 1

    if args.tighten:
        if tighten_notes:
            write_baseline(baseline_path, tightened)
            print(f"Tightened {len(tighten_notes)} baseline entry/entries in {baseline_path}:")
            for note in tighten_notes:
                print(f"  - {note}")
        else:
            print("Baseline is already as tight as the current repository.")
        return 0

    summary = (
        f"OK: codebase guardrails ratchet "
        f"(code <= {CODE_LINE_LIMIT}, css <= {CSS_LINE_LIMIT}, "
        f"tracked debt: {len(baseline.get('file_lines') or {})} files, "
        f"{sum((baseline.get('css_important') or {}).values())} !important, "
        f"{len(baseline.get('web_boundary_allowlist') or [])} boundary exception(s))"
    )
    print(summary)
    if tighten_notes:
        print(
            f"Tip: {len(tighten_notes)} baseline entry/entries can be tightened. "
            "Run `python3 scripts/check_codebase_guardrails.py --tighten` to lock in the improvement."
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
