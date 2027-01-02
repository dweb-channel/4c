import type { BugReportPrefill } from "../../stores/useModalStore";
import type { SSEErrorDetail } from "../../stores/useUIStore";

export type BugReportPrefillInput = Omit<BugReportPrefill, "nonce">;

const ALLOWED_TOOL_KINDS = new Set([
  "command",
  "tool",
  "mcp",
  "file",
  "search",
  "browser",
  "network",
  "thought",
  "plan",
]);

function sanitizeToken(raw: string | null | undefined, maxLen = 32): string {
  const clean = String(raw || "")
    .trim()
    .replace(/[^A-Za-z0-9._-]/g, "");
  return clean.slice(0, maxLen);
}

/**
 * Builds a strictly redacted bug-report prefill from a live turn that ended in
 * error or crossed its quiet/stuck threshold. Never includes commands, paths,
 * prompts, actor names, or message content.
 */
export function buildStuckTurnBugReportPrefill(args: {
  runtime?: string | null;
  mode: "structured" | "pty";
  phase: string;
  waitingOnTimer?: boolean;
  waitingOnTool?: boolean;
  toolKind?: string | null;
  quietMinutes?: number | null;
}): BugReportPrefillInput {
  const runtime = sanitizeToken(args.runtime) || "unknown";
  const phase = sanitizeToken(args.phase) || "working";
  const rawKind = sanitizeToken(args.toolKind).toLowerCase();
  const toolKind = ALLOWED_TOOL_KINDS.has(rawKind) ? rawKind : "";
  const isError = phase === "error";

  const title = isError
    ? `Agent turn failed with error (${runtime})`
    : args.waitingOnTool
      ? `Agent turn appears stuck waiting on background tool (${runtime})`
      : `Agent turn appears stuck (${runtime})`;

  const lines: string[] = [
    "Observed from the live turn indicator:",
    `- Runtime: ${runtime} (${args.mode})`,
    `- Turn phase: ${phase}`,
  ];
  if (args.waitingOnTimer) {
    lines.push("- Active wait: scheduled timer");
  } else if (args.waitingOnTool) {
    lines.push(`- Active wait: background tool${toolKind ? ` (${toolKind})` : ""}`);
  }
  if (
    typeof args.quietMinutes === "number" &&
    Number.isFinite(args.quietMinutes) &&
    args.quietMinutes > 0
  ) {
    lines.push(`- Quiet duration: ~${Math.floor(args.quietMinutes)} min`);
  }
  lines.push("", "Steps to reproduce / extra context:", "- ");

  return { kind: "bug", title, description: lines.join("\n") };
}

/**
 * Builds a strictly redacted bug-report prefill from an SSE disconnection badge.
 * Uses only the structured cause enum (`socket` | `channel`), never URLs or raw errors.
 */
export function buildSseDisconnectBugReportPrefill(
  sseError?: SSEErrorDetail | null,
): BugReportPrefillInput {
  const cause =
    sseError?.cause === "channel"
      ? "subscription closed on active socket (channel)"
      : sseError?.cause === "socket"
        ? "realtime socket unreachable (socket)"
        : "disconnected";

  return {
    kind: "bug",
    title: "Web realtime event stream disconnected",
    description: [
      "Observed from the Web header connection indicator:",
      `- Stream state: disconnected (${cause})`,
      "",
      "Steps to reproduce / extra context:",
      "- ",
    ].join("\n"),
  };
}
