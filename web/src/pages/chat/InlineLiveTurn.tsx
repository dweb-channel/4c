import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ChevronRight, Circle, ListChecks, Terminal } from "lucide-react";
import { useTranslation } from "react-i18next";

import { ActorAvatar } from "../../components/ActorAvatar";
import { LazyMarkdownRenderer } from "../../components/LazyMarkdownRenderer";
import { ActorAcpControls } from "../../components/headless/ActorAcpControls";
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

const RHYTHM_BAR_HEIGHTS = [5, 9, 6, 11, 8, 5];

/**
 * Coalesces rapid token deltas to ~48ms animation frames so live Markdown
 * grows smoothly in place without per-token layout thrash or flicker.
 */
function useSmoothedStreamText(rawText: string, intervalMs = 48): string {
  const [displayed, setDisplayed] = useState(rawText);
  const latestRef = useRef(rawText);
  const lastFlushMsRef = useRef(0);

  useEffect(() => {
    latestRef.current = rawText;
    if (!rawText) {
      setDisplayed("");
      lastFlushMsRef.current = 0;
      return;
    }
    const now = performance.now();
    const elapsed = now - lastFlushMsRef.current;
    if (lastFlushMsRef.current === 0 || elapsed >= intervalMs) {
      lastFlushMsRef.current = now;
      setDisplayed(rawText);
      return;
    }
    const timer = window.setTimeout(() => {
      lastFlushMsRef.current = performance.now();
      setDisplayed(latestRef.current);
    }, intervalMs - elapsed);
    return () => window.clearTimeout(timer);
  }, [rawText, intervalMs]);

  return displayed;
}

function statusTextForTurn(
  turn: InlineLiveActorTurn,
  t: (key: string, opts?: Record<string, unknown>) => string,
): string {
  if (turn.activeTool) return turn.activeTool.summary;
  const activePlan = turn.planSteps.find((step) => step.status === "in_progress");
  if (activePlan) return activePlan.content;
  switch (turn.statusKey) {
    case "thinking":
      return t("inlineLive.statusThinking", { defaultValue: "思考中" });
    case "queued":
      return t("inlineLive.statusQueued", { defaultValue: "排队等待处理" });
    case "waiting":
      return t("inlineLive.statusWaiting", { defaultValue: "等待输入或确认" });
    case "error":
      return t("inlineLive.statusError", { defaultValue: "运行遇到异常，可查看终端" });
    case "ptyPermission":
      return t("inlineLive.statusPtyPermission", { defaultValue: "等待终端权限确认" });
    case "ptyAuth":
      return t("inlineLive.statusPtyAuth", { defaultValue: "等待终端登录授权" });
    case "ptyQuestion":
      return t("inlineLive.statusPtyQuestion", { defaultValue: "等待终端输入" });
    case "ptyWorking":
      return t("inlineLive.statusPtyWorking", { defaultValue: "终端执行中" });
    case "working":
    default:
      return t("inlineLive.statusWorking", { defaultValue: "处理中" });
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
                  defaultValue: `${row.actorLabel} 已完成`,
                })
              : t("inlineLive.delegationSent", {
                  name: row.actorLabel,
                  defaultValue: `已派发 ${row.actorLabel}`,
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
      {expanded && (
        <div className="ml-6 mt-1 border-l border-[var(--color-border-secondary)] pl-3 text-xs leading-5 whitespace-pre-wrap text-[var(--color-text-secondary)]">
          {row.fullText}
        </div>
      )}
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
  const [detailsExpanded, setDetailsExpanded] = useState(false);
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
  const smoothedMarkdown = useSmoothedStreamText(rawMarkdown, 48);
  const hasDetails = completedCount > 0 || Boolean(turn.thoughtText);

  // Build the 1-line rhythm summary positioned identically to the settled WorkRhythmBar
  // so transition to the finalized MessageBubble produces zero vertical or horizontal shift.
  const rhythmHeadline = useMemo(() => {
    const parts: string[] = [];
    if (turn.activeTool) {
      parts.push(turn.activeTool.summary);
    } else if (rawMarkdown) {
      if (completedCount > 0) {
        const unique: string[] = [];
        for (const step of turn.completedTools) {
          if (step.kind === "commentary") continue;
          if (step.summary && !unique.includes(step.summary)) {
            unique.push(step.summary.length > 26 ? `${step.summary.slice(0, 25)}…` : step.summary);
          }
          if (unique.length >= 2) break;
        }
        if (unique.length > 0) parts.push(...unique);
        else parts.push(t("inlineLive.responding", { defaultValue: "生成回复中" }));
      } else {
        parts.push(t("inlineLive.responding", { defaultValue: "生成回复中" }));
      }
    } else if (turn.thoughtText && !turn.planSteps.length) {
      const snippet = turn.thoughtText.replace(/\s+/g, " ").trim();
      parts.push(snippet.length > 44 ? `${snippet.slice(0, 43)}…` : snippet);
    } else {
      parts.push(statusTextForTurn(turn, t));
    }
    if (elapsed) parts.push(elapsed);
    return parts.join(" · ");
  }, [completedCount, elapsed, rawMarkdown, t, turn]);

  return (
    <div data-message-row="true" className="pb-4">
      <div
        className="message-row lcd-row group"
        data-lcd-row
        data-lcd-accent={getActorAccentIndex(turn.actorId)}
        data-inline-live-actor={turn.actorId}
        data-inline-live-mode={turn.mode}
      >
        {/* Identical header geometry to MessageBubble (.lcd-row-head) */}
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
          {turn.needsTerminalFallback && (
            <button
              type="button"
              onClick={() => onOpenRuntimeActor(turn.actorId)}
              className="ml-1 inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11.5px] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-bg-hover)] hover:text-[var(--color-text-primary)]"
            >
              <Terminal className="h-3 w-3" />
              <span>{t("inlineLive.openTerminal", { defaultValue: "查看终端" })}</span>
            </button>
          )}
        </div>

        {/* Identical body indentation (margin-inline-start: 2rem) and content typography to MessageBubble */}
        <div className="lcd-row-body">
          <div className="lcd-row-content">
            {/* 1:1 counterpart of settled WorkRhythmBar: 6 micro 2px bars + quiet tabular summary */}
            <div className="mb-1.5" data-inline-live-rhythm>
              <button
                type="button"
                disabled={!hasDetails}
                onClick={() => hasDetails && setDetailsExpanded((prev) => !prev)}
                className={classNames(
                  "group/rhythm inline-flex max-w-full items-center gap-2 rounded-md py-0.5 text-left text-[11.5px] text-[var(--color-text-tertiary)] transition-colors",
                  hasDetails
                    ? "cursor-pointer hover:text-[var(--color-text-secondary)]"
                    : "cursor-default",
                )}
              >
                <span
                  aria-hidden="true"
                  className={classNames(
                    "inline-flex h-3 shrink-0 items-end gap-[2px] text-[var(--color-text-tertiary)]",
                    turn.phase !== "error" ? "workbench-rhythm-live" : "opacity-60",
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
                <span className="min-w-0 truncate tabular-nums">{rhythmHeadline}</span>
                {hasDetails ? (
                  detailsExpanded ? (
                    <ChevronDown className="h-3 w-3 shrink-0 opacity-70" />
                  ) : (
                    <ChevronRight className="h-3 w-3 shrink-0 opacity-60 transition-opacity group-hover/rhythm:opacity-90" />
                  )
                ) : null}
              </button>

              {detailsExpanded && hasDetails && (
                <div className="mt-1 ml-1 space-y-1.5 border-l border-[var(--color-border-primary)] pl-2.5 text-[11.5px] text-[var(--color-text-secondary)]">
                  {turn.thoughtText && (
                    <div
                      className="whitespace-pre-wrap leading-5 text-[var(--color-text-tertiary)]"
                      data-inline-live-thought
                    >
                      {turn.thoughtText}
                    </div>
                  )}
                  {completedCount > 0 && (
                    <ul className="space-y-1" data-inline-live-tools>
                      {turn.completedTools.map((step) => (
                        <li key={step.id} className="leading-5">
                          <span>{step.summary}</span>
                          {step.detail && step.detail !== step.summary && (
                            <span className="ml-1.5 font-mono text-[11px] text-[var(--color-text-tertiary)]">
                              {step.detail}
                            </span>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              )}
            </div>

            {/* Native ACP plan checklist (clean static typography, no shimmer sweep) */}
            {turn.planSteps.length > 0 && (
              <div
                className="mb-2 rounded-lg border border-[var(--color-border-secondary)]/70 bg-[var(--color-bg-secondary)]/45 px-3 py-2 text-xs"
                data-inline-live-plan
              >
                <div className="mb-1.5 flex items-center gap-1.5 font-medium text-[var(--color-text-secondary)]">
                  <ListChecks className="h-3.5 w-3.5 shrink-0 text-[var(--color-text-tertiary)]" />
                  <span>
                    {t("inlineLive.planProgress", {
                      done: completedPlanCount,
                      total: turn.planSteps.length,
                      defaultValue: `执行计划 · ${completedPlanCount}/${turn.planSteps.length}`,
                    })}
                  </span>
                </div>
                <ul className="space-y-1">
                  {turn.planSteps.map((step, idx) => (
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

            {/* Live Markdown body: identical renderer, width, font-size, and spacing as settled MessageBubble */}
            {smoothedMarkdown ? (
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
            ) : null}

            {/* Inline ACP permission / interaction confirmation when blocked */}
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
