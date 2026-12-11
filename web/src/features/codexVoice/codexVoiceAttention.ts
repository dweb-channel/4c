import type { CodexVoiceAnalystInfo } from "../../services/api/codexVoice";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

/**
 * 后台会话已断开但下次提问或启动时会自动重新连接，不需要用户动手处理。
 * 仅在没有任务失败详情（last_error）且没有待确认权限时视为单纯的自动恢复断开。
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
