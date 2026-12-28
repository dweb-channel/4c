import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ChevronRight, Circle, ListChecks, Terminal } from "lucide-react";
import { useTranslation } from "react-i18next";

import { ActorAvatar } from "../../components/ActorAvatar";
import { ActorAcpControls } from "../../components/headless/ActorAcpControls";
import { StreamingMarkdownBody } from "../../components/messageBubble/StreamingMarkdownBody";
import { WorkStepTimeline } from "../../components/messageBubble/WorkStepTimeline";
import {
  buildWorkTimelineStepFromActivity,
  collapseRepeatedReadSteps,
  type WorkTimelineStep,
  type WorkTimelineTranslator,
} from "../../components/messageBubble/workRhythmModel";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { useGroupStore } from "../../stores";
import { buildTurnDisclosureKey, useTurnDisclosure } from "../../stores/turnDisclosureStore";
import { getActorAccentIndex } from "../../types";
import { normalizeAvatarBadge } from "../../utils/actorAvatarBadge";
import { classNames } from "../../utils/classNames";
import {
  formatElapsedSeconds,
  type InlineDelegationRow,
  type InlineLiveActorTurn,
  type InlineLiveTurnModel,
  type InlineToolStep,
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
const LIVE_TIMELINE_PREVIEW_LIMIT = 4;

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

function inlineToolToTimelineStep(
  step: InlineToolStep,
  translator: WorkTimelineTranslator,
  isLive: boolean,
): WorkTimelineStep {
  return buildWorkTimelineStepFromActivity(
    {
      id: step.id,
      kind: step.kind,
      status: isLive ? "started" : step.status,
      summary: step.summary,
      detail:
        step.rawDetail ??
        (step.command || step.filePaths?.length || step.query ? undefined : step.detail),
      tool_name: step.toolName,
      command: step.command,
      file_paths: step.filePaths,
      query: step.query,
      output_preview: step.outputPreview,
      diff_added: step.diffAdded,
      diff_removed: step.diffRemoved,
    },
    translator,
    { isLive },
  );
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
  const [thoughtExpanded, setThoughtExpanded] = useTurnDisclosure(disclosureKey, false);
  const [planExpanded, setPlanExpanded] = useState(false);
  const markdownContainerRef = useRef<HTMLDivElement | null>(null);
  const elapsed = formatElapsedSeconds(turn.startedAtMs, nowMs);
  const completedCount = turn.completedTools.length;
  const completedPlanCount = turn.planSteps.filter((step) => step.status === "completed").length;
  const badge = useMemo(() => normalizeAvatarBadge(turn.avatarBadge), [turn.avatarBadge]);
  const isSingleActorChat = useGroupStore((state) => {
    const activeActors =
      !state.selectedGroupId || state.selectedGroupId === groupId ? state.actors : [];
    if (activeActors.length > 0) {
      return (
        activeActors.filter((actor) => actor && !actor.internal_kind && actor.enabled !== false)
          .length <= 1
      );
    }
    const summaryActors =
      state.groups.find((group) => group.group_id === groupId)?.actor_summaries ?? [];
    return summaryActors.filter((actor) => actor && actor.enabled !== false).length <= 1;
  });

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

  // Structured / ACP 模式下，按真实时间序穿插思考步骤与工具步骤，并对同路径重复读取自动折叠计数。
  const liveTimelineSteps = useMemo<WorkTimelineStep[]>(() => {
    if (turn.mode !== "structured") return [];
    const sourceSteps =
      turn.timelineSteps.length > 0
        ? turn.timelineSteps
        : [...turn.completedTools, ...(turn.activeTool ? [turn.activeTool] : [])];
    const mapped = sourceSteps.map((step) =>
      inlineToolToTimelineStep(
        step,
        translator,
        step.status === "running" || step === turn.activeTool,
      ),
    );
    return collapseRepeatedReadSteps(mapped);
  }, [translator, turn.activeTool, turn.completedTools, turn.mode, turn.timelineSteps]);

  const rawMarkdown = useMemo(
    () =>
      turn.narrativeBlocks
        .map((block) => block.text)
        .filter(Boolean)
        .join("\n\n"),
    [turn.narrativeBlocks],
  );
  const smoothedMarkdown = useSmoothedStreamText(rawMarkdown, markdownContainerRef);
  const hasTimelineThinking = liveTimelineSteps.some((step) => step.kind === "thinking");
  // 若时间线中已按真实顺序穿插思考行，则顶部状态行不再重复折叠同一段思考文本。
  const hasThoughtDisclosure = Boolean(turn.thoughtText) && !hasTimelineThinking;
  // 进入最终回复正文且工具/计划已停跑时，将 4 步实时时间线自动平滑收折进顶部单行摘要，
  // 落盘替换成 WorkRhythmBar 时做到 0px 跳动；若用户手动点开则尊重展开态并跨落盘记忆。
  const hasFinalStreamBody =
    Boolean(smoothedMarkdown) &&
    turn.activeTool === null &&
    !turn.planSteps.some((step) => step.status === "in_progress");
  const timelineAutoCollapsed = liveTimelineSteps.length > 0 && hasFinalStreamBody;
  const timelineExpanded =
    liveTimelineSteps.length > 0 && (!timelineAutoCollapsed || thoughtExpanded);
  const canToggleHeaderProcess = hasThoughtDisclosure || timelineAutoCollapsed;
  const headerDisclosureExpanded = hasThoughtDisclosure ? thoughtExpanded : timelineExpanded;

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
  const showLiveCardSurface =
    Boolean(smoothedMarkdown) ||
    turn.planSteps.length > 0 ||
    (turn.mode === "structured" && !readOnly);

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
        data-single-actor-chat={isSingleActorChat ? "true" : undefined}
        data-plain-ai-head={isSingleActorChat ? "true" : undefined}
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

        {/* 左外挂头像右侧：顶部极简状态行与白卡外上方同排对齐（与落盘 WorkRhythmBar 1:1 几何同构，0px 跳动） */}
        <div className="lcd-row-body">
          <div
            className={showLiveCardSurface || timelineExpanded ? "mb-1.5" : "mb-0"}
            data-inline-live-rhythm
          >
            <div className="flex min-w-0 flex-wrap items-center gap-x-2.5 gap-y-1">
              <button
                type="button"
                disabled={!canToggleHeaderProcess}
                aria-expanded={canToggleHeaderProcess ? headerDisclosureExpanded : undefined}
                onClick={() => canToggleHeaderProcess && setThoughtExpanded((prev) => !prev)}
                className={classNames(
                  "group/rhythm inline-flex min-h-6 max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[12px] leading-4 transition-colors",
                  canToggleHeaderProcess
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
                {canToggleHeaderProcess ? (
                  headerDisclosureExpanded ? (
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

            {/* 思考过程折叠区：与落盘 WorkRhythmBar 共享 disclosureKey，限高独立滚动 */}
            {hasThoughtDisclosure ? (
              <SmoothDisclosure open={thoughtExpanded}>
                <div
                  className="mt-1 ml-1 max-h-60 overflow-y-auto border-l border-[var(--color-border-primary)] pl-2.5 pr-1 text-[11.5px] whitespace-pre-wrap break-words leading-5 text-[var(--color-text-tertiary)]"
                  data-inline-live-thought
                >
                  {turn.thoughtText}
                </div>
              </SmoothDisclosure>
            ) : null}
          </div>

          {/* Structured / ACP 实时直出「活体时间线」：0→1 步平滑展开、进入最终正文平滑收折进顶部摘要 */}
          <SmoothDisclosure
            open={timelineExpanded}
            className={classNames("duration-[200ms]", timelineExpanded ? "mb-2" : "mb-0")}
          >
            {liveTimelineSteps.length > 0 ? (
              <div data-inline-live-tools>
                <WorkStepTimeline
                  steps={liveTimelineSteps}
                  previewLimit={LIVE_TIMELINE_PREVIEW_LIMIT}
                  disclosurePrefix={disclosureKey}
                  live
                />
              </div>
            ) : null}
          </SmoothDisclosure>

          {showLiveCardSurface ? (
            <div className="lcd-row-content">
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

              {/* 流式 Markdown 正文：稳定块缓存 + 轻量入场淡入，与落盘 MessageBubble 0px 跳动 */}
              {smoothedMarkdown ? (
                <div ref={markdownContainerRef}>
                  <StreamingMarkdownBody content={smoothedMarkdown} isDark={isDark} />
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
          ) : null}
        </div>
      </div>
    </div>
  );
}

function isDetailedLiveTurn(turn: InlineLiveActorTurn): boolean {
  return (
    turn.narrativeBlocks.length > 0 ||
    turn.planSteps.length > 0 ||
    turn.completedTools.length > 0 ||
    turn.activeTool !== null ||
    Boolean(turn.thoughtText)
  );
}

function isTurnAttention(turn: InlineLiveActorTurn): boolean {
  return (
    turn.statusKey === "ptyPermission" ||
    turn.statusKey === "ptyAuth" ||
    turn.statusKey === "ptyQuestion" ||
    turn.phase === "waiting"
  );
}

/**
 * 多个精简进行中成员（如多个 PTY 成员同时在「正在处理中」）聚合成一行极简条，
 * 避免纵向重复堆叠多块占用聊天空间；点击可平滑展开查看每个成员状态并直达对应终端，
 * 若有成员等待权限确认或报错则在主行末尾直接透出轻量入口。
 */
function CompactMultiTurnRow({
  turns,
  nowMs,
  isDark,
  onOpenRuntimeActor,
}: {
  turns: readonly InlineLiveActorTurn[];
  nowMs: number;
  isDark: boolean;
  onOpenRuntimeActor: (actorId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const [expanded, setExpanded] = useState(false);
  const rowRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!expanded) return;
    const timer = window.setTimeout(() => {
      rowRef.current?.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
    }, 170);
    return () => window.clearTimeout(timer);
  }, [expanded]);

  const hasError = turns.some((turn) => turn.phase === "error");
  const attentionTurns = turns.filter((turn) => turn.phase === "error" || isTurnAttention(turn));
  const hasAttention = attentionTurns.length > 0;
  const earliestStartedAtMs = turns.reduce<number | null>((min, turn) => {
    if (turn.startedAtMs === null) return min;
    return min === null ? turn.startedAtMs : Math.min(min, turn.startedAtMs);
  }, null);
  const elapsed = formatElapsedSeconds(earliestStartedAtMs, nowMs);

  const visibleNames = turns.slice(0, 2).map((turn) => turn.actorLabel);
  const extraCount = turns.length - visibleNames.length;
  const namesSummary =
    extraCount > 0
      ? t("inlineLive.multiWorkingMore", {
          names: visibleNames.join("、"),
          count: turns.length,
          defaultValue: `${visibleNames.join(", ")} +${extraCount} working`,
        })
      : t("inlineLive.multiWorking", {
          names: visibleNames.join("、"),
          count: turns.length,
          defaultValue: `${visibleNames.join(", ")} working`,
        });

  return (
    <div ref={rowRef} data-message-row="true" className="pb-3" data-inline-live-compact-group>
      <div className="message-row lcd-row group" data-lcd-row data-inline-live-compact="">
        <div className="lcd-row-body">
          <div className="lcd-row-content">
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setExpanded((prev) => !prev)}
                data-inline-live-compact-toggle
                className="group/multi inline-flex min-h-7 max-w-full items-center gap-2 rounded-lg py-0.5 pr-1 text-left text-[12px] leading-4 transition-colors hover:text-[var(--color-text-primary)]"
              >
                <span
                  aria-hidden="true"
                  className={classNames(
                    "inline-flex h-3 shrink-0 items-center gap-[2px]",
                    hasError
                      ? "text-rose-500/80 dark:text-rose-400/80"
                      : hasAttention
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

                <span className="flex shrink-0 items-center -space-x-1">
                  {turns.slice(0, 4).map((turn) => {
                    const badge = normalizeAvatarBadge(turn.avatarBadge);
                    return (
                      <ActorAvatar
                        key={turn.actorId}
                        avatarUrl={turn.avatarUrl || undefined}
                        avatarBadge={badge || undefined}
                        runtime={turn.runtime || undefined}
                        title={turn.actorLabel}
                        isDark={isDark}
                        sizeClassName="h-4 w-4"
                        textClassName="text-[8.5px]"
                        className="rounded-full ring-[1.5px] ring-[var(--color-bg-primary)]"
                      />
                    );
                  })}
                </span>

                <span
                  className={classNames(
                    "min-w-0 truncate",
                    hasError
                      ? "font-medium text-rose-600 dark:text-rose-400"
                      : hasAttention
                        ? "font-medium text-amber-700 dark:text-amber-300"
                        : "workbench-live-shimmer font-medium",
                  )}
                >
                  {namesSummary}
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

                {expanded ? (
                  <ChevronDown className="h-3 w-3 shrink-0 text-[var(--color-text-tertiary)] opacity-70" />
                ) : (
                  <ChevronRight className="h-3 w-3 shrink-0 text-[var(--color-text-tertiary)] opacity-60 transition-opacity group-hover/multi:opacity-95" />
                )}
              </button>

              {!expanded &&
                attentionTurns.slice(0, 2).map((turn) => (
                  <button
                    key={turn.actorId}
                    type="button"
                    onClick={() => onOpenRuntimeActor(turn.actorId)}
                    data-inline-live-terminal-btn
                    className={classNames(
                      "inline-flex h-[22px] shrink-0 items-center gap-1 rounded-full border px-2 text-[11px] font-medium leading-none transition-colors active:scale-[0.98]",
                      turn.phase === "error"
                        ? "border-rose-500/30 bg-rose-500/10 text-rose-700 hover:bg-rose-500/15 dark:border-rose-400/30 dark:bg-rose-400/10 dark:text-rose-300 dark:hover:bg-rose-400/20"
                        : "border-amber-500/35 bg-amber-500/10 text-amber-700 hover:bg-amber-500/15 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300 dark:hover:bg-amber-400/20",
                    )}
                  >
                    <Terminal className="h-3 w-3 shrink-0 opacity-80" strokeWidth={1.8} />
                    <span>{turn.actorLabel}</span>
                  </button>
                ))}
            </div>

            <SmoothDisclosure open={expanded}>
              <ul
                className="mt-1.5 ml-1 space-y-1 border-l border-[var(--color-border-primary)] pl-2.5"
                data-inline-live-compact-list
              >
                {turns.map((turn) => {
                  const badge = normalizeAvatarBadge(turn.avatarBadge);
                  const turnElapsed = formatElapsedSeconds(turn.startedAtMs, nowMs);
                  const turnAttention = isTurnAttention(turn);
                  const turnError = turn.phase === "error";
                  return (
                    <li
                      key={turn.actorId}
                      data-inline-live-actor={turn.actorId}
                      data-inline-live-mode={turn.mode}
                      className="flex min-w-0 items-center gap-2 py-0.5 text-[12px] leading-4"
                    >
                      <ActorAvatar
                        avatarUrl={turn.avatarUrl || undefined}
                        avatarBadge={badge || undefined}
                        runtime={turn.runtime || undefined}
                        title={turn.actorLabel}
                        isDark={isDark}
                        sizeClassName="h-4 w-4"
                        textClassName="text-[9px]"
                        className="shrink-0 rounded-[4px]"
                      />
                      <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
                        {turn.actorLabel}
                      </span>
                      <span
                        className={classNames(
                          "min-w-0 truncate text-[11.5px]",
                          turnError
                            ? "text-rose-600 dark:text-rose-400"
                            : turnAttention
                              ? "text-amber-700 dark:text-amber-300"
                              : "text-[var(--color-text-tertiary)]",
                        )}
                      >
                        {statusTextForTurn(turn, t)}
                      </span>
                      {turnElapsed ? (
                        <span className="shrink-0 text-[11px] tabular-nums text-[var(--color-text-tertiary)]">
                          {turnElapsed}
                        </span>
                      ) : null}
                      {turn.needsTerminalFallback ? (
                        <button
                          type="button"
                          onClick={() => onOpenRuntimeActor(turn.actorId)}
                          data-inline-live-terminal-btn
                          className={classNames(
                            "ml-auto inline-flex h-[20px] shrink-0 items-center gap-1 rounded-full border px-2 text-[10.5px] font-medium leading-none transition-colors active:scale-[0.98]",
                            turnError
                              ? "border-rose-500/30 bg-rose-500/10 text-rose-700 hover:bg-rose-500/15 dark:border-rose-400/30 dark:bg-rose-400/10 dark:text-rose-300 dark:hover:bg-rose-400/20"
                              : turnAttention
                                ? "border-amber-500/35 bg-amber-500/10 text-amber-700 hover:bg-amber-500/15 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300 dark:hover:bg-amber-400/20"
                                : "border-black/[0.08] bg-black/[0.03] text-[var(--color-text-secondary)] hover:border-black/[0.15] hover:bg-black/[0.06] hover:text-[var(--color-text-primary)] dark:border-white/[0.09] dark:bg-white/[0.04] dark:hover:border-white/[0.18] dark:hover:bg-white/[0.08]",
                          )}
                        >
                          <Terminal className="h-2.5 w-2.5 shrink-0 opacity-80" strokeWidth={1.8} />
                          <span>
                            {t("inlineLive.openTerminal", { defaultValue: "Open terminal" })}
                          </span>
                        </button>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            </SmoothDisclosure>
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

  const detailedTurns: InlineLiveActorTurn[] = [];
  const compactTurns: InlineLiveActorTurn[] = [];
  for (const turn of model.turns) {
    if (isDetailedLiveTurn(turn)) {
      detailedTurns.push(turn);
    } else {
      compactTurns.push(turn);
    }
  }
  const collapseCompactGroup = compactTurns.length >= 2;
  const fullTurns = collapseCompactGroup ? detailedTurns : model.turns;

  return (
    <div
      className="chat-reading-width animate-in fade-in-0 duration-150 ease-out motion-reduce:animate-none"
      aria-live="polite"
      data-inline-live-turn
    >
      {fullTurns.map((turn) => (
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
      {collapseCompactGroup ? (
        <CompactMultiTurnRow
          turns={compactTurns}
          nowMs={nowMs}
          isDark={isDark}
          onOpenRuntimeActor={onOpenRuntimeActor}
        />
      ) : null}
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
