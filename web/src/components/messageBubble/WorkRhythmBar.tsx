import { memo, useMemo } from "react";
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
  RHYTHM_LEVEL_HEIGHT_PX,
  type WorkTimelineTranslator,
} from "./workRhythmModel";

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
 * - 与 `InlineLiveTurn` 共享 `disclosureKey`（实时态点开则落盘后延续展开）；
 * - 展开后复用统一的 `WorkStepTimeline`（1px 细竖轨 + 单步详情下钻）与限高滚动思考区。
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
  const { steps, rawToolActivities } = useMemo(
    () => buildSettledWorkTimelineSteps(activities, translator),
    [activities, translator],
  );
  const beats = useMemo(
    () => buildWorkRhythm(activities, Boolean(trimmedThought)),
    [activities, trimmedThought],
  );

  if (steps.length === 0 && !trimmedThought) return null;

  const uniqueLabels: string[] = [];
  for (const step of steps) {
    const label = step.status === "failed" ? step.verb : step.summaryLabel;
    if (label && !uniqueLabels.includes(label)) {
      uniqueLabels.push(label.length > 26 ? `${label.slice(0, 25)}…` : label);
    }
    if (uniqueLabels.length >= 3) break;
  }

  const duration = formatDurationSeconds(
    rawToolActivities.length > 0 ? rawToolActivities : Array.isArray(activities) ? activities : [],
    messageTs,
  );
  const durationLabel = duration
    ? t("workRhythm.elapsed", { duration, defaultValue: duration })
    : "";
  const summaryParts =
    uniqueLabels.length > 0
      ? [
          ...uniqueLabels,
          ...(steps.length > uniqueLabels.length ? [`+${steps.length - uniqueLabels.length}`] : []),
        ]
      : [t("workRhythm.thoughtSummary", { defaultValue: "Thought" })];
  if (durationLabel) summaryParts.push(durationLabel);
  const summaryLine = summaryParts.join(" · ");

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
          data-work-rhythm-beats
          className="inline-flex h-[14px] shrink-0 items-end gap-[2px] text-[var(--color-text-tertiary)] opacity-80 transition-opacity group-hover:opacity-100"
        >
          {beats.map((beat, index) => (
            <i
              key={index}
              data-rhythm-level={beat.level}
              data-rhythm-error={beat.failed ? "true" : undefined}
              className={classNames(
                "workbench-rhythm-beat",
                beat.failed && "workbench-rhythm-beat-error",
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

      <SmoothDisclosure open={expanded}>
        <div className="mt-1 ml-0.5 space-y-2 text-[11.5px] text-[var(--color-text-secondary)]">
          {trimmedThought ? (
            <div
              data-work-rhythm-thought
              className="ml-1 max-h-60 overflow-y-auto border-l border-[var(--color-border-primary)] pl-2.5 pr-1 whitespace-pre-wrap break-words leading-5 text-[var(--color-text-tertiary)]"
            >
              {trimmedThought}
            </div>
          ) : null}
          {steps.length > 0 ? <WorkStepTimeline steps={steps} /> : null}
        </div>
      </SmoothDisclosure>
    </div>
  );
});
