import { lazy, Suspense, useCallback } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDownIcon } from "../../../components/Icons";
import { Button } from "../../../components/ui/button";
import { LazyMarkdownRenderer } from "../../../components/LazyMarkdownRenderer";
import { getSecretaryTerminalWebSocketUrl } from "../../../services/api";
import { RUNTIME_INFO, type SecretaryTaskSummary } from "../../../types";
import { classNames } from "../../../utils/classNames";
import { SecretaryTaskRow } from "./SecretaryTaskRow";
import { secretaryTaskRunning } from "./secretaryTaskLineModel";
import {
  secretaryTaskOutcome,
  secretaryTaskPhaseBadgeClass,
  secretaryTaskSubject,
  secretaryTaskTime,
} from "./secretaryTaskPresentation";
import type { SecretaryTasksController } from "./useSecretaryTasks";

const NativeSessionTerminal = lazy(() =>
  import("../../../features/voice/NativeSessionTerminal").then((module) => ({
    default: module.NativeSessionTerminal,
  })),
);

export function SecretaryTaskStage({
  task,
  active,
  isDark,
  controller,
  onOpenTarget,
  documentTitle,
}: {
  documentTitle?: string;
  task: SecretaryTaskSummary | undefined;
  active: boolean;
  isDark: boolean;
  controller: SecretaryTasksController;
  onOpenTarget?: (task: SecretaryTaskSummary) => void;
}) {
  const { t, i18n } = useTranslation("settings");
  const execution = task?.execution;
  const generation = execution?.generation || "";
  const buildWebSocketUrl = useCallback(
    (query: string) => getSecretaryTerminalWebSocketUrl(generation, query),
    [generation],
  );
  if (!task)
    return (
      <p role="status" className="p-4 text-sm text-[var(--color-text-muted)]">
        {t("voiceSettings.executionEmpty")}
      </p>
    );

  const running = secretaryTaskRunning(task);
  const runtime = execution?.runtime;
  const runtimeLabel = runtime ? RUNTIME_INFO[runtime]?.label || runtime : "";
  const result = task.receipt?.output.reply_text || task.receipt?.output.draft_text;
  const outcome = secretaryTaskOutcome(task);
  const subject = secretaryTaskSubject(task, documentTitle);
  const nativeTerminal = execution?.native_terminal && running;
  return (
    <section
      data-secretary-stage
      className="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto scrollbar-subtle pr-0.5"
    >
      <header className="flex shrink-0 flex-wrap items-start justify-between gap-3 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/60 p-4">
        <div className="min-w-0 flex-1">
          <p
            role="status"
            className="mb-1.5 flex flex-wrap items-center gap-2 text-xs leading-5 text-[var(--color-text-secondary)]"
          >
            <span className="font-medium">{t(`voiceSettings.kinds.${task.target.kind}`)}</span>
            <span
              className={classNames(
                "rounded-full px-2 py-0.5 text-[11px] font-medium leading-none",
                secretaryTaskPhaseBadgeClass(task),
              )}
            >
              {t(
                task.cancellation_reason === "shutdown"
                  ? "voiceSettings.interrupted"
                  : `voiceSettings.phases.${task.phase}`,
              )}
            </span>
          </p>
          <h4
            className="line-clamp-2 break-words text-base font-semibold text-[var(--color-text-primary)]"
            title={subject}
          >
            {subject || t(`voiceSettings.kinds.${task.target.kind}`)}
          </h4>
          <p className="mt-1.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs leading-5 text-[var(--color-text-muted)]">
            <span>{t(`voiceSettings.destination.${task.target.kind}`)}</span>
            <span aria-hidden="true">·</span>
            <time dateTime={task.created_at} className="tabular-nums">
              {secretaryTaskTime(task, i18n?.language)}
            </time>
            {runtimeLabel && (
              <>
                <span aria-hidden="true">·</span>
                <span>{runtimeLabel}</span>
              </>
            )}
          </p>
          {task.target.document_path && (
            <p className="mt-1 break-words font-mono text-[11px] text-[var(--color-text-muted)]">
              {task.target.document_path}
            </p>
          )}
        </div>
        {running && (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            className="h-8 px-3 text-xs"
            disabled={!!controller.busy}
            onClick={() => void controller.act(task, "cancel")}
          >
            {t("voiceSettings.cancelTask")}
          </Button>
        )}
      </header>
      {execution?.activity && running && (
        <div
          role="status"
          className="flex shrink-0 items-center gap-2 rounded-xl border border-[var(--glass-panel-border)] bg-[var(--color-bg-secondary)]/50 px-3 py-2 text-xs text-[var(--color-text-secondary)]"
        >
          <span
            aria-hidden="true"
            className="h-2 w-2 shrink-0 animate-pulse rounded-full bg-[var(--color-accent-primary)]"
          />
          <span className="min-w-0 break-words">{execution.activity}</span>
        </div>
      )}
      {nativeTerminal ? (
        <div
          className="min-h-[12rem] flex-1 overflow-hidden rounded-xl border border-[var(--glass-border-subtle)] shadow-sm"
          data-secretary-native-terminal
        >
          <Suspense
            fallback={
              <p role="status" className="p-4 text-sm text-[var(--color-text-muted)]">
                {t("common:loading")}
              </p>
            }
          >
            <NativeSessionTerminal
              generation={generation}
              scopeId="voice-secretary"
              runtime={runtime}
              isVisible={active}
              buildWebSocketUrl={buildWebSocketUrl}
              lifecycleHint={t("voiceSettings.resident.terminalHint")}
              rejectedHint={t("voiceSettings.terminalRejected")}
              reconnectHint={t("voiceSettings.terminalReconnectHint")}
            />
          </Suspense>
        </div>
      ) : (
        <div
          data-secretary-progress
          className="shrink-0 space-y-3 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] p-4 text-sm leading-6"
        >
          {running ? (
            <>
              <p className="text-xs text-[var(--color-text-muted)]">
                {t(execution ? "voiceSettings.acpProgressHint" : "voiceSettings.executionWaiting")}
              </p>
              {execution?.progress && (
                <div className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-text-primary)]">
                  {execution.progress}
                </div>
              )}
            </>
          ) : (
            <>
              {outcome && (
                <p role="status" className="text-xs font-medium text-[var(--color-text-secondary)]">
                  {t(`voiceSettings.outcome.${outcome}`)}
                </p>
              )}
              {task.phase === "done" && result && (
                <div className="rounded-lg border border-[var(--glass-border-subtle)]/70 bg-[var(--color-bg-secondary)]/40 px-3.5 py-3">
                  <LazyMarkdownRenderer content={result} isDark={isDark} />
                </div>
              )}
              <SecretaryTaskRow task={task} controller={controller} isDark={isDark} embedded />
              {onOpenTarget || (result && task.phase === "done") ? (
                <div className="flex flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)]/70 pt-3">
                  {onOpenTarget && (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      className="h-8 px-3 text-xs"
                      onClick={() => onOpenTarget(task)}
                    >
                      {t(`voiceSettings.openTarget.${task.target.kind}`)}
                    </Button>
                  )}
                  {result && task.phase === "done" && (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      className="h-8 px-2.5 text-xs"
                      onClick={() => controller.copyCandidate(result)}
                    >
                      {t("common:copy")}
                    </Button>
                  )}
                </div>
              ) : null}
            </>
          )}
        </div>
      )}
      <details className="group shrink-0 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/40 px-3.5 text-xs leading-5 text-[var(--color-text-muted)]">
        <summary className="flex cursor-pointer list-none items-center gap-1.5 py-2.5 font-medium text-[var(--color-text-secondary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] [&::-webkit-details-marker]:hidden">
          <ChevronDownIcon
            size={13}
            aria-hidden="true"
            className="shrink-0 -rotate-90 text-[var(--color-text-muted)] transition-transform duration-150 group-open:rotate-0"
          />
          {t("voiceSettings.technicalDetails")}
        </summary>
        <dl className="space-y-1.5 border-t border-[var(--glass-border-subtle)]/70 py-2.5 font-mono text-[11px] break-all">
          <div>
            <dt className="inline font-sans text-[var(--color-text-muted)]">
              {t("voiceSettings.taskId")}:{" "}
            </dt>
            <dd className="inline text-[var(--color-text-secondary)]">{task.task_id}</dd>
          </div>
          {task.target.scope_key && (
            <div>
              <dt className="inline font-sans text-[var(--color-text-muted)]">
                {t("voiceSettings.workspaceId")}:{" "}
              </dt>
              <dd className="inline text-[var(--color-text-secondary)]">{task.target.scope_key}</dd>
            </div>
          )}
          {task.target.request_id && (
            <div>
              <dt className="inline font-sans text-[var(--color-text-muted)]">
                {t("voiceSettings.requestId")}:{" "}
              </dt>
              <dd className="inline text-[var(--color-text-secondary)]">
                {task.target.request_id}
              </dd>
            </div>
          )}
        </dl>
      </details>
    </section>
  );
}
