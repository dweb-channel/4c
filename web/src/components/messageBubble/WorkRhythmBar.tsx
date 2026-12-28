import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";

import { useTurnDisclosure } from "../../stores/turnDisclosureStore";
import type { StreamingActivity } from "../../types";
import { classNames } from "../../utils/classNames";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";
import { WorkStepTimeline } from "./WorkStepTimeline";
import {
  buildSettledWorkTimelineSteps,
  buildWorkRhythm,
  buildWorkRhythmStageSummary,
  RHYTHM_LEVEL_HEIGHT_PX,
  type WorkTimelineTranslator,
} from "./workRhythmModel";

const HOVER_OPEN_DELAY_MS = 180;
const HOVER_CLOSE_DELAY_MS = 120;

function formatDurationSeconds(
  activities: readonly StreamingActivity[],
  messageTs?: string,
): string {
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
 * 4 级真实节拍条：
 * - 根据本轮真实步骤类型映射 2px / 5px / 9px / 13px 四级柱高（最多 24 根，失败步玫瑰红）；
 * - 桌面端鼠标悬停延迟 180ms 展示极简克制的阶段摘要浮层（不阻塞触摸点击）；
 * - 点击失败红柱或摘要中的失败提示可直接展开时间线并平滑滚动、短暂轻高亮定位该失败步；
 * - 展开后按真实时间序穿插展示思考行与工具行，并与 `InlineLiveTurn` 共享 `disclosureKey`。
 */
export const WorkRhythmBar = memo(function WorkRhythmBar({
  activities,
  thoughtText = "",
  disclosureKey = null,
  messageTs,
  fallbackDuration,
}: {
  activities: StreamingActivity[];
  thoughtText?: string;
  disclosureKey?: string | null;
  messageTs?: string;
  fallbackDuration?: string;
}) {
  const { t } = useTranslation("chat");
  const [expanded, setExpanded] = useTurnDisclosure(disclosureKey, false);
  const [hoverOpen, setHoverOpen] = useState(false);
  const [locateTarget, setLocateTarget] = useState<{ stepId: string; nonce: number } | null>(null);
  const openTimerRef = useRef<number | null>(null);
  const closeTimerRef = useRef<number | null>(null);

  const clearHoverTimers = useCallback(() => {
    if (openTimerRef.current !== null) {
      window.clearTimeout(openTimerRef.current);
      openTimerRef.current = null;
    }
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  useEffect(() => clearHoverTimers, [clearHoverTimers]);

  useEffect(() => {
    if (expanded) {
      clearHoverTimers();
      setHoverOpen(false);
    }
  }, [clearHoverTimers, expanded]);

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

  const trimmedThought = String(thoughtText || "").trim();
  const { steps, toolSteps, rawToolActivities } = useMemo(
    () =>
      buildSettledWorkTimelineSteps(activities, translator, {
        fallbackThoughtText: trimmedThought,
      }),
    [activities, translator, trimmedThought],
  );
  const beats = useMemo(
    () => buildWorkRhythm(activities, Boolean(trimmedThought)),
    [activities, trimmedThought],
  );
  const stageSummary = useMemo(() => buildWorkRhythmStageSummary(steps), [steps]);

  const locateStep = useCallback(
    (stepId: string | undefined) => {
      const targetId = String(stepId || "").trim() || stageSummary.firstFailedStep?.id;
      if (!targetId) return;
      clearHoverTimers();
      setHoverOpen(false);
      setExpanded(true);
      setLocateTarget((prev) => ({ stepId: targetId, nonce: (prev?.nonce ?? 0) + 1 }));
    },
    [clearHoverTimers, setExpanded, stageSummary.firstFailedStep?.id],
  );

  const handlePointerEnter = useCallback(
    (event: React.PointerEvent<HTMLElement>) => {
      if (event.pointerType !== "mouse" || expanded) return;
      clearHoverTimers();
      openTimerRef.current = window.setTimeout(() => {
        setHoverOpen(true);
      }, HOVER_OPEN_DELAY_MS);
    },
    [clearHoverTimers, expanded],
  );

  const handlePointerLeave = useCallback(
    (event: React.PointerEvent<HTMLElement>) => {
      if (event.pointerType !== "mouse") return;
      clearHoverTimers();
      closeTimerRef.current = window.setTimeout(() => {
        setHoverOpen(false);
      }, HOVER_CLOSE_DELAY_MS);
    },
    [clearHoverTimers],
  );

  if (steps.length === 0 && !trimmedThought) return null;

  const uniqueLabels: string[] = [];
  for (const step of toolSteps) {
    const label = step.status === "failed" ? step.verb : step.summaryLabel;
    if (label && !uniqueLabels.includes(label)) {
      uniqueLabels.push(label.length > 26 ? `${label.slice(0, 25)}…` : label);
    }
    if (uniqueLabels.length >= 3) break;
  }

  const duration =
    formatDurationSeconds(
      rawToolActivities.length > 0
        ? rawToolActivities
        : Array.isArray(activities)
          ? activities
          : [],
      messageTs,
    ) || String(fallbackDuration || "").trim();
  const durationLabel = duration
    ? t("workRhythm.elapsed", { duration, defaultValue: duration })
    : "";
  const summaryParts =
    uniqueLabels.length > 0
      ? [
          ...uniqueLabels,
          ...(toolSteps.length > uniqueLabels.length
            ? [`+${toolSteps.length - uniqueLabels.length}`]
            : []),
        ]
      : [t("workRhythm.thoughtSummary", { defaultValue: "Thought" })];
  if (durationLabel) summaryParts.push(durationLabel);
  const summaryLine = summaryParts.join(" · ");

  // 仅含纯思考且无工具步时，展开直接呈现限高滚动思考正文，省去二次点击并保持既有测试兼容。
  const isThoughtOnly = toolSteps.length === 0 && Boolean(trimmedThought);

  const stageCounts: string[] = [];
  if (stageSummary.reads > 0) {
    stageCounts.push(
      t("workRhythm.stageReads", {
        count: stageSummary.reads,
        defaultValue: `Read ${stageSummary.reads}`,
      }),
    );
  }
  if (stageSummary.edits > 0) {
    stageCounts.push(
      t("workRhythm.stageEdits", {
        count: stageSummary.edits,
        defaultValue: `Edit ${stageSummary.edits}`,
      }),
    );
  }
  if (stageSummary.commands > 0) {
    stageCounts.push(
      t("workRhythm.stageCommands", {
        count: stageSummary.commands,
        defaultValue: `Run ${stageSummary.commands}`,
      }),
    );
  }
  if (stageSummary.searches > 0) {
    stageCounts.push(
      t("workRhythm.stageSearches", {
        count: stageSummary.searches,
        defaultValue: `Search ${stageSummary.searches}`,
      }),
    );
  }
  if (stageSummary.otherTools > 0) {
    stageCounts.push(
      t("workRhythm.stageTools", {
        count: stageSummary.otherTools,
        defaultValue: `Tools ${stageSummary.otherTools}`,
      }),
    );
  }
  if (stageSummary.thoughts > 0) {
    stageCounts.push(
      t("workRhythm.stageThoughts", {
        count: stageSummary.thoughts,
        defaultValue: `Thought ${stageSummary.thoughts}`,
      }),
    );
  }

  const visibleEditedFiles = stageSummary.editedFiles.slice(0, 4);
  const extraEditedFiles = stageSummary.editedFiles.length - visibleEditedFiles.length;
  const hasPopoverContent =
    stageCounts.length > 0 ||
    visibleEditedFiles.length > 0 ||
    Boolean(stageSummary.firstFailedStep);

  return (
    <div
      className="relative mb-1.5"
      data-work-rhythm-bar
      onPointerEnter={handlePointerEnter}
      onPointerLeave={handlePointerLeave}
    >
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="group inline-flex min-h-6 max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[11.5px] leading-4 text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
      >
        <span
          aria-hidden="true"
          data-work-rhythm-beats
          className="inline-flex h-[14px] shrink-0 items-end gap-[2px] text-[var(--color-text-tertiary)] opacity-80 transition-opacity group-hover:opacity-100"
        >
          {beats.map((beat, index) => (
            <i
              key={index}
              data-rhythm-level={beat.level}
              data-rhythm-error={beat.failed ? "true" : undefined}
              data-rhythm-step-id={beat.stepId}
              onClick={
                beat.failed && beat.stepId
                  ? (event) => {
                      event.stopPropagation();
                      locateStep(beat.stepId);
                    }
                  : undefined
              }
              title={
                beat.failed
                  ? t("workRhythm.locateFailedStep", { defaultValue: "Jump to failed step" })
                  : undefined
              }
              className={classNames(
                "workbench-rhythm-beat",
                beat.failed && "workbench-rhythm-beat-error workbench-rhythm-beat-interactive",
              )}
              style={{ height: `${RHYTHM_LEVEL_HEIGHT_PX[beat.level]}px` }}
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

      {/* 桌面端悬停 180ms 极简阶段摘要浮层（触摸设备不触发，不阻塞点击） */}
      {hoverOpen && !expanded && hasPopoverContent ? (
        <div
          role="tooltip"
          data-work-rhythm-summary-card
          className="absolute left-0 top-full z-30 mt-1 w-max max-w-[min(320px,calc(100vw-3rem))] space-y-1 rounded-lg border border-black/[0.08] bg-[var(--color-bg-elevated)] px-2.5 py-2 text-[11.5px] leading-4 text-[var(--color-text-secondary)] shadow-[0_8px_24px_-6px_rgba(0,0,0,0.18)] backdrop-blur-md dark:border-white/[0.1] dark:shadow-[0_12px_32px_-8px_rgba(0,0,0,0.65)]"
        >
          {stageCounts.length > 0 ? (
            <div className="tabular-nums text-[var(--color-text-secondary)]">
              {stageCounts.join(" · ")}
            </div>
          ) : null}
          {visibleEditedFiles.length > 0 ? (
            <div
              data-work-rhythm-edited-files
              className="truncate font-mono text-[10.5px] text-[var(--color-text-tertiary)]"
            >
              {visibleEditedFiles.join(", ")}
              {extraEditedFiles > 0 ? ` +${extraEditedFiles}` : ""}
            </div>
          ) : null}
          {stageSummary.firstFailedStep ? (
            <button
              type="button"
              data-rhythm-locate-failed
              onClick={() => locateStep(stageSummary.firstFailedStep?.id)}
              className="flex w-full items-center justify-between gap-2 rounded bg-rose-500/[0.08] px-1.5 py-1 text-left text-[11px] font-medium text-rose-600 transition-colors hover:bg-rose-500/[0.14] dark:bg-rose-400/[0.1] dark:text-rose-400 dark:hover:bg-rose-400/[0.18]"
            >
              <span className="min-w-0 truncate">{stageSummary.firstFailedStep.label}</span>
              <span className="shrink-0 text-[10.5px] opacity-85">
                {t("workRhythm.locateAction", { defaultValue: "Locate" })} →
              </span>
            </button>
          ) : null}
        </div>
      ) : null}

      <SmoothDisclosure open={expanded}>
        <div className="mt-1 ml-0.5 space-y-2 text-[11.5px] text-[var(--color-text-secondary)]">
          {isThoughtOnly ? (
            <div
              data-work-rhythm-thought
              className="ml-1 max-h-60 overflow-y-auto border-l border-[var(--color-border-primary)] pl-2.5 pr-1 whitespace-pre-wrap break-words leading-5 text-[var(--color-text-tertiary)]"
            >
              {trimmedThought}
            </div>
          ) : (
            <WorkStepTimeline
              steps={steps}
              disclosurePrefix={disclosureKey}
              highlightedStepId={locateTarget?.stepId ?? null}
              highlightNonce={locateTarget?.nonce ?? 0}
            />
          )}
        </div>
      </SmoothDisclosure>
    </div>
  );
});
