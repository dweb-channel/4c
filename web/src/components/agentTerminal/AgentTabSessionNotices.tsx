import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import { useModalStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import { manualStartHintShown } from "../../utils/manualStartHint";
import { resumeRefusalReason, resumeRefusalText } from "../../utils/resumeRefusal";
import { actorHasFallbackProfile } from "../../features/runtimeSwitch/fallbackSwitch";
import { ActorFallbackErrorBanner } from "../../features/runtimeSwitch/ActorFallbackControls";
import { RuntimeSwitchPendingNotice } from "../../features/runtimeSwitch/RuntimeSwitchPendingNotice";
import { AlertIcon } from "../Icons";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { actorHasRuntimeResumeFailure } from "../AgentTab.model";
import { ActorRuntimeConfirmationNotice } from "./ActorRuntimeConfirmationNotice";
import type { AgentFallbackErrorState } from "./useAgentFallbackSwitch";

export function AgentSessionNotice({ actor }: { actor: Actor }) {
  const { t } = useTranslation("actors");
  const resumeRefusal = resumeRefusalReason(actor.runtime_session_refused_reason);
  // A start its saved conversation refused shows where a failed resume does.
  if (resumeRefusal) {
    return (
      <div
        className={classNames(
          "flex w-full max-w-xl flex-col items-center rounded-lg border px-4 py-4 text-center",
          "border-amber-500/30 bg-amber-500/10 text-amber-700",
          "dark:border-amber-300/25 dark:bg-amber-300/10 dark:text-amber-100",
        )}
        data-status-tone="warning"
        data-resume-refused={resumeRefusal}
      >
        <AlertIcon size={40} />
        <div className="mt-3 text-lg font-semibold text-[var(--color-text-primary)]">
          {t("common:resumeRefused.title")}
        </div>
        <div className="mt-2 max-w-md text-sm leading-relaxed text-[var(--color-text-secondary)]">
          {resumeRefusalText(t, resumeRefusal)}
        </div>
      </div>
    );
  }
  if (!actorHasRuntimeResumeFailure(actor)) return null;
  const runtimeResumeError = String(actor.runtime_session_last_resume_error || "").trim();
  return (
    <div
      className={classNames(
        "flex w-full max-w-xl flex-col items-center rounded-lg border px-4 py-4 text-center",
        "border-amber-500/30 bg-amber-500/10 text-amber-700",
        "dark:border-amber-300/25 dark:bg-amber-300/10 dark:text-amber-100",
      )}
      data-status-tone="warning"
    >
      <AlertIcon size={40} />
      <div className="mt-3 text-lg font-semibold text-[var(--color-text-primary)]">
        {t("runtimeResumeFailedTitle")}
      </div>
      <div className="mt-2 max-w-md text-sm leading-relaxed text-[var(--color-text-secondary)]">
        {t("runtimeResumeFailedDescription")}
      </div>
      {runtimeResumeError ? (
        <pre
          className={classNames(
            "mt-3 max-h-28 w-full overflow-auto whitespace-pre-wrap break-words rounded-md border px-3 py-2 text-left font-mono text-xs leading-relaxed",
            "border-amber-500/25 bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)]",
          )}
        >
          {runtimeResumeError}
        </pre>
      ) : null}
    </div>
  );
}

interface AgentTabStatusBannersProps {
  actor: Actor;
  groupId: string;
  readOnly?: boolean;
  canControl: boolean;
  isRunning: boolean;
  fallbackError: AgentFallbackErrorState | null;
  autoFallbackErrorMessage: string;
  onClearFallbackError: () => void;
  onDismissAutoError: (message: string) => void;
  onLaunch: () => void;
  onFallbackSwitch: (active: boolean) => void;
}

export function AgentTabStatusBanners({
  actor,
  groupId,
  readOnly,
  canControl,
  isRunning,
  fallbackError,
  autoFallbackErrorMessage,
  onClearFallbackError,
  onDismissAutoError,
  onLaunch,
  onFallbackSwitch,
}: AgentTabStatusBannersProps) {
  const { t } = useTranslation("actors");

  return (
    <>
      <ActorRuntimeConfirmationNotice actor={actor} groupId={groupId} readOnly={readOnly} />
      <RuntimeSwitchPendingNotice actor={actor} groupId={groupId} />
      <ActorFallbackErrorBanner
        error={
          fallbackError?.message ||
          (autoFallbackErrorMessage
            ? t("fallback.autoSwitchFailed", { reason: autoFallbackErrorMessage })
            : "")
        }
        detail={fallbackError?.detail}
        tone={fallbackError ? fallbackError.tone : "warning"}
        actionLabel={
          fallbackError?.kind === "primary_unavailable"
            ? t("fallback.rechooseRuntime")
            : fallbackError?.kind === "start_failed" && canControl
              ? t("fallback.retryStart")
              : !fallbackError &&
                  autoFallbackErrorMessage &&
                  canControl &&
                  actorHasFallbackProfile(actor)
                ? t("fallback.switchToFallback")
                : undefined
        }
        onAction={
          fallbackError?.kind === "primary_unavailable"
            ? () => {
                onClearFallbackError();
                useModalStore.getState().openActorEditor(actor, "fallback_replace");
              }
            : fallbackError?.kind === "start_failed" && canControl
              ? () => {
                  onClearFallbackError();
                  onLaunch();
                }
              : !fallbackError &&
                  autoFallbackErrorMessage &&
                  canControl &&
                  actorHasFallbackProfile(actor)
                ? () => {
                    onDismissAutoError(autoFallbackErrorMessage);
                    onFallbackSwitch(true);
                  }
                : undefined
        }
        onDismiss={() => {
          if (fallbackError) onClearFallbackError();
          else if (autoFallbackErrorMessage) onDismissAutoError(autoFallbackErrorMessage);
        }}
      />
      {manualStartHintShown(actor, isRunning) ? (
        <div
          role="status"
          data-manual-start-required
          className="shrink-0 border-b border-[var(--glass-border-subtle)] px-4 py-2"
        >
          <SettingsNotice tone="warning">{t("runtimeManualStartRequired")}</SettingsNotice>
        </div>
      ) : null}
    </>
  );
}
