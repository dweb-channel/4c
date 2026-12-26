import type MarkdownIt from "markdown-it";
import type { Token } from "markdown-it";
import {
  findMessageInlinePathRanges,
  findMessagePathRanges,
  messageHrefPath,
} from "../utils/messagePaths";

const FILE_SCHEME_RE = /^file:\/\//iu;

/**
 * Mark message paths and safely rewrite `file://` Markdown links:
 * - Workspace `file://` links become clickable CCCC file preview targets (`data-message-path`);
 * - Non-workspace `file://` links degrade to clean inline text without emitting raw `[a](file://...)`
 *   or dead `<a href="file://...">` anchors;
 * - `file://` images are downgraded to plain alt text and never emit `<img src="file://...">`.
 */
export function markdownPaths(md: MarkdownIt) {
  const defaultValidateLink = md.validateLink.bind(md);
  md.validateLink = (url: string) =>
    FILE_SCHEME_RE.test(String(url || "").trim()) || defaultValidateLink(url);

  md.core.ruler.push("message_paths", (state) => {
    const rawRoot = state.env?.pathRoot;
    const root = typeof rawRoot === "string" ? rawRoot : "";

    for (const block of state.tokens) {
      if (block.type !== "inline" || !block.children) continue;
      const linkStack: Array<"message_path" | "local_file" | null> = [];
      block.children = block.children.flatMap((child): Token[] => {
        if (child.type === "image" && FILE_SCHEME_RE.test(child.attrGet("src") || "")) {
          const text = new state.Token("text", "", 0);
          text.content = child.content || "";
          return text.content ? [text] : [];
        }
        if (child.type === "link_open") {
          const href = child.attrGet("href") || "";
          if (FILE_SCHEME_RE.test(href)) {
            const relPath = root ? messageHrefPath(href, root) : null;
            if (relPath) {
              linkStack.push("message_path");
              const open = new state.Token("message_path_open", "span", 1);
              open.attrSet("role", "button");
              open.attrSet("tabindex", "0");
              open.attrSet("data-message-path", relPath);
              open.attrSet("title", relPath);
              open.attrSet("class", "cursor-pointer underline underline-offset-2 hover:opacity-80");
              return [open];
            }
            linkStack.push("local_file");
            const open = new state.Token("local_file_open", "span", 1);
            open.attrSet("data-local-file-ref", "");
            open.attrSet("class", "underline decoration-dotted underline-offset-2 opacity-90");
            return [open];
          }
          linkStack.push(null);
          return [child];
        }
        if (child.type === "link_close") {
          const mode = linkStack.pop();
          if (mode === "message_path") {
            return [new state.Token("message_path_close", "span", -1)];
          }
          if (mode === "local_file") {
            return [new state.Token("local_file_close", "span", -1)];
          }
          return [child];
        }
        if (
          !root ||
          linkStack.length > 0 ||
          (child.type !== "text" && child.type !== "code_inline")
        )
          return [child];
        const ranges =
          child.type === "code_inline"
            ? findMessageInlinePathRanges(child.content, root)
            : findMessagePathRanges(child.content, root);
        if (!ranges.length) return [child];
        const result: Token[] = [];
        const addText = (content: string) => {
          if (!content) return;
          const token = new state.Token("text", "", 0);
          token.content = content;
          result.push(token);
        };
        if (child.type === "code_inline")
          result.push(new state.Token("message_code_open", "code", 1));
        let cursor = 0;
        for (const range of ranges) {
          addText(child.content.slice(cursor, range.start));
          const open = new state.Token("message_path_open", "span", 1);
          open.attrSet("role", "button");
          open.attrSet("tabindex", "0");
          open.attrSet("data-message-path", range.path);
          open.attrSet(
            "class",
            "cursor-pointer break-all underline underline-offset-2 hover:opacity-80",
          );
          result.push(open);
          addText(child.content.slice(range.start, range.end));
          result.push(new state.Token("message_path_close", "span", -1));
          cursor = range.end;
        }
        addText(child.content.slice(cursor));
        if (child.type === "code_inline")
          result.push(new state.Token("message_code_close", "code", -1));
        return result;
      });
    }
  });
}
