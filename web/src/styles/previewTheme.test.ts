import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vite-plus/test";

const css = readFileSync(resolve(import.meta.dirname, "previewTheme.css"), "utf8");

function extractBlock(selector: string): string {
  const start = css.indexOf(selector);
  if (start === -1) return "";
  const open = css.indexOf("{", start);
  if (open === -1) return "";
  let depth = 0;
  for (let i = open; i < css.length; i += 1) {
    if (css[i] === "{") depth += 1;
    else if (css[i] === "}") {
      depth -= 1;
      if (depth === 0) return css.slice(open, i + 1);
    }
  }
  return "";
}

describe("previewTheme light architectural surfaces and rich-text contrast", () => {
  it("uses pure white canvas, cool-neutral chrome, and light neutral user bubble in light mode", () => {
    const lightRoot = extractBlock(':root[data-ui-style="preview"]:not(.dark) {');
    expect(lightRoot).toContain("--color-chat-bg: #ffffff;");
    expect(lightRoot).toContain("--color-sidebar-bg: #f7f7f8;");
    expect(lightRoot).toContain("--preview-bubble-ai-bg: transparent;");
    // 浅色用户气泡采用高明度中性微灰表面 + 深炭黑主墨，避免黑底吞没链接或富文本。
    expect(lightRoot).toContain("--preview-bubble-user-bg: #f2f3f5;");
    expect(lightRoot).toContain("--preview-bubble-user-fg: #141416;");
  });

  it("enforces high-contrast link colors in both light and dark message surfaces", () => {
    const lightLink = extractBlock(':root[data-ui-style="preview"]:not(.dark) .lcd-row-content a');
    const darkLink = extractBlock(':root[data-ui-style="preview"].dark .lcd-row-content a');
    expect(lightLink).toContain("color: #1d4ed8 !important;");
    expect(darkLink).toContain("color: #93c5fd !important;");
  });

  it("keeps dark theme tokens intact without light-mode leakage", () => {
    const darkRoot = extractBlock(':root[data-ui-style="preview"].dark {');
    expect(darkRoot).toContain("--color-chat-bg: #141415;");
    expect(darkRoot).toContain("--color-sidebar-bg: #19191b;");
    expect(darkRoot).toContain("--preview-bubble-user-bg: #2f313a;");
  });

  it("gives the preview composer a symmetric horizontal overhang wider than the reading column", () => {
    const readingColumn = extractBlock(':root[data-ui-style="preview"] .chat-reading-width {');
    expect(readingColumn).toContain("--preview-reading-width:");
    expect(readingColumn).toContain("--preview-composer-overhang: 1.5rem;");
    expect(readingColumn).toContain("max-width: var(--preview-reading-width);");
    expect(css).toContain(
      "max-width: calc(var(--preview-reading-width) + var(--preview-composer-overhang) * 2);",
    );
  });
});
