import { memo, useMemo, useState } from "react";
import { Check, Circle, ListChecks } from "lucide-react";
import { useTranslation } from "react-i18next";

import { LiveElapsedTimer } from "../../components/LiveElapsedTimer";
import { StreamingMarkdownBody } from "../../components/messageBubble/StreamingMarkdownBody";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { WorkStepTimeline } from "../../components/messageBubble/WorkStepTimeline";
import {
  buildWorkTimelineStepFromActivity,
  collapseRepeatedReadSteps,
  suppressRecoveredTransientFailures,
  type WorkTimelineStep,
  type WorkTimelineTranslator,
} from "../../components/messageBubble/workRhythmModel";
import type { ChetLiveActivity, ChetLivePlanEntry, ChetLiveTurn } from "../../services/api/chet";
import type { StreamingActivity } from "../../types";
import { classNames } from "../../utils/classNames";
import { ActorAvatar } from "../../components/ActorAvatar";
import { ChetHead } from "./ChetHead";
import { resolveChetAvatarBehavior } from "./chetAvatarBehavior";
import { useChetAssistantAvatar, useChetName } from "./chetScope";
import type { ChetRequestState } from "./chetTimeline";

const RHYTHM_BAR_HEIGHTS = [5, 9, 12, 8, 10, 5];
const LIVE_TIMELINE_PREVIEW_LIMIT = 4;
const COMPACT_PLAN_STEP_LIMIT = 4;

function formatElapsedMs(startMs: number | null, nowMs: number): string {
  if (startMs === null || !Number.isFinite(startMs)) return "";
  const elapsedSec = Math.max(0, Math.floor((nowMs - startMs) / 1000));
  if (elapsedSec < 60) return `${elapsedSec}s`;
  const mins = Math.floor(elapsedSec / 60);
  const secs = elapsedSec % 60;
  return `${mins}m ${secs}s`;
}

function isRunningActivityStatus(status: string): boolean {
  const normalized = String(status || "")
    .trim()
    .toLowerCase();
  return normalized === "started" || normalized === "running" || normalized === "updated";
}

function toStreamingActivity(activity: ChetLiveActivity): StreamingActivity {
  return {
    id: activity.activity_id,
    kind: activity.kind,
    status: activity.status,
    summary: activity.summary,
    tool_name: activity.tool_name,
    raw_item_type: activity.raw_item_type,
    command: activity.command,
    detail: activity.detail,
    ts: activity.ts,
    file_paths: activity.file_paths,
    query: activity.query,
    output_preview: activity.output_preview,
    diff_added: activity.diff_added,
    diff_removed: activity.diff_removed,
  };
}

function extractLatestPlanEntries(activities: readonly ChetLiveActivity[]): ChetLivePlanEntry[] {
  for (let i = activities.length - 1; i >= 0; i -= 1) {
    const item = activities[i];
    if (item.kind === "plan" && item.plan_entries && item.plan_entries.length > 0) {
      return item.plan_entries;
    }
  }
  return [];
}

/**
 * Chet 活跃回合的实时律动行与思考/工具/计划/流式正文展示块。
 * - 当 `live` 为空或旧后端不支持时，呈现极简律动状态行（与原 `StateLine` 一致）；
 * - 当 `live` 到达时原地升级，复用工作组 `WorkStepTimeline` + `StreamingMarkdownBody`；
 * - 模型未输出思考内容时不留空「思考」条，仅展示工具步骤与流式正文；
 * - 与落盘 `ChetBlock` 保持完全同几何 `.lcd-row`，回合完成切换正式回复时 0px 跳动。
 */
export const ChetLiveTurnBlock = memo(function ChetLiveTurnBlock({
  live = null,
  state,
  dot,
  fallbackLabel,
  createdAt,
  isDark,
  resultIds,
}: {
  live?: ChetLiveTurn | null;
  state: ChetRequestState;
  dot: string;
  fallbackLabel: string;
  createdAt: string;
  isDark: boolean;
  resultIds?: string;
}) {
  const { t } = useTranslation("chat");
  const chetName = useChetName();
  const assistantAvatar = useChetAssistantAvatar();
  const [planExpanded, setPlanExpanded] = useState(false);
  const startedAtMs = useMemo(() => {
    const parsed = Date.parse(String(createdAt || ""));
    return Number.isFinite(parsed) ? parsed : null;
  }, [createdAt]);

  const translator = useMemo<WorkTimelineTranslator>(
    () => ({
      toolLabel: (key, fallback) => t(`workRhythm.tools.${key}`, { defaultValue: fallback }),
      verbLabel: (verbKey, fallback) =>
        t(`workRhythm.verbs.${verbKey}`, { defaultValue: fallback }),
      failedLabel: (label) =>
        t("workRhythm.failedPrefix", { label, defaultValue: `Failed: ${label}` }),
    }),
    [t],
  );

  const trimmedThinking = live?.thinking.trim() ?? "";
  const trimmedText = live?.text.trim() ?? "";
  const planEntries = useMemo(
    () => (live ? extractLatestPlanEntries(live.activities) : []),
    [live],
  );

  const { timelineSteps, activeToolStep } = useMemo(() => {
    if (!live) return { timelineSteps: [] as WorkTimelineStep[], activeToolStep: null };
    // 实时流式输出期间不展示思考流步骤，仅呈现工具调用步骤与流式正文。
    const rawToolActivities = live.activities.filter(
      (item) => item.kind !== "plan" && item.kind !== "thinking",
    );
    let runningStep: WorkTimelineStep | null = null;
    const mappedTools = rawToolActivities.map((item) => {
      const running = isRunningActivityStatus(item.status);
      const step = buildWorkTimelineStepFromActivity(toStreamingActivity(item), translator, {
        isLive: running,
      });
      if (running) runningStep = step;
      return step;
    });

    return {
      timelineSteps: collapseRepeatedReadSteps(suppressRecoveredTransientFailures(mappedTools)),
      activeToolStep: runningStep as WorkTimelineStep | null,
    };
  }, [live, translator]);

  const activePlanEntry = useMemo(
    () => planEntries.find((entry) => entry.status === "in_progress") ?? null,
    [planEntries],
  );

  const headline = useMemo(() => {
    if (activeToolStep) {
      return activeToolStep.target
        ? `${activeToolStep.verb} ${activeToolStep.target}`
        : activeToolStep.verb;
    }
    if (activePlanEntry) return activePlanEntry.content;
    if (trimmedText) {
      return t("inlineLive.responding", { defaultValue: "Responding" });
    }
    if (trimmedThinking) {
      return t("inlineLive.statusThinking", { defaultValue: "Thinking" });
    }
    return fallbackLabel;
  }, [activePlanEntry, activeToolStep, fallbackLabel, t, trimmedText, trimmedThinking]);

  const completedPlanCount = useMemo(
    () => planEntries.filter((entry) => entry.status === "completed").length,
    [planEntries],
  );
  const canCompactPlan = planEntries.length > COMPACT_PLAN_STEP_LIMIT;
  const visiblePlanEntries = useMemo(() => {
    if (!canCompactPlan || planExpanded) return planEntries;
    const activeIdx = planEntries.findIndex((entry) => entry.status === "in_progress");
    const pivot = activeIdx >= 0 ? activeIdx : Math.max(0, completedPlanCount - 1);
    const start = Math.max(0, Math.min(pivot - 1, planEntries.length - 3));
    return planEntries.slice(start, start + 3);
  }, [canCompactPlan, completedPlanCount, planEntries, planExpanded]);

  const isWorkingMotion = state === "working" || state === "preparing";
  const isWaitingAttention = state === "waiting";
  const hasStreamBody = timelineSteps.length > 0 || planEntries.length > 0 || Boolean(trimmedText);
  const avatarBehavior = resolveChetAvatarBehavior({
    waiting: isWaitingAttention,
    speakingText: Boolean(trimmedText) && !activeToolStep,
    thinking:
      state === "preparing" || (Boolean(trimmedThinking) && !activeToolStep && !trimmedText),
    working: isWorkingMotion || state === "queued" || state === "sending",
  });

  return (
    <div
      className="message-row lcd-row group [contain:layout_style]"
      role="status"
      data-lcd-row
      data-inline-live-actor="chet"
      data-chet-live-turn={live?.turn_id}
      data-chet-side="from-chet"
      data-chet-queued-indicator={state === "queued" ? "true" : undefined}
      data-chet-viewable={resultIds ? "true" : undefined}
      data-chet-result-ids={resultIds}
    >
      <div className="lcd-row-head">
        <span className="lcd-row-who">
          {assistantAvatar ? (
            <ActorAvatar
              avatarUrl={assistantAvatar.avatarUrl}
              avatarBadge={assistantAvatar.avatarBadge}
              chetId={assistantAvatar.chetId}
              chetWorking={avatarBehavior.working}
              chetState={avatarBehavior.state}
              runtime={assistantAvatar.runtime}
              title={assistantAvatar.title || chetName}
              isDark={isDark}
              sizeClassName="h-5 w-5"
              textClassName="text-[0.6875rem]"
              className="lcd-tile"
            />
          ) : (
            <span
              aria-hidden="true"
              className="lcd-tile inline-flex h-5 w-5 shrink-0 items-center justify-center overflow-visible"
            >
              <ChetHead
                size={24}
                state={avatarBehavior.state}
                working={avatarBehavior.working}
                className="h-full w-full"
              />
            </span>
          )}
          <span className="lcd-row-name">{chetName}</span>
        </span>
      </div>

      <div className="lcd-row-body">
        <div className="lcd-row-content">
          <div className={hasStreamBody ? "mb-1.5" : undefined} data-inline-live-rhythm>
            <div className="inline-flex min-h-6 max-w-full items-center gap-2 py-0.5 text-[12px] leading-4">
              <span
                aria-hidden="true"
                data-status-dot={dot}
                data-status-motion={isWorkingMotion ? "working" : undefined}
                className={classNames(
                  "inline-flex h-3 shrink-0 items-center gap-[2px]",
                  isWaitingAttention
                    ? "workbench-rhythm-live text-amber-600/85 dark:text-amber-400/85"
                    : "workbench-rhythm-bars workbench-rhythm-live",
                )}
              >
                {RHYTHM_BAR_HEIGHTS.map((h, index) => (
                  <i
                    key={index}
                    className="block w-[2px] rounded-full bg-current"
                    style={{ height: `${h}px` }}
                  />
                ))}
              </span>
              <span
                className={classNames(
                  "min-w-0 truncate",
                  isWaitingAttention
                    ? "font-medium text-amber-700 dark:text-amber-300"
                    : "workbench-live-shimmer font-medium",
                )}
              >
                {headline}
              </span>
              <LiveElapsedTimer
                startedAtMs={startedAtMs}
                format={formatElapsedMs}
                showDot
                dataElapsed
                className="inline-flex shrink-0 items-center gap-1.5 text-[11.5px] tabular-nums text-[var(--color-text-tertiary)]"
              />
            </div>
          </div>

          <SmoothDisclosure
            open={timelineSteps.length > 0 && Boolean(live)}
            className={classNames(
              "duration-[200ms]",
              timelineSteps.length > 0 && Boolean(live) ? "mb-2" : "mb-0",
            )}
          >
            {timelineSteps.length > 0 && live ? (
              <div data-chet-live-steps>
                <WorkStepTimeline
                  steps={timelineSteps}
                  previewLimit={LIVE_TIMELINE_PREVIEW_LIMIT}
                  disclosurePrefix={`chet:${live.turn_id}`}
                  live
                />
              </div>
            ) : null}
          </SmoothDisclosure>

          {planEntries.length > 0 ? (
            <div
              className="mb-2 ml-1 border-l-[1.5px] border-[var(--color-border-secondary)] pl-2.5 text-xs"
              data-chet-live-plan
            >
              <div className="mb-1 flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--color-text-secondary)]">
                <ListChecks className="h-3.5 w-3.5 shrink-0 text-[var(--color-text-tertiary)]" />
                <span className="tabular-nums">
                  {t("inlineLive.planProgress", {
                    done: completedPlanCount,
                    total: planEntries.length,
                    defaultValue: `Plan · ${completedPlanCount}/${planEntries.length}`,
                  })}
                </span>
                {canCompactPlan ? (
                  <button
                    type="button"
                    onClick={() => setPlanExpanded((prev) => !prev)}
                    className="ml-1 text-[11px] font-normal text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
                  >
                    {planExpanded
                      ? t("inlineLive.collapseSteps", { defaultValue: "Collapse" })
                      : t("inlineLive.showAllSteps", {
                          count: planEntries.length,
                          defaultValue: `Show all (${planEntries.length})`,
                        })}
                  </button>
                ) : null}
              </div>
              <ul className="space-y-1">
                {visiblePlanEntries.map((entry, idx) => (
                  <li
                    key={`${idx}:${entry.content}`}
                    className="flex items-start gap-2 leading-5"
                    data-inline-plan-status={entry.status}
                  >
                    <span className="mt-1 flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                      {entry.status === "completed" ? (
                        <Check
                          className="h-3 w-3 text-[var(--color-text-primary)]"
                          strokeWidth={2.2}
                        />
                      ) : entry.status === "in_progress" ? (
                        <span className="inline-block h-2 w-2 rounded-full bg-[var(--color-text-primary)]" />
                      ) : (
                        <Circle className="h-2.5 w-2.5 text-[var(--color-text-tertiary)] opacity-60" />
                      )}
                    </span>
                    <span
                      className={classNames(
                        "min-w-0 flex-1 break-words",
                        entry.status === "completed"
                          ? "text-[var(--color-text-tertiary)] line-through decoration-[var(--color-border-primary)]"
                          : entry.status === "in_progress"
                            ? "font-medium text-[var(--color-text-primary)]"
                            : "text-[var(--color-text-secondary)]",
                      )}
                    >
                      {entry.content}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}

          {trimmedText && live ? (
            <div data-chet-live-text>
              <StreamingMarkdownBody content={live.text} isDark={isDark} />
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
});
