import {
  AlertDialog,
  AlertDialogBackdrop,
  AlertDialogClose,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@ui-sdk/react/alert-dialog";
import { useEffect, useRef } from "react";
import type { TFunction } from "i18next";
import type {
  AssistantVoiceAskFeedback,
  AssistantVoiceDocument,
  SecretaryTaskSummary,
} from "../../../types";
import { MessageSquareQuoteIcon, TrashIcon } from "../../../components/Icons";
import { LazyMarkdownRenderer } from "../../../components/LazyMarkdownRenderer";
import { classNames } from "../../../utils/classNames";
import { SecretaryTaskRow } from "./SecretaryTaskRow";
import { secretaryTaskNeedsAttention, secretaryTaskRunning } from "./secretaryTaskLineModel";
import { voiceAskStatusTone } from "./voiceAskStatus";
import type { SecretaryTasksController } from "./useSecretaryTasks";

function askStatusBadgeClass(tone: string): string {
  if (tone === "error") {
    return "bg-rose-500/12 text-rose-700 dark:bg-rose-500/20 dark:text-rose-200";
  }
  if (tone === "warning") {
    return "bg-amber-500/12 text-amber-800 dark:bg-amber-400/15 dark:text-amber-200";
  }
  if (tone === "active") {
    return "bg-[var(--color-accent-primary)]/12 text-[var(--color-accent-primary)]";
  }
  if (tone === "success") {
    return "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-200";
  }
  return "bg-[var(--color-bg-tertiary)] text-[var(--color-text-secondary)]";
}

type AskItemView = { item: AssistantVoiceAskFeedback; sortAt: number; status: string };

export function VoiceAskThread({
  items,
  isDark,
  t,
  documents,
  documentKey,
  tasks,
  statusLabel,
  formatTime,
  formatFullTime,
  onOpenDocument,
  onFollowUp,
  onCopyReply,
  onShowExecution,
  onClear,
  clearing,
}: {
  items: AskItemView[];
  isDark: boolean;
  t: TFunction;
  documents: AssistantVoiceDocument[];
  documentKey: (document: AssistantVoiceDocument) => string;
  tasks: SecretaryTasksController;
  statusLabel: (status: string) => string;
  formatTime: (value: number) => string;
  formatFullTime: (value: number) => string;
  onOpenDocument: (document: AssistantVoiceDocument) => void;
  onFollowUp: (item: AssistantVoiceAskFeedback) => void;
  onCopyReply: (item: AssistantVoiceAskFeedback) => void;
  onShowExecution: (task: SecretaryTaskSummary) => void;
  onClear: () => void;
  clearing: boolean;
}) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const lastId = items[items.length - 1]?.item.request_id || "";
  useEffect(() => {
    const node = scrollRef.current;
    if (node && lastId) node.scrollTop = node.scrollHeight;
  }, [lastId]);
  const taskFor = (requestId: string) =>
    tasks.tasks.find((task) => task.target.request_id === requestId && !task.superseded_by);
  const linkClassName = (enabled: boolean) =>
    classNames(
      "max-w-full truncate rounded-full border px-2.5 py-0.5 text-xs transition-colors disabled:cursor-default disabled:opacity-70",
      enabled
        ? "border-[var(--lcd-link)]/40 bg-[var(--color-bg-secondary)] text-[var(--lcd-link)] hover:bg-[var(--color-bg-tertiary)]"
        : "border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/60 text-[var(--color-text-muted)]",
    );
  const smallButton =
    "inline-flex min-h-7 items-center gap-1 rounded-lg px-2.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-bg-tertiary)] hover:text-[var(--color-text-primary)] disabled:pointer-events-none disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]";

  return (
    <section
      data-voice-ask-thread
      className="flex min-h-0 flex-1 flex-col"
      aria-label={t("voiceSecretaryPanelViewAsk")}
    >
      <h3 className="sr-only">{t("voiceSecretaryPanelViewAsk")}</h3>
      <div
        className={classNames(
          "shrink-0 items-center justify-between gap-2 border-b border-[var(--glass-border-subtle)] pb-2.5",
          items.length ? "mb-3 flex" : "hidden",
        )}
      >
        <span className="text-xs text-[var(--color-text-muted)] tabular-nums">
          {t("voiceSecretaryTranscriptCount", {
            count: items.length,
            defaultValue: "{{count}} entries",
          })}
        </span>
        {items.length ? (
          <AlertDialog
            onOpenChange={(open, details) => {
              if (!open && details.returnValue === "confirm") {
                onClear();
              }
            }}
          >
            <AlertDialogTrigger
              type="button"
              data-lcd-key
              data-voice-clear-requests
              disabled={clearing}
              className={classNames(
                smallButton,
                "hover:bg-rose-500/10 hover:text-rose-600 dark:hover:text-rose-300",
              )}
              title={t("voiceSecretaryClearRequestsTitle")}
            >
              <TrashIcon size={13} aria-hidden="true" />
              {clearing ? t("voiceSecretaryClearingRequests") : t("voiceSecretaryClearRequests")}
            </AlertDialogTrigger>
            <AlertDialogBackdrop className="fixed inset-0 bg-black/40 backdrop-blur-[1px] transition-opacity duration-150 data-starting-style:opacity-0 data-ending-style:opacity-0" />
            <AlertDialogContent
              data-voice-clear-requests-dialog
              className="glass-modal fixed left-1/2 top-1/2 w-[min(24rem,calc(100vw-2rem))] -translate-x-1/2 -translate-y-1/2 rounded-2xl border border-[var(--glass-panel-border)] bg-[var(--color-bg-primary)] p-5 shadow-xl transition-[opacity,scale] duration-150 data-starting-style:scale-96 data-starting-style:opacity-0 data-ending-style:scale-96 data-ending-style:opacity-0"
            >
              <AlertDialogTitle className="text-base font-semibold text-[var(--color-text-primary)]">
                {t("voiceSecretaryClearRequestsConfirmTitle", {
                  defaultValue: "Clear request history?",
                })}
              </AlertDialogTitle>
              <AlertDialogDescription className="mt-2 text-sm leading-6 text-[var(--color-text-secondary)]">
                {t("voiceSecretaryClearRequestsConfirmDescription", {
                  count: items.length,
                  defaultValue:
                    "This will clear {{count}} visible requests and replies from this list. New replies will still appear here.",
                })}
              </AlertDialogDescription>
              <div className="mt-5 flex items-center justify-end gap-2">
                <AlertDialogClose
                  type="button"
                  className="inline-flex min-h-9 items-center justify-center rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] px-3.5 text-sm font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-bg-tertiary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                >
                  {t("voiceSecretaryClearTranscriptCancel", { defaultValue: "Cancel" })}
                </AlertDialogClose>
                <AlertDialogClose
                  type="button"
                  value="confirm"
                  data-voice-clear-requests-confirm
                  className="inline-flex min-h-9 items-center justify-center rounded-lg bg-rose-600 px-3.5 text-sm font-semibold text-white transition-colors hover:bg-rose-700 focus-visible:outline-2 focus-visible:outline-rose-500 dark:bg-rose-500 dark:hover:bg-rose-600"
                >
                  {t("voiceSecretaryClearRequestsConfirmAction", { defaultValue: "Clear history" })}
                </AlertDialogClose>
              </div>
            </AlertDialogContent>
          </AlertDialog>
        ) : null}
      </div>
      {tasks.error ? (
        <div
          role="alert"
          data-status-tone="error"
          className="mb-3 rounded-xl border border-rose-500/20 bg-rose-500/[0.05] px-3 py-2 text-xs text-rose-600 dark:border-rose-400/25 dark:text-rose-300"
        >
          {tasks.error}
        </div>
      ) : null}
      <div
        ref={scrollRef}
        data-voice-ask-scroll
        className="min-h-0 flex-1 space-y-3 overflow-y-auto scrollbar-subtle pr-1 [scrollbar-gutter:stable]"
      >
        {!items.length ? (
          <div className="flex h-full min-h-40 flex-col items-center justify-center px-6 text-center">
            <div className="flex h-11 w-11 items-center justify-center rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] text-[var(--color-text-tertiary)]">
              <MessageSquareQuoteIcon size={22} aria-hidden="true" />
            </div>
            <p className="mt-3.5 max-w-md text-sm leading-6 text-[var(--color-text-muted)]">
              {t("voiceSecretaryAskEmpty")}
            </p>
          </div>
        ) : null}
        {items.map(({ item, sortAt, status }) => {
          const question = String(item.request_text || item.request_preview || "").trim();
          const reply = String(item.reply_text || "").trim();
          const sourceSummary = String(item.source_summary || "").trim();
          const checkedAtMs = item.checked_at ? Date.parse(item.checked_at) : NaN;
          const sourceUrls = (item.source_urls || [])
            .map((url) => String(url || "").trim())
            .filter((url, index, urls) => url && urls.indexOf(url) === index);
          const artifactPaths = [item.document_path, ...(item.artifact_paths || [])]
            .map((path) => String(path || "").trim())
            .filter((path, index, paths) => path && paths.indexOf(path) === index);
          const task = taskFor(item.request_id);
          const timeLabel = formatTime(sortAt);
          const tone = (status && voiceAskStatusTone(status)) || "neutral";
          const hasFooterActions = Boolean(
            reply ||
            status === "needs_user" ||
            (task && secretaryTaskRunning(task)) ||
            (task && !secretaryTaskNeedsAttention(task) && !task.receipt?.output.handoff_text),
          );
          return (
            <article
              key={item.request_id}
              data-voice-ask-item={item.request_id}
              className="rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-4 py-3.5 transition-colors"
            >
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <span
                  data-voice-ask-status
                  data-status-tone={tone}
                  className={classNames(
                    "inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-medium leading-none",
                    askStatusBadgeClass(tone),
                  )}
                >
                  {status ? statusLabel(status) : t("voiceSecretaryReplyReadyShort")}
                </span>
                <span className="flex min-w-0 items-center gap-1.5 text-[11px] text-[var(--color-text-muted)]">
                  {item.handoff_target ? (
                    <span className="min-w-0 truncate">{item.handoff_target}</span>
                  ) : null}
                  {timeLabel ? (
                    <time
                      className="shrink-0 tabular-nums"
                      dateTime={new Date(sortAt).toISOString()}
                      title={formatFullTime(sortAt)}
                    >
                      {timeLabel}
                    </time>
                  ) : null}
                </span>
              </div>
              {question ? (
                <p className="mt-2.5 whitespace-pre-wrap break-words text-sm font-medium leading-6 text-[var(--color-text-primary)]">
                  {question}
                </p>
              ) : null}
              {reply ? (
                <div className="mt-2.5 rounded-lg border border-[var(--glass-border-subtle)]/70 bg-[var(--color-bg-secondary)]/45 px-3 py-2.5 text-sm leading-6 text-[var(--color-text-primary)]">
                  <LazyMarkdownRenderer
                    content={reply}
                    isDark={isDark}
                    className="max-w-full break-words [overflow-wrap:anywhere] [&_p]:my-1 [&_li]:my-0.5 [&_pre]:my-2"
                    fallback={<div className="whitespace-pre-wrap break-words">{reply}</div>}
                  />
                </div>
              ) : null}
              {artifactPaths.length ? (
                <div className="mt-2.5 flex min-w-0 flex-wrap gap-1.5">
                  {artifactPaths.map((path) => {
                    const linked =
                      documents.find(
                        (document) =>
                          documentKey(document) === path ||
                          String(document.document_path || document.workspace_path || "").trim() ===
                            path,
                      ) || null;
                    return (
                      <button
                        key={path}
                        type="button"
                        data-voice-document-link={path}
                        disabled={!linked}
                        onClick={() => linked && onOpenDocument(linked)}
                        className={linkClassName(!!linked)}
                        title={linked ? t("voiceSecretaryOpenLinkedDocument") : path}
                      >
                        {path}
                      </button>
                    );
                  })}
                </div>
              ) : null}
              {sourceSummary || Number.isFinite(checkedAtMs) || sourceUrls.length ? (
                <div className="mt-2.5 rounded-lg border border-[var(--glass-border-subtle)]/70 bg-[var(--color-bg-secondary)]/60 px-3 py-2 text-xs leading-5 text-[var(--color-text-secondary)]">
                  <div className="font-semibold text-[var(--color-text-muted)]">
                    {t("voiceSecretarySourcesLabel")}
                  </div>
                  {sourceSummary ? (
                    <div className="mt-0.5 whitespace-pre-wrap break-words">{sourceSummary}</div>
                  ) : null}
                  {Number.isFinite(checkedAtMs) ? (
                    <div
                      className="mt-0.5 text-[11px] text-[var(--color-text-muted)]"
                      title={formatFullTime(checkedAtMs)}
                    >
                      {t("voiceSecretaryCheckedAtLabel")}: {formatTime(checkedAtMs)}
                    </div>
                  ) : null}
                  {sourceUrls.length ? (
                    <div className="mt-1.5 flex min-w-0 flex-wrap gap-1.5">
                      {sourceUrls.map((url) => (
                        <a
                          key={url}
                          data-voice-source-link
                          href={url}
                          target="_blank"
                          rel="noreferrer"
                          className="max-w-full truncate rounded-full border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 text-[11px] text-cyan-700 transition-colors hover:bg-[var(--color-bg-tertiary)] dark:text-cyan-200"
                          title={url}
                        >
                          {url.replace(/^https?:\/\//i, "")}
                        </a>
                      ))}
                    </div>
                  ) : null}
                </div>
              ) : null}
              {task && (secretaryTaskNeedsAttention(task) || task.receipt?.output.handoff_text) ? (
                <div className="mt-2.5 border-t border-[var(--glass-border-subtle)]/70 pt-1">
                  <SecretaryTaskRow
                    task={task}
                    controller={tasks}
                    isDark={isDark}
                    open
                    onShowExecution={onShowExecution}
                  />
                </div>
              ) : null}
              {hasFooterActions ? (
                <div className="mt-2.5 flex flex-wrap items-center gap-1 border-t border-[var(--glass-border-subtle)]/70 pt-2">
                  {reply ? (
                    <button
                      type="button"
                      className={smallButton}
                      data-lcd-key
                      onClick={() => onCopyReply(item)}
                    >
                      {t("copy")}
                    </button>
                  ) : null}
                  {reply || status === "needs_user" ? (
                    <button
                      type="button"
                      className={smallButton}
                      data-lcd-key
                      onClick={() => onFollowUp(item)}
                    >
                      {t("voiceSecretaryFollowUp")}
                    </button>
                  ) : null}
                  {task && secretaryTaskRunning(task) ? (
                    <button
                      type="button"
                      className={smallButton}
                      data-lcd-key
                      disabled={!!tasks.busy}
                      onClick={() => void tasks.act(task, "cancel")}
                    >
                      {t("settings:voiceSettings.cancelTask")}
                    </button>
                  ) : null}
                  {task &&
                  !secretaryTaskNeedsAttention(task) &&
                  !task.receipt?.output.handoff_text ? (
                    <button
                      type="button"
                      className={smallButton}
                      data-lcd-key
                      onClick={() => onShowExecution(task)}
                    >
                      {t("settings:voiceSettings.viewExecution")}
                    </button>
                  ) : null}
                </div>
              ) : null}
            </article>
          );
        })}
      </div>
    </section>
  );
}
