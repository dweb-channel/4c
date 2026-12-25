import { useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import {
  formatAttachmentsTooLargeError,
  formatFolderAttachmentsError,
} from "../../hooks/useDragDrop";
import { CHET_MAX_ATTACHMENTS, type ChetStartProblem } from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useChetDomId, useChetName, useChetScope } from "./chetScope";
import { useVoiceViewedChetResults } from "../codexVoice/useVoiceViewedMessages";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";
import { ChetComposer } from "./ChetComposer";
import { ChetLifecycleKey, ChetStopWorkButton } from "./ChetLifecycleKey";
import {
  chetConfirmationGeneration,
  chetDimTipKey,
  chetLifecycleNoteKey,
  chetMasked,
  chetPause,
} from "./chetLifecycle";
import { ChetStoppedMask } from "./ChetStoppedMask";
import { ChetTimeline } from "./ChetTimelineView";
import { savedTurnsNotYetLoaded } from "./chetTimeline";
import type { ChetConversation, ChetLifecycleFailure } from "./useChetConversation";
import { chetHermesFailureText, chetHermesProblemText } from "./chetHermesProblemText";
import { hasDragTransferFiles } from "./chetDraftAttachments";
import { isChetNetworkError } from "./chetText";

/** Keep cancellation by the work, even when the Activity pane is out of sight. */
export function ChetConversationPane({
  controller,
  chet,
  isDark,
  visible,
  desktopActivity,
  activityError,
  suppressNetworkReadErrors = false,
  linkedGroupIds = [],
  onReviewRecovery,
  onOpenGroup,
  onOpenGroupMessage,
  onBringToTerminal,
}: {
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  isDark: boolean;
  visible: boolean;
  /** Narrow screens switch tabs instead. */
  desktopActivity?: "open" | "closed";
  activityError?: string;
  /** True when ChetWorkspace already shows the unified top read-failure banner with Retry. */
  suppressNetworkReadErrors?: boolean;
  /** Validated IDs of Groups currently pinned to this Chet, counted toward the per-message limit. */
  linkedGroupIds?: readonly string[];
  onReviewRecovery(owners: ProcessRecoveryOwner[]): void;
  /** Opens a local Working Group when a @group chip is clicked. */
  onOpenGroup?: (groupId: string) => void;
  /** Opens a message in its Group; without it, Group messages offer no way there. */
  onOpenGroupMessage?: (groupId: string, eventId: string) => void;
  /** Brings a command from an answer to a Group terminal; absent where none can open. */
  onBringToTerminal?: (command: string, groupId: string | null) => void;
}) {
  const { t } = useTranslation(["modals", "chat"]);
  const paneRef = useRef<HTMLElement | null>(null);
  const dragDepthRef = useRef(0);
  const [dropActive, setDropActive] = useState(false);
  const name = useChetName();
  const domId = useChetDomId();
  const fileFormatters = useMemo(
    () => ({
      folders: (folders: File[]) => formatFolderAttachmentsError(folders),
      tooLarge: (tooLarge: File[]) => formatAttachmentsTooLargeError(tooLarge),
      overflow: (skipped: number) =>
        t("modals:chet.composer.maxAttachments", { max: CHET_MAX_ATTACHMENTS, skipped }),
    }),
    [t],
  );
  // Only the first Chet has voice, whose notifications skip what was read here.
  useVoiceViewedChetResults(paneRef, !useChetScope());
  const hasUnknownSend = chet.items.some(
    (item) => item.kind === "request" && item.state === "send_unknown",
  );
  const startNotice = (problem: ChetStartProblem | null | undefined): string => {
    if (!problem) return "";
    if (isAcpAuthenticationCode(problem.code)) return t(`common:daemonErrors.${problem.code}`);
    switch (problem.code) {
      case "claude_workspace_untrusted":
        return t("chet.startUntrusted", { workspace: problem.workspace });
      case "hermes_mcp_entry_conflict":
      case "hermes_profile_unavailable":
      case "hermes_cli_missing":
      case "hermes_setup_required":
      case "hermes_gateway_unavailable":
      case "hermes_start_failed":
        return chetHermesProblemText(t, problem.code);
      case "runtime_retired":
        return t(`common:daemonErrors.${problem.code}`);
      case "start_timeout":
        return t("chet.startTimeout");
      case "start_failed":
        return t("chet.startFailed");
    }
  };
  // Only when the earlier session refuses to resume and nothing holds Chet: no session, no call,
  // no lifecycle change under way. The host checks the token again.
  const freshStartToken =
    chet.status?.fresh_start_token &&
    !chet.status.generation &&
    !chet.status.owner_busy &&
    !chet.lifecycleAction &&
    !controller.call
      ? chet.status.fresh_start_token
      : null;
  const startNewSession = () => {
    if (!freshStartToken || !window.confirm(t("chet.newSessionStartConfirm", { name }))) return;
    void chet.startNewChet(freshStartToken);
  };
  const historyNotice = chet.historyError
    ? isChetNetworkError("", chet.historyError)
      ? suppressNetworkReadErrors
        ? ""
        : t("codexVoiceStatusStaleLabel")
      : t("chet.historyUnavailable", { error: chet.historyError })
    : "";
  const statusNotice = chet.statusError
    ? isChetNetworkError(chet.statusError.code, chet.statusError.message)
      ? suppressNetworkReadErrors
        ? ""
        : t("codexVoiceStatusStaleLabel")
      : statusFailureText(t, chet.statusError)
    : "";
  const notices = Array.from(
    new Set(
      [
        chetConfirmationGeneration(chet.status) ? "" : startNotice(chet.status?.start_problem),
        activityError,
        freshStartToken ? t("chet.resumeRefused") : "",
        chet.status?.history_write_failed ? t("chet.writeFailed") : "",
        historyNotice,
        statusNotice,
        chet.lifecycleError ? lifecycleFailureText(t, chet.lifecycleError) : "",
      ].filter(Boolean),
    ),
  );
  const pause = chetPause(chet.lifecycle);
  const masked = chetMasked(chet);
  const canAcceptDrop = !masked && !chet.uploading;
  return (
    <section
      ref={paneRef}
      className={`${visible ? "flex" : "hidden"} relative min-h-0 min-w-0 flex-col`}
      id={domId("codex-voice-conversation-pane")}
      aria-label={t("chet.conversation")}
      onDragEnter={(event) => {
        if (!hasDragTransferFiles(event.dataTransfer)) return;
        event.preventDefault();
        event.stopPropagation();
        if (!canAcceptDrop) {
          if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
          dragDepthRef.current = 0;
          setDropActive(false);
          return;
        }
        dragDepthRef.current += 1;
        setDropActive(true);
      }}
      onDragOver={(event) => {
        if (!hasDragTransferFiles(event.dataTransfer)) return;
        event.preventDefault();
        event.stopPropagation();
        if (event.dataTransfer) {
          event.dataTransfer.dropEffect = canAcceptDrop ? "copy" : "none";
        }
      }}
      onDragLeave={(event) => {
        if (!hasDragTransferFiles(event.dataTransfer)) return;
        event.stopPropagation();
        dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
        if (dragDepthRef.current === 0) setDropActive(false);
      }}
      onDrop={(event) => {
        if (!hasDragTransferFiles(event.dataTransfer)) return;
        event.preventDefault();
        event.stopPropagation();
        dragDepthRef.current = 0;
        setDropActive(false);
        if (!canAcceptDrop) return;
        const dropped = Array.from(event.dataTransfer?.files || []);
        if (dropped.length > 0) void chet.appendFiles(dropped, fileFormatters);
      }}
    >
      {/* Above the scrolling timeline, so a reader at its end still sees them. */}
      {notices.length ? (
        <div
          role="status"
          className="flex-none border-b border-[var(--glass-border-subtle)] px-4 py-2 sm:px-6"
        >
          <SettingsNotice
            tone="warning"
            action={
              freshStartToken ? (
                <Button type="button" variant="outline" size="sm" onClick={startNewSession}>
                  {t("chet.newSessionStart")}
                </Button>
              ) : undefined
            }
          >
            <div className="space-y-1 break-words">
              {notices.map((notice) => (
                <p key={notice} className="whitespace-pre-line">
                  {notice}
                </p>
              ))}
            </div>
          </SettingsNotice>
        </div>
      ) : null}
      <div className="relative flex min-h-0 flex-1 flex-col">
        <ChetTimeline
          items={chet.items}
          briefings={chet.personal.data?.briefings}
          liveTurns={savedTurnsNotYetLoaded(chet.items, controller.conversation)}
          liveCallId={controller.call?.generation ?? null}
          loaded={chet.loaded}
          hasOlder={chet.hasOlder}
          loadingOlder={chet.loadingOlder}
          onLoadOlder={chet.loadOlder}
          isDark={isDark}
          onOpenGroup={onOpenGroup}
          onOpenGroupMessage={onOpenGroupMessage}
          onBringToTerminal={onBringToTerminal}
          notices={
            chet.skipped ? (
              <p className="text-xs text-[var(--color-text-muted)]">
                {t("chet.skipped", { count: chet.skipped })}
              </p>
            ) : null
          }
          actions={{
            problems: chet.problems,
            storageAvailable: chet.storageAvailable,
            sendAgainDisabled: hasUnknownSend,
            resentIds: chet.resentIds,
            onSendAgain: chet.sendAgain,
            onRetry: chet.retry,
            onPutBack: chet.putBack,
            onDismiss: chet.dismiss,
            onReviewRecovery,
          }}
        />
        {!pause && controller.analystWorking && desktopActivity !== "open" ? (
          <div
            className="flex flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 py-1.5 text-xs text-[var(--color-text-muted)]"
            data-chet-working
          >
            <span
              aria-hidden="true"
              data-status-dot="active"
              data-status-motion="working"
              className="h-2 w-2 flex-none rounded-full bg-emerald-400"
            />
            <span>{t("chet.assistantWorking", { name })}</span>
            <ChetStopWorkButton controller={controller} className="ml-auto !min-h-8" />
          </div>
        ) : null}
        {/* Covered: the draft stays, but nothing here can be typed or sent. */}
        <div inert={masked}>
          <ChetComposer
            draft={chet.draft}
            groupTokens={chet.groupTokens}
            linkedGroupIds={linkedGroupIds}
            files={chet.files}
            uploading={chet.uploading}
            onCancelUpload={chet.cancelUpload}
            attachmentNotice={chet.attachmentNotice}
            storageAvailable={chet.storageAvailable}
            problem={chet.composerProblem}
            duplicateRisk={chet.duplicateRisk}
            onText={chet.setText}
            onGroupTokens={chet.setGroupTokens}
            onAppendFiles={chet.appendFiles}
            onRemoveFile={chet.removeFile}
            onDismissAttachmentNotice={() => chet.setAttachmentNotice("")}
            onSend={() => void chet.send()}
            onSendWithoutLinkedGroups={() => void chet.send({ allowUnloadedLinkedGroups: true })}
            onRetryLinkedGroups={() => void chet.linkedGroups.refresh()}
            onDismissProblem={chet.clearComposerProblem}
            onReviewRecovery={onReviewRecovery}
            pausedNotice={
              pause && !masked && chetLifecycleNoteKey(chet.lifecycle)
                ? {
                    text: t(chetLifecycleNoteKey(chet.lifecycle)),
                    warning: pause !== "stopped",
                    action:
                      pause === "stopped" ? null : (
                        <ChetLifecycleKey chet={chet} variant="outline" />
                      ),
                  }
                : undefined
            }
            sendBlocked={
              pause
                ? t(chetDimTipKey(pause))
                : chet.status?.restart_required
                  ? t("chet.restartRequired.composer")
                  : ""
            }
          />
        </div>
        {dropActive ? (
          <div
            data-chet-drop-overlay
            className="pointer-events-none absolute inset-3 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-[var(--color-border-focus)] bg-[var(--glass-panel-bg)]/90 text-sm font-medium text-[var(--color-text-primary)] backdrop-blur-sm"
          >
            {t("modals:chet.composer.dropFiles", { name })}
          </div>
        ) : null}
        <ChetStoppedMask chet={chet} shown={masked} />
      </div>
    </section>
  );
}

type Translate = (key: string, options?: Record<string, unknown>) => string;

function statusFailureText(t: Translate, failure: { code: string; message: string }): string {
  return failure.code === "chet_settings_unavailable"
    ? t("chet.lifecycle.settingsUnavailable")
    : t("chet.statusUnavailable", { error: failure.message || failure.code });
}

/** A lifecycle change the next status will not explain; host details stay as the host wrote them. */
function lifecycleFailureText(t: Translate, failure: ChetLifecycleFailure): string {
  if (failure.code === "chet_settings_unavailable") return t("chet.lifecycle.settingsUnavailable");
  if (failure.code === "codex_voice_recovery_pending") return t("chet.errors.recoveryPending");
  if (failure.code === "chet_start_failed") return t("chet.startFailed");
  if (failure.code === "chet_stop_failed") return t("chet.lifecycle.stopUnconfirmed");
  if (failure.action === "start" && failure.code === "chet_generation_changed") {
    return t("chet.newSessionStale");
  }
  if (failure.action === "restart") {
    const hermes = chetHermesFailureText(t, failure.code, failure.details);
    if (hermes) return hermes;
    if (failure.code === "chet_generation_changed") return t("chet.restartGenerationChanged");
    if (failure.code === "codex_voice_call_active") return t("chet.callHoldsChet");
    if (failure.code === "codex_voice_settings_busy") {
      return t("codexVoiceAnalystSettingsWorkActive");
    }
    return t("chet.restartFailed", { error: failure.message || failure.code });
  }
  return t(
    failure.action === "start" ? "chet.lifecycle.startFailed" : "chet.lifecycle.stopFailed",
    { error: failure.message || failure.code },
  );
}
