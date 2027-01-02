import { RUNTIME_INFO, type Actor } from "../../types";
import type { DotsActorState, GrokActorState } from "../../services/api";
import { getRuntimeIndicatorState } from "../../utils/statusIndicators";
import { UNOBSERVABLE_WORKING_STATE } from "../../utils/terminalWorkingState";
import { webModelDeliveryAttention } from "../../utils/webModelDeliveryStatus";
import {
  getTerminalProgramReport,
  terminalProgramStatusLabelKey,
} from "../../utils/terminalProgramStatus";
import { NATIVE_SESSION_AVAILABLE, nativeSessionStatusKey } from "../../utils/nativeSessionStatus";
import { resumeRefusalReason } from "../../utils/resumeRefusal";
import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";
import { actorHasRuntimeResumeFailure } from "../AgentTab.model";

export type ActorsTranslate = (key: string, options?: Record<string, unknown>) => string;

export function hasAgentSessionNotice(actor: Actor): boolean {
  return Boolean(
    resumeRefusalReason(actor.runtime_session_refused_reason) ||
    actorHasRuntimeResumeFailure(actor),
  );
}

export function normalizeActorGroupRole(role: unknown): "foreman" | "peer" {
  return String(role || "")
    .trim()
    .toLowerCase() === "foreman"
    ? "foreman"
    : "peer";
}

export function deriveAgentStatusPresentation(params: {
  actor: Actor;
  t: ActorsTranslate;
  groupState?: string;
  isRunning: boolean;
  workingState: string;
  isHeadless: boolean;
  isWebModel: boolean;
  isDots: boolean;
  isEventActor: boolean;
  isNativeSession: boolean;
  canReadEventState: boolean;
  eventState: DotsActorState | GrokActorState | null;
  eventVisit: boolean;
  startupWaiting: boolean;
  fallbackTransitioning: boolean;
  connectionStatus: string;
  terminalReady: boolean;
  terminalWritable: boolean;
}) {
  const {
    actor,
    t,
    groupState,
    isRunning,
    workingState,
    isHeadless,
    isWebModel,
    isDots,
    isEventActor,
    isNativeSession,
    canReadEventState,
    eventState,
    eventVisit,
    startupWaiting,
    fallbackTransitioning,
    connectionStatus,
    terminalReady,
    terminalWritable,
  } = params;

  const rtInfo =
    actor.runtime && RUNTIME_INFO[actor.runtime] ? RUNTIME_INFO[actor.runtime] : RUNTIME_INFO.codex;
  const nativeStatusKey = nativeSessionStatusKey(actor, groupState);
  // Without readable event state, the actor record decides, as for other runtimes.
  const eventPhase = isEventActor && canReadEventState ? eventState?.phase || "" : undefined;
  const runtimeIndicator = getRuntimeIndicatorState({
    isRunning: fallbackTransitioning
      ? true
      : isNativeSession
        ? nativeStatusKey === NATIVE_SESSION_AVAILABLE
        : eventPhase !== undefined
          ? ["ready", "pending", "delivering", "delivered", "working"].includes(eventPhase)
          : Boolean(isRunning),
    workingState: fallbackTransitioning
      ? "working"
      : isNativeSession
        ? "waiting"
        : eventPhase !== undefined
          ? eventPhase === "working"
            ? "working"
            : eventPhase === "failed" || eventPhase === "interrupted"
              ? "stuck"
              : "waiting"
          : workingState,
  });

  const terminalReport = getTerminalProgramReport(actor);
  const runtimeStatusText = (() => {
    if (fallbackTransitioning) return t("fallback.switching");
    if (actor.runtime_confirmation_required)
      return t(runtimeConfirmationKeys(actor.runtime).pending);
    if (startupWaiting) return t("runtimeStartupInputPending");
    if (actor.runtime_confirmation_paused === true)
      return t(
        runtimeConfirmationKeys(actor.runtime, actor.runtime_confirmation_pause_reason).paused,
      );
    if (isNativeSession) return t(nativeStatusKey);
    if (isEventActor)
      return t(
        !canReadEventState
          ? // A runtime-neutral short status; the panel shows the full note.
            "settings:dotsActor.adminStatus"
          : eventState
            ? isDots
              ? `settings:dotsActor.phases.${eventState.phase}`
              : `settings:grokWebhook.phase.${eventState.phase}`
            : eventVisit
              ? "settings:dotsActor.unavailable"
              : "common:loading",
      );
    const deliveryAttention = webModelDeliveryAttention(actor, Boolean(isRunning));
    if (deliveryAttention) return t(`chat:webModelDelivery.activity.${deliveryAttention}`);
    if (isWebModel) return t(actor.enabled ? "webAccessEnabled" : "webAccessPaused");
    if (workingState === UNOBSERVABLE_WORKING_STATE) return t("statusUnknown");
    if (!isRunning) return t("stopped");
    if (terminalReport) return t(terminalProgramStatusLabelKey(terminalReport));
    if (workingState === "error") return t("common:error");
    if (workingState === "working" || workingState === "waiting" || workingState === "stuck")
      return t(workingState);
    return t("running");
  })();

  // The LCD shapes reuse the Group's run/idle/stop vocabulary. The accessible
  // label remains the Actor's more specific status (including waiting/stuck).
  const lcdStatusShape =
    runtimeIndicator.tone === "working"
      ? "run"
      : runtimeIndicator.tone === "stop"
        ? "stop"
        : runtimeIndicator.tone === "error"
          ? undefined
          : "idle";
  const lcdStatusText =
    runtimeIndicator.tone !== "error"
      ? ""
      : workingState === UNOBSERVABLE_WORKING_STATE
        ? "?"
        : "×";

  // Why the status is what it is; the daemon's diagnostic names the next step when it
  // could not observe the agent.
  const reportedStartupWait =
    startupWaiting && terminalReport?.state === "blocked"
      ? t(terminalProgramStatusLabelKey(terminalReport))
      : undefined;
  const runtimeStatusDetail = [
    !isEventActor && !terminalReport && actor.effective_working_reason,
    reportedStartupWait,
    !isEventActor && actor.runtime_observation_error,
  ]
    .filter(Boolean)
    .join("\n");

  const compactStatusText =
    actor.runtime_confirmation_required || startupWaiting || isNativeSession || isEventActor
      ? runtimeStatusText
      : !isRunning || workingState === UNOBSERVABLE_WORKING_STATE
        ? runtimeStatusText
        : !isHeadless && connectionStatus !== "connected"
          ? t(connectionStatus === "disconnected" ? "connectionLost" : "chat:workView.connecting")
          : workingState === "waiting" || workingState === "stuck" || workingState === "error"
            ? runtimeStatusText
            : !isHeadless && terminalReady && !terminalWritable
              ? t("readOnlyConnection")
              : "";

  const compactIdentityTitle = [
    actor.title || actor.id,
    [
      rtInfo.label,
      isHeadless
        ? (actor.effective_runtime_mode ?? actor.runtime_mode) === "acp"
          ? "ACP"
          : (actor.effective_runtime_mode ?? actor.runtime_mode) === "structured"
            ? t("actors:structuredMode.badge")
            : ""
        : "TUI",
    ]
      .filter(Boolean)
      .join(" · "),
  ].join("\n");

  return {
    rtInfo,
    runtimeStatusText,
    lcdStatusShape,
    lcdStatusText,
    reportedStartupWait,
    runtimeStatusDetail,
    compactStatusText,
    compactIdentityTitle,
  };
}
