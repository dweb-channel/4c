import type { BugReportContext } from "../../services/api/diagnostics";

export type BugReportKind = "bug" | "feature";

export const BUG_REPORT_REPO = "dweb-channel/4c";
export const BUG_REPORT_NEW_ISSUE_URL = `https://github.com/${BUG_REPORT_REPO}/issues/new`;
// Keep well under browser/GitHub query-string limits so opening never drops content silently.
export const MAX_GITHUB_ISSUE_URL_CHARS = 7_200;
export const MAX_REPORT_TITLE_CHARS = 180;

export function formatRuntimeSummary(context: BugReportContext): string {
  if (!context.active_runtimes.length) return "none";
  return context.active_runtimes
    .map((item) => {
      const mode =
        item.runtime_mode && item.runtime_mode !== "default" ? item.runtime_mode : item.runner;
      const count = item.count > 1 ? ` ×${item.count}` : "";
      const state = item.running === false ? " (stopped)" : "";
      return `${item.runtime} (${mode}${state})${count}`;
    })
    .join(", ");
}

export function buildDiagnosticsMarkdown(
  context: BugReportContext | null,
  uiLanguage: string,
): string {
  if (!context) {
    const fallbackPlatform =
      typeof navigator !== "undefined" && navigator.platform ? navigator.platform : "unknown";
    return [
      "## Environment",
      `- Platform: ${fallbackPlatform}`,
      `- UI Language: ${uiLanguage || "en"}`,
      "- Diagnostics: unavailable (client-only fallback)",
    ].join("\n");
  }

  const webVer = context.web_version || "unknown";
  const daemonVer = context.daemon_version || "unknown";
  const matchNote =
    context.web_version && context.daemon_version
      ? webVer === daemonVer
        ? " (match)"
        : " (mismatch)"
      : "";

  const lines: string[] = [
    "## Environment",
    `- Version: web v${webVer} / daemon v${daemonVer}${matchNote}`,
    `- OS: ${context.os} (${context.arch})`,
    `- UI Language: ${uiLanguage || "en"}`,
    `- Active Runtimes: ${formatRuntimeSummary(context)}`,
    `- Developer Mode: ${context.developer_mode ? "on" : "off"}`,
  ];

  lines.push("");
  lines.push("## Recent Logs (Redacted)");
  if (context.log_excerpt.length > 0) {
    const rawBlock = context.log_excerpt.join("\n");
    const backtickRuns = Array.from(rawBlock.matchAll(/`+/g), (match) => match[0].length);
    const fence = "`".repeat(Math.max(3, ...backtickRuns.map((n) => n + 1)));
    lines.push(`${fence}text`);
    lines.push(rawBlock);
    lines.push(fence);
    if (context.log_total_candidates > context.log_excerpt.length) {
      lines.push(
        `_Showing ${context.log_excerpt.length} of ${context.log_total_candidates} recent lines (prioritizing WARN/ERROR); paths, URLs, emails, IPs, and secrets redacted._`,
      );
    }
  } else {
    lines.push("_No recent daemon/web log entries found._");
  }

  return lines.join("\n");
}

export function buildBugReportMarkdown(args: {
  kind: BugReportKind;
  description: string;
  includeDiagnostics: boolean;
  diagnosticsMarkdown: string;
}): string {
  const sectionTitle = args.kind === "bug" ? "## Description" : "## Proposal";
  const trimmed = args.description.trim();
  const parts = [
    sectionTitle,
    trimmed ||
      (args.kind === "bug"
        ? "_Describe what happened and steps to reproduce._"
        : "_Describe the proposed improvement._"),
  ];
  if (args.includeDiagnostics && args.diagnosticsMarkdown.trim()) {
    parts.push("", "---", "", args.diagnosticsMarkdown.trim());
  }
  return parts.join("\n");
}

export function buildGithubIssueUrl(args: { kind: BugReportKind; title: string; body: string }): {
  url: string;
  bodyTruncated: boolean;
} {
  const label = args.kind === "bug" ? "bug" : "enhancement";
  const title = Array.from(args.title.trim()).slice(0, MAX_REPORT_TITLE_CHARS).join("");
  const makeUrl = (bodyText: string) => {
    const params = new URLSearchParams();
    if (title) params.set("title", title);
    if (bodyText) params.set("body", bodyText);
    params.set("labels", label);
    return `${BUG_REPORT_NEW_ISSUE_URL}?${params.toString()}`;
  };

  const fullUrl = makeUrl(args.body);
  if (fullUrl.length <= MAX_GITHUB_ISSUE_URL_CHARS) {
    return { url: fullUrl, bodyTruncated: false };
  }

  const notice =
    "\n\n---\n_This preview is incomplete. Replace it with the full report from 4C before submitting._";
  // Binary-search largest body prefix that fits within MAX_GITHUB_ISSUE_URL_CHARS.
  let lo = 0;
  const chars = Array.from(args.body.slice(0, MAX_GITHUB_ISSUE_URL_CHARS + 1));
  let hi = chars.length;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    const candidate = makeUrl(`${chars.slice(0, mid).join("")}${notice}`);
    if (candidate.length <= MAX_GITHUB_ISSUE_URL_CHARS) {
      lo = mid;
    } else {
      hi = mid - 1;
    }
  }
  const truncatedBody =
    lo > 0 ? `${chars.slice(0, lo).join("").trimEnd()}${notice}` : notice.trim();
  return { url: makeUrl(truncatedBody), bodyTruncated: true };
}
