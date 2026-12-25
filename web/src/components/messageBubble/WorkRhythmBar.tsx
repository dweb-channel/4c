import { memo, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { StreamingActivity } from "../../types";

const DEFAULT_CCCC_TOOL_LABELS: Record<string, string> = {
  actor: "Inspect members",
  actor_notes: "Member notes",
  agent_state: "Update state",
  backlog: "Update backlog",
  capability_search: "Search skills",
  capability_use: "Load skill",
  connect: "Cross-group link",
  context_get: "Read context",
  coordination: "Sync coordination",
  debug: "Diagnostics",
  file: "Read file",
  file_send: "Send attachment",
  group: "Group info",
  help: "Protocol help",
  message_deliver: "Deliver message",
  message_history: "Message history",
  presentation: "Update board",
  repo: "Repository",
  runtime_list: "Detect runtimes",
  task: "Update tasks",
  terminal: "Inspect terminal",
  tracker: "Track status",
};

function cleanStep(
  value: string | undefined,
  resolveToolLabel?: (key: string, fallback: string) => string,
): { label: string; failed: boolean } {
  const raw = String(value || "")
    .replace(/\s+/g, " ")
    .trim();
  if (!raw) return { label: "", failed: false };
  const failedMatch = /^failed:\s*(.+)$/i.exec(raw);
  const failed = Boolean(failedMatch);
  let body = (failedMatch ? failedMatch[1] : raw).trim();
  body = body.replace(/^run\s+/i, "").trim();

  const ccccMatch = /^(?:mcp__?cccc__?)?cccc_([a-z0-9_]+)$/i.exec(body);
  if (ccccMatch) {
    const key = ccccMatch[1].toLowerCase();
    const fallback = DEFAULT_CCCC_TOOL_LABELS[key] || key.replace(/_/g, " ");
    return { label: resolveToolLabel ? resolveToolLabel(key, fallback) : fallback, failed };
  }
  const genericMcp = /^mcp__?([a-z0-9_-]+)__([a-z0-9_-]+)$/i.exec(body);
  if (genericMcp) {
    return { label: `${genericMcp[1]}:${genericMcp[2]}`, failed };
  }
  return { label: body, failed };
}

function isInternalReplyTool(item: StreamingActivity): boolean {
  const raw = `${item.tool_name || ""} ${item.summary || ""}`.toLowerCase();
  return /cccc_message_(?:reply|send)|cccc_inbox_read|cccc_bootstrap/.test(raw);
}

function formatDurationSeconds(activities: StreamingActivity[], messageTs?: string): string {
  const times = activities
    .map((item) => Date.parse(String(item.ts || "")))
    .filter((ms) => Number.isFinite(ms));
  const endMs = messageTs && Number.isFinite(Date.parse(messageTs)) ? Date.parse(messageTs) : null;
  if (times.length === 0) return "";
  const minMs = Math.min(...times);
  const maxMs = Math.max(...times, ...(endMs !== null ? [endMs] : []));
  const sec = Math.max(1, Math.round((maxMs - minMs) / 1000));
  if (sec < 60) return `${sec}s`;
  return `${Math.floor(sec / 60)}m ${sec % 60}s`;
}

/**
 * 2px monochrome "work rhythm bar" (inspired by Cindy & visual baseline v2):
 * folds completed background steps of an AI turn into one quiet horizontal rhythm strip
 * with 6 micro vertical bars, concise step labels, and elapsed time.
 */
export const WorkRhythmBar = memo(function WorkRhythmBar({
  activities,
  messageTs,
}: {
  activities: StreamingActivity[];
  messageTs?: string;
}) {
  const { t } = useTranslation("chat");
  const [expanded, setExpanded] = useState(false);
  const resolveToolLabel = (key: string, fallback: string) =>
    t(`workRhythm.tools.${key}`, { defaultValue: fallback });
  const formatFailed = (label: string) =>
    t("workRhythm.failedPrefix", { label, defaultValue: `Failed: ${label}` });
  const rawItems = Array.isArray(activities)
    ? activities.filter(
        (item) =>
          item &&
          item.kind !== "plan" &&
          !isInternalReplyTool(item) &&
          cleanStep(item.summary || item.tool_name, resolveToolLabel).label,
      )
    : [];
  if (rawItems.length === 0) return null;

  const succeededLabels = new Set<string>();
  const parsedItems = rawItems.map((item) => {
    const parsed = cleanStep(item.summary || item.tool_name, resolveToolLabel);
    if (!parsed.failed) succeededLabels.add(parsed.label);
    return { item, ...parsed };
  });
  // Drop transient failed retries when the same tool subsequently succeeded in the turn.
  const items = parsedItems.filter((entry) => !(entry.failed && succeededLabels.has(entry.label)));

  const uniqueLabels: string[] = [];
  for (const entry of items) {
    const display = entry.failed ? formatFailed(entry.label) : entry.label;
    if (display && !uniqueLabels.includes(display)) {
      uniqueLabels.push(display.length > 26 ? `${display.slice(0, 25)}…` : display);
    }
    if (uniqueLabels.length >= 3) break;
  }
  const duration = formatDurationSeconds(rawItems, messageTs);
  const durationLabel = duration
    ? t("workRhythm.elapsed", { duration, defaultValue: duration })
    : "";
  const summaryLine = [
    ...uniqueLabels,
    ...(items.length > uniqueLabels.length ? [`+${items.length - uniqueLabels.length}`] : []),
    ...(durationLabel ? [durationLabel] : []),
  ].join(" · ");

  // 6 micro 2px vertical rhythm bars whose heights reflect step density.
  const barHeights = [5, 9, 6, 11, 8, 5];

  return (
    <div className="mb-1.5" data-work-rhythm-bar>
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        className="group inline-flex max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[11.5px] text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
      >
        <span
          aria-hidden="true"
          className="inline-flex h-3 shrink-0 items-end gap-[2px] text-[var(--color-text-tertiary)] opacity-80 group-hover:opacity-100"
        >
          {barHeights.map((h, index) => (
            <i
              key={index}
              className="block w-[2px] rounded-full bg-current"
              style={{ height: `${h}px` }}
            />
          ))}
        </span>
        <span className="min-w-0 truncate tabular-nums">{summaryLine}</span>
        {expanded ? (
          <ChevronDown className="h-3 w-3 shrink-0 opacity-70" />
        ) : (
          <ChevronRight className="h-3 w-3 shrink-0 opacity-60 transition-opacity group-hover:opacity-90" />
        )}
      </button>

      {expanded && (
        <ul className="mt-1 ml-1 space-y-1 border-l border-[var(--color-border-primary)] pl-2.5 text-[11.5px] text-[var(--color-text-secondary)]">
          {items.map(({ item, label, failed }) => (
            <li key={item.id} className="leading-5">
              <span>{failed ? formatFailed(label) : label}</span>
              {item.command && (
                <span className="ml-1.5 font-mono text-[11px] text-[var(--color-text-tertiary)]">
                  {String(item.command).replace(/\s+/g, " ").trim()}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
});
