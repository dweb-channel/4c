import { memo, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";

import { classNames } from "../../utils/classNames";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";
import type { WorkTimelineStep } from "./workRhythmModel";

type WorkStepTimelineProps = {
  steps: readonly WorkTimelineStep[];
  /**
   * 实时预览上限（例如 4）：超过该数量时，仅默认直出末尾 N 步，
   * 上方提供一行轻盈入口通过 SmoothDisclosure 平滑展开历史步。
   * 设为 0 或不传则全量展示（用于落盘后的 WorkRhythmBar 抽屉）。
   */
  previewLimit?: number;
  className?: string;
};

function hasStepDetails(step: WorkTimelineStep): boolean {
  return Boolean(step.inputDetail || step.outputPreview);
}

const WorkStepRow = memo(function WorkStepRow({
  step,
  isLast,
}: {
  step: WorkTimelineStep;
  isLast: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  const expandable = hasStepDetails(step);
  const isRunning = step.status === "running";
  const isFailed = step.status === "failed";
  const showDiff = typeof step.diffAdded === "number" || typeof step.diffRemoved === "number";

  const labelContent = (
    <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-1.5 gap-y-0.5 leading-5">
      <span
        className={classNames(
          "min-w-0 break-words",
          isFailed
            ? "font-medium text-rose-600 dark:text-rose-400"
            : isRunning
              ? "workbench-step-sheen font-medium"
              : "text-[var(--color-text-secondary)]",
        )}
      >
        {step.verb}
      </span>
      {step.target ? (
        <span
          className={classNames(
            "min-w-0 max-w-full font-mono text-[11px] break-all",
            isRunning ? "workbench-step-sheen-muted" : "text-[var(--color-text-tertiary)]",
          )}
        >
          {step.target}
        </span>
      ) : null}
      {showDiff ? (
        <span
          className="inline-flex shrink-0 items-center gap-1 font-mono text-[11px] tabular-nums"
          data-work-step-diff
        >
          {typeof step.diffAdded === "number" && step.diffAdded > 0 ? (
            <span className="text-emerald-600 dark:text-emerald-400">+{step.diffAdded}</span>
          ) : null}
          {typeof step.diffRemoved === "number" && step.diffRemoved > 0 ? (
            <span className="text-rose-600 dark:text-rose-400">-{step.diffRemoved}</span>
          ) : null}
        </span>
      ) : null}
    </span>
  );

  return (
    <li
      className={classNames("workbench-work-step", isLast && "workbench-work-step-last")}
      data-work-step={step.id}
      data-work-step-status={step.status}
      data-work-step-kind={step.kind}
    >
      <span
        aria-hidden="true"
        className={classNames(
          "workbench-work-step-dot",
          isFailed
            ? "workbench-work-step-dot-failed"
            : isRunning
              ? "workbench-work-step-dot-running"
              : "workbench-work-step-dot-done",
        )}
      />

      <div className="min-w-0 flex-1">
        {expandable ? (
          <button
            type="button"
            aria-expanded={expanded}
            onClick={() => setExpanded((prev) => !prev)}
            data-work-step-toggle
            className="group/step flex w-full min-w-0 items-start gap-1.5 rounded py-0.5 text-left text-[12px] transition-colors hover:text-[var(--color-text-primary)]"
          >
            {labelContent}
            <span
              aria-hidden="true"
              className="mt-1 shrink-0 text-[var(--color-text-tertiary)] opacity-55 transition-opacity group-hover/step:opacity-95"
            >
              {expanded ? (
                <ChevronDown className="h-3 w-3" />
              ) : (
                <ChevronRight className="h-3 w-3" />
              )}
            </span>
          </button>
        ) : (
          <div className="flex min-w-0 items-start py-0.5 text-[12px]">{labelContent}</div>
        )}

        {expandable ? (
          <SmoothDisclosure open={expanded}>
            <div
              data-work-step-details
              className="mt-1 mb-1.5 max-w-full overflow-hidden rounded-md border border-[var(--color-border-primary)]/70 bg-black/[0.025] font-mono text-[11px] leading-[1.45] text-[var(--color-text-secondary)] select-text cursor-text dark:bg-white/[0.03]"
            >
              {step.inputDetail ? (
                <pre className="max-h-28 overflow-y-auto whitespace-pre-wrap break-all px-2.5 py-1.5 text-[var(--color-text-secondary)]">
                  {step.inputDetail}
                </pre>
              ) : null}
              {step.inputDetail && step.outputPreview ? (
                <div className="h-px bg-[var(--color-border-primary)]/70" />
              ) : null}
              {step.outputPreview ? (
                <pre
                  data-work-step-output
                  className="max-h-40 overflow-y-auto whitespace-pre-wrap break-all px-2.5 py-1.5 text-[var(--color-text-tertiary)]"
                >
                  {step.outputPreview}
                </pre>
              ) : null}
            </div>
          </SmoothDisclosure>
        ) : null}
      </div>
    </li>
  );
});

/**
 * 统一的紧凑活体时间线：
 * - 实时态（InlineLiveTurn）与落盘态（WorkRhythmBar）共用同一套 1px 细竖轨 + 5px 状态点与单步详情下钻；
 * - 超过 `previewLimit` 时在上方提供一行轻盈展开开关，平滑展开更早历史步骤。
 */
export const WorkStepTimeline = memo(function WorkStepTimeline({
  steps,
  previewLimit = 0,
  className,
}: WorkStepTimelineProps) {
  const { t } = useTranslation("chat");
  const [allExpanded, setAllExpanded] = useState(false);

  if (steps.length === 0) return null;

  const shouldTruncate = previewLimit > 0 && steps.length > previewLimit;
  const hiddenSteps = shouldTruncate ? steps.slice(0, steps.length - previewLimit) : [];
  const visibleSteps = shouldTruncate ? steps.slice(steps.length - previewLimit) : steps;

  return (
    <div className={classNames("min-w-0", className)} data-work-step-timeline>
      {shouldTruncate ? (
        <div>
          <button
            type="button"
            aria-expanded={allExpanded}
            onClick={() => setAllExpanded((prev) => !prev)}
            data-work-timeline-expand-all
            className="mb-0.5 inline-flex items-center gap-1 rounded py-0.5 text-[11px] leading-4 text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
          >
            {allExpanded ? (
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            ) : (
              <ChevronRight className="h-3 w-3 shrink-0 opacity-75" />
            )}
            <span className="tabular-nums">
              {allExpanded
                ? t("inlineLive.collapseTimelineSteps", { defaultValue: "Collapse earlier steps" })
                : t("inlineLive.showAllTimelineSteps", {
                    count: steps.length,
                    defaultValue: `Show all ${steps.length} steps`,
                  })}
            </span>
          </button>

          <SmoothDisclosure open={allExpanded}>
            <ul className="workbench-work-timeline" data-work-timeline-hidden-list>
              {hiddenSteps.map((step) => (
                <WorkStepRow key={step.id} step={step} isLast={false} />
              ))}
            </ul>
          </SmoothDisclosure>
        </div>
      ) : null}

      <ul
        className="workbench-work-timeline"
        data-work-timeline-list
        data-continues-rail={shouldTruncate && allExpanded ? "true" : undefined}
      >
        {visibleSteps.map((step, index) => (
          <WorkStepRow key={step.id} step={step} isLast={index === visibleSteps.length - 1} />
        ))}
      </ul>
    </div>
  );
});
