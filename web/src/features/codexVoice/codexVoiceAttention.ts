import type { CodexVoiceAnalystInfo } from "../../services/api/codexVoice";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

/**
 * True when the background session disconnected and will reconnect automatically on the
 * next prompt or start, requiring no user action. Only plain disconnects without a task
 * failure (last_error) or pending permissions qualify.
 */
export function isAutoRecoveringAnalystDisconnect(
  analyst: CodexVoiceAnalystInfo | null | undefined,
): boolean {
  return Boolean(
    analyst &&
    analyst.phase === "needs_attention" &&
    analyst.warning === "analyst_disconnected" &&
    !analyst.last_error?.trim() &&
    !(analyst.permissions?.length ?? 0),
  );
}

/** Shared attention predicate for both desktop sidebar Dock and mobile top bar. */
export function codexVoiceNeedsAttention({
  controller,
  chetAttention,
  unattended,
}: {
  controller: CodexVoiceSessionController;
  chetAttention: boolean;
  unattended: boolean;
}): boolean {
  const autoRecoveringDisconnect = isAutoRecoveringAnalystDisconnect(controller.analyst);
  return Boolean(
    controller.error ||
    controller.refreshError ||
    controller.playbackBlocked ||
    (!autoRecoveringDisconnect && controller.analyst?.warning) ||
    (!autoRecoveringDisconnect && controller.analyst?.phase === "needs_attention") ||
    (controller.analyst?.permissions?.length ?? 0) > 0 ||
    chetAttention ||
    // Unattended copies wait for a Chet that cannot run; the panel says why.
    (unattended &&
      (controller.readiness?.analyst_runtime_available === false ||
        controller.readiness?.runtime_retired === true)),
  );
}

/** True when the phone Chet bar renders beneath the header and reserves its top space. */
export function isCodexVoiceMobileDockVisible({
  controller,
  chetWorking,
  chetAttention,
  unattended,
}: {
  controller: CodexVoiceSessionController;
  chetWorking: boolean;
  chetAttention: boolean;
  unattended: boolean;
}): boolean {
  return Boolean(
    controller.isEngaged ||
    chetWorking ||
    codexVoiceNeedsAttention({ controller, chetAttention, unattended }),
  );
}
