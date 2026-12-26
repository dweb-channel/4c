import MarkdownIt from "markdown-it";
import { expect, it } from "vite-plus/test";
import { markdownMentions } from "./markdownMentions";
import { markdownPaths } from "./markdownPaths";

const md = new MarkdownIt({ html: false, linkify: true }).use(markdownMentions).use(markdownPaths);

it("escapes path attributes and text", () => {
  const html = md.render("`docs/a&b.md`", { pathRoot: "/repo" });
  expect(html).toContain('data-message-path="docs/a&amp;b.md"');
  expect(html).toContain("docs/a&amp;b.md</span>");
});

it("rewrites workspace file:// links to clickable preview buttons and strips non-workspace file:// anchors", () => {
  const inside = md.render("[chet.ts](file:///repo/src/chet.ts#L10-L20)", { pathRoot: "/repo" });
  expect(inside).toContain('data-message-path="src/chet.ts"');
  expect(inside).toContain(">chet.ts</span>");
  expect(inside).not.toContain("file://");
  expect(inside).not.toContain("<a ");

  const outside = md.render("[notes.md](file:///other/notes.md)", { pathRoot: "/repo" });
  expect(outside).toContain("data-local-file-ref");
  expect(outside).toContain(">notes.md</span>");
  expect(outside).not.toContain("file://");
  expect(outside).not.toContain("<a ");

  // file:// images must never emit <img src="file://...">
  const image = md.render("![secret](file:///etc/passwd)", { pathRoot: "/repo" });
  expect(image).not.toContain("<img");
  expect(image).not.toContain("file://");
});
