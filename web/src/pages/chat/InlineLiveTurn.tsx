import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ChevronRight, Circle, ListChecks, Terminal } from "lucide-react";
import { useTranslation } from "react-i18next";

import { ActorAvatar } from "../../components/ActorAvatar";
import { LazyMarkdownRenderer } from "../../components/LazyMarkdownRenderer";
import { ActorAcpControls } from "../../components/headless/ActorAcpControls";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { buildTurnDisclosureKey, useTurnDisclosure } from "../../stores/turnDisclosureStore";
import { getActorAccentIndex } from "../../types";
import { normalizeAvatarBadge } from "../../utils/actorAvatarBadge";
import { classNames } from "../../utils/classNames";
import {
  formatElapsedSeconds,
  type InlineDelegationRow,
  type InlineLiveActorTurn,
  type InlineLiveTurnModel,
} from "./inlineLiveTurnModel";

type InlineLiveTurnProps = {
  groupId: string;
  model: InlineLiveTurnModel;
  isDark: boolean;
  readOnly?: boolean;
  onOpenRuntimeActor: (actorId: string) => void;
};

const RHYTHM_BAR_HEIGHTS = [5, 9, 12, 8, 10, 5];
const LONG_STREAM_THRESHOLD_CHARS = 3000;
const SHORT_STREAM_STEP_MS = 40;
const LONG_STREAM_STEP_MS = 90;
const CALM_HEADLINE_MS = 500;
const COMPACT_PLAN_STEP_LIMIT = 4;

/**
 * 基于 rAF 与正文长度自适应节流的流式正文追帧：
 * 短正文 ~40ms 顺滑跟手，超过 3000 字符自动退让至 ~90ms 保滚动与交互流畅，
 * 同时在当前正文内存在用户文字选区时温和延后刷新，避免打断复制选中。
 */
function useSmoothedStreamText(
  rawText: string,
  containerRef: React.RefObject<HTMLElement | null>,
): string {
  const [displayed, setDisplayed] = useState(rawText);
  const latestRef = useRef(rawText);
  const lastFlushMsRef = useRef(0);
  const rafRef = useRef<number | null>(null);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    latestRef.current = rawText;
    const cancelPending = () => {
      if (rafRef.current !== null) {
        cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
    cancelPending();

    if (!rawText) {
      setDisplayed("");
      lastFlushMsRef.current = 0;
      return;
    }

    const flush = () => {
      rafRef.current = null;
      timerRef.current = null;
      const sel = typeof window !== "undefined" ? window.getSelection?.() : null;
      const anchorNode = sel && !sel.isCollapsed ? sel.anchorNode : null;
      if (anchorNode && containerRef.current?.contains(anchorNode)) {
        // 用户正在选中流式正文时暂缓重绘，待稍后再试，防止选区丢失。
        timerRef.current = window.setTimeout(() => {
          rafRef.current = requestAnimationFrame(flush);
        }, 120);
        return;
      }
      lastFlushMsRef.current = performance.now();
      setDisplayed(latestRef.current);
    };

    const stepMs =
      rawText.length > LONG_STREAM_THRESHOLD_CHARS ? LONG_STREAM_STEP_MS : SHORT_STREAM_STEP_MS;
    const now = performance.now();
    const elapsed = now - lastFlushMsRef.current;
    if (lastFlushMsRef.current === 0 || elapsed >= stepMs) {
      rafRef.current = requestAnimationFrame(flush);
    } else {
      timerRef.current = window.setTimeout(() => {
        rafRef.current = requestAnimationFrame(flush);
      }, stepMs - elapsed);
    }

    return cancelPending;
  }, [containerRef, rawText]);

  return displayed;
}

/**
 * 冷静摘要节流：首个状态 0ms 立即展示，高频工具切换最多每 `calmMs`（默认 500ms）更新一次，
 * 避免 1 秒内连续调多个工具时头部摘要高频闪烁；最终状态在窗口到期时必落地。
 */
function useCalmLiveHeadline(rawHeadline: string, calmMs = CALM_HEADLINE_MS): string {
  const [shown, setShown] = useState(rawHeadline);
  const lastChangedAtRef = useRef<number>(0);

  useEffect(() => {
    if (!rawHeadline) {
      setShown("");
      lastChangedAtRef.current = 0;
      return;
    }
    if (shown === rawHeadline) return;
    const now = performance.now();
    const elapsed = now - lastChangedAtRef.current;
    if (lastChangedAtRef.current === 0 || elapsed >= calmMs) {
      lastChangedAtRef.current = now;
      setShown(rawHeadline);
      return;
    }
    const timer = window.setTimeout(
      () => {
        lastChangedAtRef.current = performance.now();
        setShown(rawHeadline);
      },
      Math.max(0, calmMs - elapsed),
    );
    return () => window.clearTimeout(timer);
  }, [calmMs, rawHeadline, shown]);

  return shown;
}

function statusTextForTurn(
  turn: InlineLiveActorTurn,
  t: (key: string, opts?: Record<string, unknown>) => string,
): string {
  if (turn.activeTool) return turn.activeTool.summary;
  const activePlan = turn.planSteps.find((step) => step.status === "in_progress");
  if (activePlan) return activePlan.content;
  if (turn.mode === "pty" && turn.statusLine && turn.statusKey === "ptyWorking") {
    return turn.statusLine;
  }
  switch (turn.statusKey) {
    case "thinking":
      return t("inlineLive.statusThinking", { defaultValue: "Thinking" });
    case "queued":
      return t("inlineLive.statusQueued", { defaultValue: "Queued" });
    case "waiting":
      return t("inlineLive.statusWaiting", { defaultValue: "Waiting for input or confirmation" });
    case "error":
      return t("inlineLive.statusError", { defaultValue: "Runtime error, check terminal" });
    case "ptyPermission":
      return t("inlineLive.statusPtyPermission", {
        defaultValue: "Waiting for terminal permission",
      });
    case "ptyAuth":
      return t("inlineLive.statusPtyAuth", { defaultValue: "Waiting for terminal sign-in" });
    case "ptyQuestion":
      return t("inlineLive.statusPtyQuestion", { defaultValue: "Waiting for terminal input" });
    case "ptyWorking":
      return t("inlineLive.statusPtyWorking", { defaultValue: "Working" });
    case "working":
    default:
      return t("inlineLive.statusWorking", { defaultValue: "Working" });
  }
}

function DelegationInlineRow({ row, isDark }: { row: InlineDelegationRow; isDark: boolean }) {
  const [expanded, setExpanded] = useState(false);
  const { t } = useTranslation("chat");
  const isDone = row.status === "completed";
  return (
    <div className="my-1 ml-8" data-inline-delegation={row.actorId}>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="group flex w-full items-start gap-2 rounded-lg px-2 py-1 text-left text-[12.5px] leading-5 text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-bg-hover)]"
      >
        <span className="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center text-[var(--color-text-tertiary)]">
          {isDone ? (
            <Check className="h-3.5 w-3.5 text-[var(--color-text-primary)]" strokeWidth={2} />
          ) : (
            <ActorAvatar
              runtime={row.runtime}
              title={row.actorLabel}
              isDark={isDark}
              sizeClassName="h-4 w-4"
              textClassName="text-[9px]"
            />
          )}
        </span>
        <span className="min-w-0 flex-1 truncate">
          <span className="font-medium text-[var(--color-text-primary)]">
            {isDone
              ? t("inlineLive.delegationDone", {
                  name: row.actorLabel,
                  defaultValue: `${row.actorLabel} finished`,
                })
              : t("inlineLive.delegationSent", {
                  name: row.actorLabel,
                  defaultValue: `Dispatched to ${row.actorLabel}`,
                })}
          </span>
          <span className="ml-1.5 text-[var(--color-text-tertiary)]">{row.summary}</span>
        </span>
        <span className="mt-0.5 shrink-0 text-[var(--color-text-tertiary)] opacity-70 group-hover:opacity-100">
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5" />
          )}
        </span>
      </button>
      <SmoothDisclosure open={expanded}>
        <div className="ml-6 mt-1 border-l border-[var(--color-border-secondary)] pl-3 text-xs leading-5 whitespace-pre-wrap break-words text-[var(--color-text-secondary)]">
          {row.fullText}
        </div>
      </SmoothDisclosure>
    </div>
  );
}

function ActorLiveTurnRow({
  groupId,
  turn,
  nowMs,
  isDark,
  readOnly,
  onOpenRuntimeActor,
}: {
  groupId: string;
  turn: InlineLiveActorTurn;
  nowMs: number;
  isDark: boolean;
  readOnly?: boolean;
  onOpenRuntimeActor: (actorId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const disclosureKey = buildTurnDisclosureKey(groupId, turn.actorId, turn.turnEventId);
  const [detailsExpanded, setDetailsExpanded] = useTurnDisclosure(disclosureKey, false);
  const [planExpanded, setPlanExpanded] = useState(false);
  const markdownContainerRef = useRef<HTMLDivElement | null>(null);
  const elapsed = formatElapsedSeconds(turn.startedAtMs, nowMs);
  const completedCount = turn.completedTools.length;
  const completedPlanCount = turn.planSteps.filter((step) => step.status === "completed").length;
  const badge = useMemo(() => normalizeAvatarBadge(turn.avatarBadge), [turn.avatarBadge]);

  const rawMarkdown = useMemo(
    () =>
      turn.narrativeBlocks
        .map((block) => block.text)
        .filter(Boolean)
        .join("\n\n"),
    [turn.narrativeBlocks],
  );
  const smoothedMarkdown = useSmoothedStreamText(rawMarkdown, markdownContainerRef);
  const hasDetails = completedCount > 0 || Boolean(turn.activeTool) || Boolean(turn.thoughtText);

  // 冷静节流仅作用于变化频繁的动作文本；耗时秒数直接拼接，保证计时顺畅不卡顿。
  const rawActionHeadline = useMemo(() => {
    if (turn.activeTool) return turn.activeTool.summary;
    if (rawMarkdown) {
      if (completedCount > 0) {
        const unique: string[] = [];
        for (const step of turn.completedTools) {
          if (step.kind === "commentary") continue;
          if (step.summary && !unique.includes(step.summary)) {
            unique.push(step.summary.length > 26 ? `${step.summary.slice(0, 25)}…` : step.summary);
          }
          if (unique.length >= 2) break;
        }
        if (unique.length > 0) return unique.join(" · ");
      }
      return t("inlineLive.responding", { defaultValue: "Responding" });
    }
    if (turn.thoughtText && !turn.planSteps.length) {
      return t("inlineLive.statusThinking", { defaultValue: "Thinking" });
    }
    return statusTextForTurn(turn, t);
  }, [completedCount, rawMarkdown, t, turn]);
  const calmActionHeadline = useCalmLiveHeadline(rawActionHeadline, CALM_HEADLINE_MS);
  const isAttentionTerminal =
    turn.statusKey === "ptyPermission" ||
    turn.statusKey === "ptyAuth" ||
    turn.statusKey === "ptyQuestion" ||
    turn.phase === "waiting";
  const isErrorPhase = turn.phase === "error";
  const hasStreamBody = Boolean(smoothedMarkdown) || turn.planSteps.length > 0;

  // 超过 4 步的执行计划默认折叠为当前进行中与相邻步骤，避免长计划挤占过多垂直空间。
  const canCompactPlan = turn.planSteps.length > COMPACT_PLAN_STEP_LIMIT;
  const visiblePlanSteps = useMemo(() => {
    if (!canCompactPlan || planExpanded) return turn.planSteps;
    const activeIdx = turn.planSteps.findIndex((step) => step.status === "in_progress");
    const pivot = activeIdx >= 0 ? activeIdx : Math.max(0, completedPlanCount - 1);
    const start = Math.max(0, Math.min(pivot - 1, turn.planSteps.length - 3));
    return turn.planSteps.slice(start, start + 3);
  }, [canCompactPlan, completedPlanCount, planExpanded, turn.planSteps]);

  return (
    <div data-message-row="true" className="pb-4">
      <div
        className="message-row lcd-row group"
        data-lcd-row
        data-lcd-accent={getActorAccentIndex(turn.actorId)}
        data-inline-live-actor={turn.actorId}
        data-inline-live-mode={turn.mode}
      >
        {/* 与 MessageBubble (.lcd-row-head) 保持完全同几何，落盘切换 0px 跳动 */}
        <div className="lcd-row-head">
          <span className="lcd-row-who">
            <ActorAvatar
              avatarUrl={turn.avatarUrl || undefined}
              avatarBadge={badge || undefined}
              runtime={turn.runtime || undefined}
              title={turn.actorLabel}
              isDark={isDark}
              sizeClassName="h-5 w-5"
              textClassName="text-[0.6875rem]"
              className="lcd-tile"
            />
            <span className="lcd-row-name">{turn.actorLabel}</span>
          </span>
        </div>

        {/* 与 MessageBubble 保持相同左缩进（2rem）与正文阅读宽度 */}
        <div className="lcd-row-body">
          <div className="lcd-row-content">
            {/* 6 根 2px 光学居中声波节奏条 + 柔和微光状态 + 独立等宽计时 + 精致终端微胶囊 */}
            <div className={hasStreamBody ? "mb-1.5" : "mb-0.5"} data-inline-live-rhythm>
              <div className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1">
                <button
                  type="button"
                  disabled={!hasDetails}
                  aria-expanded={hasDetails ? detailsExpanded : undefined}
                  onClick={() => hasDetails && setDetailsExpanded((prev) => !prev)}
                  className={classNames(
                    "group/rhythm inline-flex min-h-6 max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[12px] leading-4 transition-colors",
                    hasDetails
                      ? "cursor-pointer hover:text-[var(--color-text-primary)]"
                      : "cursor-default",
                  )}
                >
                  <span
                    aria-hidden="true"
                    className={classNames(
                      "inline-flex h-3 shrink-0 items-center gap-[2px]",
                      isErrorPhase
                        ? "text-rose-500/80 dark:text-rose-400/80"
                        : isAttentionTerminal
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
                      isErrorPhase
                        ? "text-rose-600 dark:text-rose-400"
                        : isAttentionTerminal
                          ? "font-medium text-amber-700 dark:text-amber-300"
                          : "workbench-live-shimmer font-medium",
                    )}
                  >
                    {calmActionHeadline}
                  </span>
                  {elapsed ? (
                    <span
                      className="inline-flex shrink-0 items-center gap-1.5 text-[11.5px] tabular-nums text-[var(--color-text-tertiary)]"
                      data-inline-live-elapsed
                    >
                      <span aria-hidden="true" className="opacity-50">
                        ·
                      </span>
                      <span>{elapsed}</span>
                    </span>
                  ) : null}
                  {hasDetails ? (
                    detailsExpanded ? (
                      <ChevronDown className="h-3 w-3 shrink-0 text-[var(--color-text-tertiary)] opacity-70" />
                    ) : (
                      <ChevronRight className="h-3 w-3 shrink-0 text-[var(--color-text-tertiary)] opacity-60 transition-opacity group-hover/rhythm:opacity-95" />
                    )
                  ) : null}
                </button>

                {turn.needsTerminalFallback ? (
                  <button
                    type="button"
                    onClick={() => onOpenRuntimeActor(turn.actorId)}
                    data-inline-live-terminal-btn
                    className={classNames(
                      "inline-flex h-[22px] shrink-0 items-center gap-1 rounded-full border px-2 text-[11px] font-medium leading-none transition-colors active:scale-[0.98]",
                      isErrorPhase
                        ? "border-rose-500/30 bg-rose-500/10 text-rose-700 hover:bg-rose-500/15 dark:border-rose-400/30 dark:bg-rose-400/10 dark:text-rose-300 dark:hover:bg-rose-400/20"
                        : isAttentionTerminal
                          ? "border-amber-500/35 bg-amber-500/10 text-amber-700 hover:bg-amber-500/15 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300 dark:hover:bg-amber-400/20"
                          : "border-black/[0.08] bg-black/[0.03] text-[var(--color-text-secondary)] hover:border-black/[0.15] hover:bg-black/[0.06] hover:text-[var(--color-text-primary)] dark:border-white/[0.09] dark:bg-white/[0.04] dark:hover:border-white/[0.18] dark:hover:bg-white/[0.08]",
                    )}
                  >
                    <Terminal className="h-3 w-3 shrink-0 opacity-80" strokeWidth={1.8} />
                    <span>{t("inlineLive.openTerminal", { defaultValue: "Open terminal" })}</span>
                  </button>
                ) : null}
              </div>

              <SmoothDisclosure open={detailsExpanded && hasDetails}>
                <div className="mt-1 ml-1 space-y-2 border-l border-[var(--color-border-primary)] pl-2.5 text-[11.5px] text-[var(--color-text-secondary)]">
                  {turn.thoughtText ? (
                    <div
                      className="max-h-60 overflow-y-auto pr-1 whitespace-pre-wrap break-words leading-5 text-[var(--color-text-tertiary)]"
                      data-inline-live-thought
                    >
                      {turn.thoughtText}
                    </div>
                  ) : null}
                  {completedCount > 0 || turn.activeTool ? (
                    <ul className="space-y-1" data-inline-live-tools>
                      {turn.completedTools.map((step) => (
                        <li key={step.id} className="flex min-w-0 items-start gap-1.5 leading-5">
                          <span
                            aria-hidden="true"
                            className="mt-1 flex h-3 w-3 shrink-0 items-center justify-center text-[var(--color-text-tertiary)] opacity-75"
                          >
                            <Check className="h-2.5 w-2.5" strokeWidth={2.2} />
                          </span>
                          <span className="min-w-0 flex-1 break-words">
                            <span className="text-[var(--color-text-tertiary)]">
                              {step.summary}
                            </span>
                            {step.detail && step.detail !== step.summary ? (
                              <span className="ml-1.5 font-mono text-[11px] break-all text-[var(--color-text-secondary)]">
                                {step.detail}
                              </span>
                            ) : null}
                          </span>
                        </li>
                      ))}
                      {turn.activeTool ? (
                        <li
                          key={`active:${turn.activeTool.id}`}
                          data-inline-live-active-tool
                          className="flex min-w-0 items-start gap-1.5 leading-5"
                        >
                          <span
                            aria-hidden="true"
                            className="mt-1.5 inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-text-primary)] animate-pulse motion-reduce:animate-none"
                          />
                          <span className="min-w-0 flex-1 break-words">
                            <span className="font-medium text-[var(--color-text-secondary)]">
                              {turn.activeTool.summary}
                            </span>
                            {turn.activeTool.detail &&
                            turn.activeTool.detail !== turn.activeTool.summary ? (
                              <span className="ml-1.5 font-mono text-[11px] break-all text-[var(--color-text-tertiary)]">
                                {turn.activeTool.detail}
                              </span>
                            ) : null}
                          </span>
                        </li>
                      ) : null}
                    </ul>
                  ) : null}
                </div>
              </SmoothDisclosure>
            </div>

            {/* 去重卡片框后的轻量执行计划：1.5px 细竖线 + 一行进度，超过 4 步可收折 */}
            {turn.planSteps.length > 0 && (
              <div
                className="mb-2 ml-1 border-l-[1.5px] border-[var(--color-border-secondary)] pl-2.5 text-xs"
                data-inline-live-plan
              >
                <div className="mb-1 flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--color-text-secondary)]">
                  <ListChecks className="h-3.5 w-3.5 shrink-0 text-[var(--color-text-tertiary)]" />
                  <span className="tabular-nums">
                    {t("inlineLive.planProgress", {
                      done: completedPlanCount,
                      total: turn.planSteps.length,
                      defaultValue: `Plan · ${completedPlanCount}/${turn.planSteps.length}`,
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
                            count: turn.planSteps.length,
                            defaultValue: `Show all (${turn.planSteps.length})`,
                          })}
                    </button>
                  ) : null}
                </div>
                <ul className="space-y-1">
                  {visiblePlanSteps.map((step, idx) => (
                    <li
                      key={`${idx}:${step.content}`}
                      className="flex items-start gap-2 leading-5"
                      data-inline-plan-status={step.status}
                    >
                      <span className="mt-1 flex h-3.5 w-3.5 shrink-0 items-center justify-center">
                        {step.status === "completed" ? (
                          <Check
                            className="h-3 w-3 text-[var(--color-text-primary)]"
                            strokeWidth={2.2}
                          />
                        ) : step.status === "in_progress" ? (
                          <span className="inline-block h-2 w-2 rounded-full bg-[var(--color-text-primary)]" />
                        ) : (
                          <Circle className="h-2.5 w-2.5 text-[var(--color-text-tertiary)] opacity-60" />
                        )}
                      </span>
                      <span
                        className={classNames(
                          "min-w-0 flex-1 break-words",
                          step.status === "completed"
                            ? "text-[var(--color-text-tertiary)] line-through decoration-[var(--color-border-primary)]"
                            : step.status === "in_progress"
                              ? "font-medium text-[var(--color-text-primary)]"
                              : "text-[var(--color-text-secondary)]",
                        )}
                      >
                        {step.content}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            )}

            {/* 流式 Markdown 正文：与落盘 MessageBubble 同渲染器、同宽度、同字号 */}
            {smoothedMarkdown ? (
              <div ref={markdownContainerRef}>
                <LazyMarkdownRenderer
                  content={smoothedMarkdown}
                  isDark={isDark}
                  className="max-w-full"
                  fallback={
                    <div className="max-w-full break-words whitespace-pre-wrap text-[var(--color-text-primary)]">
                      {smoothedMarkdown}
                    </div>
                  }
                />
              </div>
            ) : null}

            {/* 结构化权限与交互确认控件（适用于 ACP 与原生 Structured 模式） */}
            {turn.mode === "structured" && !readOnly && (
              <ActorAcpControls
                groupId={groupId}
                actorId={turn.actorId}
                visible
                readOnly={readOnly}
                permissionsOnly
              />
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

export const InlineLiveTurn = memo(function InlineLiveTurn({
  groupId,
  model,
  isDark,
  readOnly,
  onOpenRuntimeActor,
}: InlineLiveTurnProps) {
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (model.activeCount <= 0) return;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [model.activeCount]);

  if (model.activeCount <= 0) return null;

  return (
    <div className="chat-reading-width" aria-live="polite" data-inline-live-turn>
      {model.turns.map((turn) => (
        <ActorLiveTurnRow
          key={turn.actorId}
          groupId={groupId}
          turn={turn}
          nowMs={nowMs}
          isDark={isDark}
          readOnly={readOnly}
          onOpenRuntimeActor={onOpenRuntimeActor}
        />
      ))}
      {model.delegations.length > 0 && (
        <div className="mb-3 space-y-0.5" data-inline-live-delegations>
          {model.delegations.map((row) => (
            <DelegationInlineRow key={row.id} row={row} isDark={isDark} />
          ))}
        </div>
      )}
    </div>
  );
});
