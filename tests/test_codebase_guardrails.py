from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[1]
CHECK = ROOT / "scripts/check_codebase_guardrails.py"
BASELINE = ROOT / "scripts/guardrails_baseline.json"


def run_check(root: Path, *extra_args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(CHECK), "--root", str(root), *extra_args],
        capture_output=True,
        text=True,
        check=False,
    )


def write_lines(path: Path, count: int, template: str = "const x = 1;") -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(f"{template} // {i}" for i in range(count)) + "\n", encoding="utf-8")


def write_baseline(
    root: Path,
    *,
    file_lines: dict[str, int] | None = None,
    css_important: dict[str, int] | None = None,
    web_boundary_allowlist: list[str] | None = None,
) -> Path:
    baseline_path = root / "scripts/guardrails_baseline.json"
    baseline_path.parent.mkdir(parents=True, exist_ok=True)
    payload = {
        "schema_version": 1,
        "limits": {
            "code_lines": 800,
            "css_lines": 500,
            "css_important": 0,
        },
        "file_lines": file_lines or {},
        "css_important": css_important or {},
        "web_boundary_allowlist": web_boundary_allowlist or [],
    }
    baseline_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return baseline_path


class CodebaseGuardrailsTest(unittest.TestCase):
    def test_repository_satisfies_guardrails_and_wires_ci_quality_job(self) -> None:
        self.assertTrue(BASELINE.exists(), "scripts/guardrails_baseline.json must exist")
        result = run_check(ROOT)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        workflow = yaml.load(
            (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"),
            Loader=yaml.BaseLoader,
        )
        quality_runs = "\n".join(
            step.get("run", "") for step in workflow["jobs"]["quality"].get("steps", [])
        )
        self.assertIn("scripts/check_codebase_guardrails.py", quality_runs)

    def test_file_line_ratchet_blocks_new_and_growing_files_and_tightens_reductions(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            baseline_path = write_baseline(
                work,
                file_lines={
                    "web/src/pages/LegacyPage.tsx": 900,
                    "crates/demo/src/legacy.rs": 850,
                },
            )
            write_lines(work / "web/src/pages/LegacyPage.tsx", 900)
            write_lines(work / "crates/demo/src/legacy.rs", 850, template="fn f() {}")
            write_lines(work / "apps/ios/Sources/App.swift", 800, template="let x = 1")
            write_lines(work / "apps/android/app/src/main/Main.kt", 800, template="val x = 1")
            write_lines(work / "web/src/styles/app.css", 500, template=".a { color: red; }")

            # Clean baseline passes.
            ok = run_check(work)
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)

            # New oversized files across Web, CSS, iOS, and Android fail.
            write_lines(work / "web/src/pages/NewHuge.tsx", 801)
            write_lines(work / "web/src/styles/big.css", 501, template=".b { color: blue; }")
            write_lines(work / "apps/ios/Sources/Huge.swift", 801, template="let y = 2")
            write_lines(work / "apps/android/app/src/main/Huge.kt", 801, template="val y = 2")
            # Growing an already-grandfathered file by 1 line also fails.
            write_lines(work / "web/src/pages/LegacyPage.tsx", 901)

            failed = run_check(work)
            self.assertEqual(failed.returncode, 1)
            self.assertIn("web/src/pages/NewHuge.tsx: 801 lines exceeds limit 800", failed.stderr)
            self.assertIn("web/src/styles/big.css: 501 lines exceeds limit 500", failed.stderr)
            self.assertIn("apps/ios/Sources/Huge.swift: 801 lines exceeds limit 800", failed.stderr)
            self.assertIn(
                "apps/android/app/src/main/Huge.kt: 801 lines exceeds limit 800", failed.stderr
            )
            self.assertIn(
                "web/src/pages/LegacyPage.tsx: 901 lines exceeds ratchet baseline 900",
                failed.stderr,
            )

            # --tighten must NEVER raise limits or rewrite baseline when violations exist.
            before_text = baseline_path.read_text(encoding="utf-8")
            tighten_blocked = run_check(work, "--tighten")
            self.assertEqual(tighten_blocked.returncode, 1)
            self.assertEqual(baseline_path.read_text(encoding="utf-8"), before_text)

            # Remove violations and shrink grandfathered files.
            (work / "web/src/pages/NewHuge.tsx").unlink()
            (work / "web/src/styles/big.css").unlink()
            (work / "apps/ios/Sources/Huge.swift").unlink()
            (work / "apps/android/app/src/main/Huge.kt").unlink()
            write_lines(work / "web/src/pages/LegacyPage.tsx", 820)
            write_lines(work / "crates/demo/src/legacy.rs", 750, template="fn f() {}")

            improved = run_check(work)
            self.assertEqual(improved.returncode, 0, improved.stdout + improved.stderr)
            self.assertIn("--tighten", improved.stdout)

            tightened = run_check(work, "--tighten")
            self.assertEqual(tightened.returncode, 0, tightened.stdout + tightened.stderr)
            new_baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
            self.assertEqual(
                new_baseline["file_lines"],
                {"web/src/pages/LegacyPage.tsx": 820},
            )

    def test_only_generated_ios_bindings_are_exempt(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            write_baseline(work)
            sources = work / "apps/ios/Sources"
            write_lines(sources / "CcccClientCoreBindings/CcccClientCore.swift", 3628)
            result = run_check(work)
            self.assertEqual(result.returncode, 0, result.stderr)

            write_lines(sources / "App/CcccClientCore.swift", 801)
            result = run_check(work)
            self.assertEqual(result.returncode, 1)
            self.assertIn("App/CcccClientCore.swift: 801 lines", result.stderr)

    def test_test_files_and_rust_inline_test_modules_are_exempt_without_truncating_prod(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            write_baseline(work)

            # Dedicated test files across all stacks are exempt.
            write_lines(work / "web/src/pages/Big.test.tsx", 1200)
            write_lines(work / "crates/demo/src/tests.rs", 1200, template="fn t() {}")
            write_lines(work / "crates/demo/src/foo_tests.rs", 1200, template="fn t() {}")
            write_lines(work / "crates/demo/tests/integration.rs", 1200, template="fn t() {}")
            write_lines(work / "apps/ios/Sources/FooTests.swift", 1200, template="let t = 1")
            write_lines(work / "apps/android/app/src/main/FooTest.kt", 1200, template="val t = 1")

            # Rust file with 650 prod lines, a top-level #[cfg(test)] helper fn, and a 450-line
            # inline #[cfg(all(test, unix))] mod tests containing tricky raw strings and comments.
            prod_body = "\n".join(f"pub fn prod_{i}() {{}}" for i in range(650))
            test_mod_lines = [
                "#[cfg(all(test, unix))]",
                "mod tests {",
                '    const RAW: &str = r#"\n        }}}) not closing brace\n    "#;',
                "    /* nested /* } */ comment */",
                *[f"    #[test] fn case_{i}() {{ assert_eq!(1, 1); }}" for i in range(440)],
                "}",
            ]
            rs_ok = work / "crates/demo/src/with_inline_tests.rs"
            rs_ok.parent.mkdir(parents=True, exist_ok=True)
            rs_ok.write_text(
                "#[cfg(test)]\nfn early_helper() {}\n"
                + prod_body
                + "\n"
                + "\n".join(test_mod_lines)
                + "\n",
                encoding="utf-8",
            )
            ok = run_check(work)
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)

            # A top-level #[cfg(test)] helper fn must NOT hide 850 lines of prod code after it.
            rs_bad = work / "crates/demo/src/oversized_after_cfg_helper.rs"
            rs_bad.write_text(
                "#[cfg(test)]\nfn early_helper() {}\n"
                + "\n".join(f"pub fn prod_{i}() {{}}" for i in range(850))
                + "\n",
                encoding="utf-8",
            )
            failed = run_check(work)
            self.assertEqual(failed.returncode, 1)
            self.assertIn("crates/demo/src/oversized_after_cfg_helper.rs", failed.stderr)

    def test_css_important_ratchet_ignores_comments_and_blocks_increases(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            baseline_path = write_baseline(
                work,
                css_important={"web/src/styles/legacy.css": 2},
            )
            legacy_css = work / "web/src/styles/legacy.css"
            legacy_css.parent.mkdir(parents=True, exist_ok=True)
            legacy_css.write_text(
                "/* do not count !important in comments */\n"
                ".a { color: red !important; }\n"
                ".b { display: block !IMPORTANT; }\n",
                encoding="utf-8",
            )
            clean_css = work / "web/src/styles/clean.css"
            clean_css.write_text("/* !important */\n.c { color: green; }\n", encoding="utf-8")

            ok = run_check(work)
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)

            # Adding !important to a new file or exceeding a grandfathered count fails.
            clean_css.write_text(".c { color: green !important; }\n", encoding="utf-8")
            legacy_css.write_text(
                ".a { color: red !important; }\n"
                ".b { display: block !important; }\n"
                ".d { margin: 0 !important; }\n",
                encoding="utf-8",
            )
            failed = run_check(work)
            self.assertEqual(failed.returncode, 1)
            self.assertIn("[css-important] web/src/styles/clean.css", failed.stderr)
            self.assertIn(
                "[css-important] web/src/styles/legacy.css: 3 `!important` overrides exceeds ratchet baseline 2",
                failed.stderr,
            )

            # Removing all !important lets --tighten prune the entry completely.
            clean_css.write_text(".c { color: green; }\n", encoding="utf-8")
            legacy_css.write_text(".a { color: red; }\n", encoding="utf-8")
            tightened = run_check(work, "--tighten")
            self.assertEqual(tightened.returncode, 0, tightened.stdout + tightened.stderr)
            self.assertEqual(
                json.loads(baseline_path.read_text(encoding="utf-8"))["css_important"],
                {},
            )

    def test_web_layer_boundaries_block_relative_alias_and_dynamic_upward_imports(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            baseline_path = write_baseline(
                work,
                web_boundary_allowlist=[
                    "web/src/utils/legacy.ts -> web/src/components/workspace/path"
                ],
            )
            legacy_util = work / "web/src/utils/legacy.ts"
            legacy_util.parent.mkdir(parents=True, exist_ok=True)
            legacy_util.write_text(
                'import { helper } from "../components/workspace/path";\n'
                '// import { fake } from "../pages/Ignored";\n'
                'export const note = "import x from \'@/pages/Ignored\'";\n'
                "export const v = helper;\n",
                encoding="utf-8",
            )
            ok = run_check(work)
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)

            # Violations via relative, alias, re-export, and dynamic import.
            ui_file = work / "web/src/components/ui/Button.tsx"
            ui_file.parent.mkdir(parents=True, exist_ok=True)
            ui_file.write_text(
                'import { api } from "@/services/api";\n'
                'export { Home } from "../../pages/Home";\n'
                'export const load = () => import("@/stores/app");\n'
                "export const x = api;\n",
                encoding="utf-8",
            )
            svc_file = work / "web/src/services/client.ts"
            svc_file.parent.mkdir(parents=True, exist_ok=True)
            svc_file.write_text('import { useChat } from "@/hooks/useChat";\n', encoding="utf-8")

            failed = run_check(work)
            self.assertEqual(failed.returncode, 1)
            self.assertIn(
                "[web-boundary] web/src/components/ui/Button.tsx -> web/src/services/api",
                failed.stderr,
            )
            self.assertIn(
                "[web-boundary] web/src/components/ui/Button.tsx -> web/src/pages/Home",
                failed.stderr,
            )
            self.assertIn(
                "[web-boundary] web/src/components/ui/Button.tsx -> web/src/stores/app",
                failed.stderr,
            )
            self.assertIn(
                "[web-boundary] web/src/services/client.ts -> web/src/hooks/useChat",
                failed.stderr,
            )

            # Fix violations and remove legacy allowlisted import, then --tighten cleans it up.
            ui_file.unlink()
            svc_file.unlink()
            legacy_util.write_text("export const v = 1;\n", encoding="utf-8")
            tightened = run_check(work, "--tighten")
            self.assertEqual(tightened.returncode, 0, tightened.stdout + tightened.stderr)
            self.assertEqual(
                json.loads(baseline_path.read_text(encoding="utf-8"))["web_boundary_allowlist"],
                [],
            )


if __name__ == "__main__":
    unittest.main()
