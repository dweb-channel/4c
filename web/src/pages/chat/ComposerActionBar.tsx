import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { VoiceDocumentMessageRef } from "../../types";
import type { DirectMemberWake } from "../../hooks/chat/useDirectMemberWake";
import { classNames } from "../../utils/classNames";
import { AttachmentIcon } from "../../components/Icons";
import {
  ComposerModelQuickSwitch,
  type ComposerQuickSaveResult,
} from "../../components/modals/ComposerModelQuickSwitch";
import { ComposerSendControl } from "./ComposerSendControl";
import {
  LazyVoiceSecretaryComposerControl,
  type VoiceSecretaryCaptureMode,
} from "./LazyVoiceSecretaryComposerControl";
import type { ComposerRuntimeTarget } from "./useComposerRuntimeTarget";

interface ComposerActionBarProps {
  isDark: boolean;
  compactViewport: boolean;
  selectedGroupId: string;
  busy: string;
  composerGroupSettled: boolean;
  composerText: string;
  fileInputId: string;
  fileInputRef: RefObject<HTMLInputElement | null>;
  attachDisabled: boolean;
  fileDisabledReason: string;
  voiceStatusTarget: HTMLDivElement | null;
  voiceCaptureMode: VoiceSecretaryCaptureMode;
  setVoiceCaptureMode: (mode: VoiceSecretaryCaptureMode) => void;
  composerAssistantContext: Record<string, unknown>;
  onQuoteVoiceDocumentRef: (ref: VoiceDocumentMessageRef) => void;
  fillPromptDraftFromSpeech: (draft: string, opts?: { mode?: "replace" | "append" }) => void;
  focusComposerAfterSpeech: () => void;
  setVoiceBlocksCompact: (blocked: boolean) => void;
  memberWake: DirectMemberWake;
  directMemberDisplayName: string;
  composerRuntimeTarget: ComposerRuntimeTarget | null;
  onSaveActorQuickModel: (
    nextCommand: string,
    options?: { allowDiscardBusy?: boolean },
  ) => Promise<ComposerQuickSaveResult>;
  wakeOnSend: boolean;
  onSendMessage: () => void;
  sendInFlight: boolean;
  uploadInFlight?: boolean;
  onStopUploadWaiting?: () => void;
  canStopActiveTurn?: boolean;
  stoppingActiveTurn?: boolean;
  onStopActiveTurn?: () => void;
  canSend: boolean;
  sendButtonTitle: string;
}

export function ComposerActionBar({
  isDark,
  compactViewport,
  selectedGroupId,
  busy,
  composerGroupSettled,
  composerText,
  fileInputId,
  fileInputRef,
  attachDisabled,
  fileDisabledReason,
  voiceStatusTarget,
  voiceCaptureMode,
  setVoiceCaptureMode,
  composerAssistantContext,
  onQuoteVoiceDocumentRef,
  fillPromptDraftFromSpeech,
  focusComposerAfterSpeech,
  setVoiceBlocksCompact,
  memberWake,
  directMemberDisplayName,
  composerRuntimeTarget,
  onSaveActorQuickModel,
  wakeOnSend,
  onSendMessage,
  sendInFlight,
  uploadInFlight,
  onStopUploadWaiting,
  canStopActiveTurn,
  stoppingActiveTurn,
  onStopActiveTurn,
  canSend,
  sendButtonTitle,
}: ComposerActionBarProps) {
  const { t } = useTranslation("chat");

  const composerToolButtonClassName = classNames(
    "relative flex h-8 w-8 !min-h-8 !min-w-8 shrink-0 items-center justify-center rounded-full text-[var(--color-text-secondary)] transition-colors duration-150 after:absolute after:-inset-1.5 after:content-[''] disabled:cursor-not-allowed disabled:text-[var(--color-text-tertiary)] disabled:opacity-60 @min-[480px]/composer:h-9 @min-[480px]/composer:w-9 @min-[480px]/composer:!min-h-9 @min-[480px]/composer:!min-w-9 @min-[480px]/composer:after:inset-0",
    !attachDisabled
      ? isDark
        ? "hover:bg-white/10 hover:text-[var(--color-text-primary)]"
        : "hover:bg-black/5 hover:text-gray-800"
      : "",
  );

  return (
    <div
      data-composer-action-bar
      className={classNames(
        "flex flex-nowrap items-center justify-between gap-1.5 px-1.5 @max-[320px]/composer:gap-1 @max-[320px]/composer:px-1 @min-[480px]/composer:gap-2 @min-[480px]/composer:px-2",
        compactViewport ? "pb-1.5 pt-0.5" : "pb-2 pt-1",
      )}
    >
      <div
        data-composer-action-group
        className="flex min-w-0 shrink-0 items-center gap-1 @min-[480px]/composer:flex-1 @min-[480px]/composer:gap-1.5"
      >
        <label
          htmlFor={attachDisabled ? undefined : fileInputId}
          role="button"
          tabIndex={attachDisabled ? -1 : 0}
          data-composer-attach
          aria-disabled={attachDisabled || undefined}
          aria-label={t("attachFile")}
          title={fileDisabledReason}
          className={classNames(
            composerToolButtonClassName,
            attachDisabled
              ? "pointer-events-none cursor-not-allowed text-[var(--color-text-tertiary)] opacity-60"
              : "cursor-pointer",
          )}
          onKeyDown={(event) => {
            if (attachDisabled) return;
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              fileInputRef.current?.click();
            }
          }}
        >
          <AttachmentIcon size={18} aria-hidden="true" />
        </label>

        <div data-composer-voice className="min-w-0 shrink-0 @min-[480px]/composer:shrink">
          <LazyVoiceSecretaryComposerControl
            isDark={isDark}
            selectedGroupId={selectedGroupId}
            busy={busy}
            disabled={!selectedGroupId || busy === "send" || !composerGroupSettled}
            variant="assistantRow"
            statusPortalTarget={voiceStatusTarget}
            captureMode={voiceCaptureMode}
            onCaptureModeChange={setVoiceCaptureMode}
            hasComposerText={Boolean(composerText.trim())}
            composerContext={composerAssistantContext}
            onQuoteDocument={onQuoteVoiceDocumentRef}
            onPromptDraft={fillPromptDraftFromSpeech}
            onFocusComposer={focusComposerAfterSpeech}
            onCompactBlockChange={setVoiceBlocksCompact}
          />
        </div>
      </div>

      {memberWake === "waking" ? (
        <span role="status" className="sr-only">
          {t("workView.memberWaking", { name: directMemberDisplayName })}
        </span>
      ) : null}
      <div
        data-composer-trailing
        className="ml-auto flex min-w-0 flex-initial items-center gap-1.5 @min-[480px]/composer:ml-0 @min-[480px]/composer:shrink-0"
      >
        {composerRuntimeTarget ? (
          <ComposerModelQuickSwitch
            key={JSON.stringify([
              selectedGroupId,
              composerRuntimeTarget.actor.id,
              composerRuntimeTarget.actor.generation,
              composerRuntimeTarget.runtime,
            ])}
            runtime={composerRuntimeTarget.runtime}
            runtimeMode={composerRuntimeTarget.runtimeMode}
            command={composerRuntimeTarget.command}
            modelLabel={composerRuntimeTarget.actor.model_label}
            effectiveModel={composerRuntimeTarget.effectiveModel}
            effectiveEffort={composerRuntimeTarget.effectiveEffort}
            subjectLabel={composerRuntimeTarget.actorTitle}
            canSwitch={composerRuntimeTarget.canSwitch}
            running={composerRuntimeTarget.running}
            disabled={!selectedGroupId || busy === "send"}
            pillAttribute="data-composer-runtime-pill"
            onSaveCommand={composerRuntimeTarget.canSwitch ? onSaveActorQuickModel : undefined}
          />
        ) : null}
        <ComposerSendControl
          wakeOnSend={wakeOnSend}
          onSend={onSendMessage}
          busy={busy === "send" || sendInFlight}
          onStopUploadWaiting={uploadInFlight ? onStopUploadWaiting : undefined}
          canStopActiveTurn={canStopActiveTurn}
          stoppingActiveTurn={stoppingActiveTurn}
          onStopActiveTurn={onStopActiveTurn}
          canSend={canSend}
          title={sendButtonTitle}
        />
      </div>
    </div>
  );
}
