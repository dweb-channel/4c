import { memo, useEffect, useRef, useState } from "react";
import { Brain, ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";

import { useTurnDisclosure } from "../../stores/turnDisclosureStore";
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
  /** 供思考步骤展开态跨实时/落盘记忆化的回合键前缀。 */
  disclosurePrefix?: string | null;
  /** 由外部（如节拍条点击失败红柱）触发定位高亮的步骤 ID。 */
  highlightedStepId?: string | null;
  /** 每次定位触发递增的序号，保证重复点击同一失败步也能重新滚动高亮。 */
  highlightNonce?: number;
  /** 实时态启用新步骤沿竖轨轻柔生长入场动效；落盘历史抽屉关闭避免整批闪动。 */
  live?: boolean;
  className?: string;
};

function hasStepDetails(step: WorkTimelineStep): boolean {
  return Boolean(step.inputDetail || step.outputPreview);
}

const WorkStepRow = memo(function WorkStepRow({
  step,
  isLast,
  disclosurePrefix,
  isHighlighted,
  highlightNonce,
}: {
  step: WorkTimelineStep;
  isLast: boolean;
  disclosurePrefix?: string | null;
  isHighlighted: boolean;
  highlightNonce: number;
}) {
  const isThinking = step.kind === "thinking";
  const stepDisclosureKey =
    isThinking && disclosurePrefix ? `${disclosurePrefix}:step:${step.id}` : null;
  const [expanded, setExpanded] = useTurnDisclosure(stepDisclosureKey, false);
  const [pulseActive, setPulseActive] = useState(false);
  const rowRef = useRef<HTMLLIElement | null>(null);

  const expandable = hasStepDetails(step);
  const isRunning = step.status === "running";
  const isFailed = step.status === "failed";
  const showDiff = typeof step.diffAdded === "number" || typeof step.diffRemoved === "number";
  const showRepeat = typeof step.repeatCount === "number" && step.repeatCount > 1;

  // 被节拍条定位选中时：自动展开该步详情、平滑滚入视图，并叠加 380ms 克制玫瑰高亮渐隐。
  useEffect(() => {
    if (!isHighlighted || highlightNonce <= 0) return;
    if (expandable) setExpanded(true);
    setPulseActive(true);
    const scrollTimer = window.setTimeout(() => {
      rowRef.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
    }, 175);
    const clearTimer = window.setTimeout(() => {
      setPulseActive(false);
    }, 420);
    return () => {
      window.clearTimeout(scrollTimer);
      window.clearTimeout(clearTimer);
    };
  }, [expandable, highlightNonce, isHighlighted, setExpanded]);

  const labelContent = isThinking ? (
    <span className="flex min-w-0 flex-1 items-center gap-1.5 leading-5">
      <Brain
        aria-hidden="true"
        className="h-3 w-3 shrink-0 text-[var(--color-text-tertiary)] opacity-65"
        strokeWidth={1.7}
      />
      <span
        className={classNames(
          "min-w-0 flex-1 truncate italic",
          isRunning ? "workbench-step-sheen-muted not-italic" : "text-[var(--color-text-tertiary)]",
        )}
      >
        {step.verb}
      </span>
    </span>
  ) : (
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
      {showRepeat ? (
        <span
          data-work-step-repeat={step.repeatCount}
          className="inline-flex shrink-0 items-center rounded bg-black/[0.045] px-1 py-px font-mono text-[10.5px] leading-tight tabular-nums text-[var(--color-text-tertiary)] dark:bg-white/[0.06]"
        >
          ×{step.repeatCount}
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
      ref={rowRef}
      className={classNames(
        "workbench-work-step",
        isLast && "workbench-work-step-last",
        pulseActive && "workbench-work-step-located",
      )}
      data-work-step={step.id}
      data-work-step-status={step.status}
      data-work-step-kind={step.kind}
      data-work-step-located={pulseActive ? "true" : undefined}
    >
      <span
        aria-hidden="true"
        className={classNames(
          "workbench-work-step-dot",
          isFailed
            ? "workbench-work-step-dot-failed"
            : isRunning
              ? "workbench-work-step-dot-running"
              : isThinking
                ? "workbench-work-step-dot-thinking"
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
            {isThinking ? (
              <div
                data-work-step-thought-body
                className="mt-0.5 mb-1.5 max-h-60 overflow-y-auto border-l border-[var(--color-border-primary)]/70 pl-2.5 pr-1 text-[11.5px] leading-5 whitespace-pre-wrap break-words text-[var(--color-text-tertiary)] select-text cursor-text"
              >
                {step.inputDetail}
              </div>
            ) : (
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
            )}
          </SmoothDisclosure>
        ) : null}
      </div>
    </li>
  );
});

/**
 * 统一的紧凑活体时间线：
 * - 实时态（InlineLiveTurn）与落盘态（WorkRhythmBar）共用同一套 1px 细竖轨 + 5px 状态点与单步详情下钻；
 * - 思考步骤与工具调用按真实时间序穿插呈现，思考行默认单行紧凑预览、点击原地展开完整推理；
 * - 超过 `previewLimit` 时在上方提供一行轻盈展开开关，平滑展开更早历史步骤。
 */
export const WorkStepTimeline = memo(function WorkStepTimeline({
  steps,
  previewLimit = 0,
  disclosurePrefix = null,
  highlightedStepId = null,
  highlightNonce = 0,
  live = false,
  className,
}: WorkStepTimelineProps) {
  const { t } = useTranslation("chat");
  const [allExpanded, setAllExpanded] = useState(false);

  const shouldTruncate = previewLimit > 0 && steps.length > previewLimit;
  const tailStart = shouldTruncate ? steps.length - previewLimit : 0;
  // 实时折叠预览时，将历史区中仍在 running 的后台步骤置顶露出，避免被埋进「展开全部」里；
  // 展开全部后恢复完整原始时间序，且任意时刻每个 step.id 在 DOM 中严格只渲染一次。
  const pinnedRunningSteps =
    shouldTruncate && live && !allExpanded
      ? steps.slice(0, tailStart).filter((step) => step.status === "running")
      : [];
  const pinnedRunningIds =
    pinnedRunningSteps.length > 0 ? new Set(pinnedRunningSteps.map((step) => step.id)) : null;
  const hiddenSteps = shouldTruncate
    ? pinnedRunningIds
      ? steps.slice(0, tailStart).filter((step) => !pinnedRunningIds.has(step.id))
      : steps.slice(0, tailStart)
    : [];
  const visibleSteps = shouldTruncate ? [...pinnedRunningSteps, ...steps.slice(tailStart)] : steps;

  const highlightedInHidden =
    Boolean(highlightedStepId) && hiddenSteps.some((step) => step.id === highlightedStepId);

  // 若定位目标位于被折叠的历史步中，自动展开全部使其可见。
  useEffect(() => {
    if (!highlightedInHidden || highlightNonce <= 0) return;
    setAllExpanded(true);
  }, [highlightNonce, highlightedInHidden]);

  if (steps.length === 0) return null;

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
                <WorkStepRow
                  key={step.id}
                  step={step}
                  isLast={false}
                  disclosurePrefix={disclosurePrefix}
                  isHighlighted={highlightedStepId === step.id}
                  highlightNonce={highlightNonce}
                />
              ))}
            </ul>
          </SmoothDisclosure>
        </div>
      ) : null}

      <ul
        className="workbench-work-timeline"
        data-work-timeline-list
        data-live={live ? "true" : undefined}
        data-continues-rail={shouldTruncate && allExpanded ? "true" : undefined}
      >
        {visibleSteps.map((step, index) => (
          <WorkStepRow
            key={step.id}
            step={step}
            isLast={index === visibleSteps.length - 1}
            disclosurePrefix={disclosurePrefix}
            isHighlighted={highlightedStepId === step.id}
            highlightNonce={highlightNonce}
          />
        ))}
      </ul>
    </div>
  );
});
