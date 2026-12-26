import { memo } from "react";
import { Check, ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { StreamingActivity } from "../../types";
import { useTurnDisclosure } from "../../stores/turnDisclosureStore";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";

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

function isPureThinkingItem(item: StreamingActivity): boolean {
  const kind = String(item.kind || "")
    .trim()
    .toLowerCase();
  const rawType = String(item.raw_item_type || "")
    .trim()
    .toLowerCase();
  const hasToolTarget = Boolean(
    String(item.tool_name || "").trim() ||
    String(item.command || "").trim() ||
    (Array.isArray(item.file_paths) && item.file_paths.length > 0),
  );
  if (hasToolTarget) return false;
  return kind === "thinking" || rawType === "reasoning";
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

function formatToolTarget(item: StreamingActivity): string {
  if (item.command) return String(item.command).replace(/\s+/g, " ").trim();
  if (Array.isArray(item.file_paths) && item.file_paths.length > 0) {
    return item.file_paths.slice(0, 3).join(", ");
  }
  if (item.query) return String(item.query).replace(/\s+/g, " ").trim();
  return "";
}

/**
 * 2px 单色节奏条：将本轮收口后的思考摘要与工具步骤折叠为一行静默入口，
 * 与 `InlineLiveTurn` 共享 `disclosureKey`（实时态点开则落盘后延续展开），
 * 展开区使用纯 CSS 高度平滑过渡且思考正文限高独立滚动。
 */
export const WorkRhythmBar = memo(function WorkRhythmBar({
  activities,
  thoughtText = "",
  disclosureKey = null,
  messageTs,
}: {
  activities: StreamingActivity[];
  thoughtText?: string;
  disclosureKey?: string | null;
  messageTs?: string;
}) {
  const { t } = useTranslation("chat");
  const [expanded, setExpanded] = useTurnDisclosure(disclosureKey, false);
  const resolveToolLabel = (key: string, fallback: string) =>
    t(`workRhythm.tools.${key}`, { defaultValue: fallback });
  const formatFailed = (label: string) =>
    t("workRhythm.failedPrefix", { label, defaultValue: `Failed: ${label}` });
  const trimmedThought = String(thoughtText || "").trim();

  const rawItems = Array.isArray(activities)
    ? activities.filter(
        (item) =>
          item &&
          item.kind !== "plan" &&
          item.kind !== "queued" &&
          !isPureThinkingItem(item) &&
          !isInternalReplyTool(item) &&
          cleanStep(item.summary || item.tool_name, resolveToolLabel).label,
      )
    : [];

  if (rawItems.length === 0 && !trimmedThought) return null;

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
  const duration = formatDurationSeconds(
    rawItems.length > 0 ? rawItems : Array.isArray(activities) ? activities : [],
    messageTs,
  );
  const durationLabel = duration
    ? t("workRhythm.elapsed", { duration, defaultValue: duration })
    : "";
  const summaryParts =
    uniqueLabels.length > 0
      ? [
          ...uniqueLabels,
          ...(items.length > uniqueLabels.length ? [`+${items.length - uniqueLabels.length}`] : []),
        ]
      : [t("workRhythm.thoughtSummary", { defaultValue: "Thought" })];
  if (durationLabel) summaryParts.push(durationLabel);
  const summaryLine = summaryParts.join(" · ");

  // 6 micro 2px vertical rhythm bars aligned identically with InlineLiveTurn.
  const barHeights = [5, 9, 12, 8, 10, 5];

  return (
    <div className="mb-1.5" data-work-rhythm-bar>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="group inline-flex min-h-6 max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[11.5px] leading-4 text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
      >
        <span
          aria-hidden="true"
          className="inline-flex h-3 shrink-0 items-center gap-[2px] text-[var(--color-text-tertiary)] opacity-80 group-hover:opacity-100"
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

      <SmoothDisclosure open={expanded}>
        <div className="mt-1 ml-1 space-y-2 border-l border-[var(--color-border-primary)] pl-2.5 text-[11.5px] text-[var(--color-text-secondary)]">
          {trimmedThought ? (
            <div
              data-work-rhythm-thought
              className="max-h-60 overflow-y-auto pr-1 whitespace-pre-wrap break-words leading-5 text-[var(--color-text-tertiary)]"
            >
              {trimmedThought}
            </div>
          ) : null}
          {items.length > 0 ? (
            <ul className="space-y-1">
              {items.map(({ item, label, failed }) => {
                const target = formatToolTarget(item);
                return (
                  <li key={item.id} className="flex min-w-0 items-start gap-1.5 leading-5">
                    <span
                      aria-hidden="true"
                      className="mt-1 flex h-3 w-3 shrink-0 items-center justify-center text-[var(--color-text-tertiary)] opacity-75"
                    >
                      <Check className="h-2.5 w-2.5" strokeWidth={2.2} />
                    </span>
                    <span className="min-w-0 flex-1 break-words">
                      <span
                        className={
                          failed
                            ? "text-amber-700 dark:text-amber-300"
                            : "text-[var(--color-text-tertiary)]"
                        }
                      >
                        {failed ? formatFailed(label) : label}
                      </span>
                      {target ? (
                        <span className="ml-1.5 font-mono text-[11px] break-all text-[var(--color-text-secondary)]">
                          {target}
                        </span>
                      ) : null}
                    </span>
                  </li>
                );
              })}
            </ul>
          ) : null}
        </div>
      </SmoothDisclosure>
    </div>
  );
});
