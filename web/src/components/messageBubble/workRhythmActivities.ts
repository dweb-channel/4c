import type { HeadlessPreviewSession, StreamingActivity } from "../../types";

/**
 * 为已落盘的正式消息解析本轮对应的工具活动列表：
 * 1) 优先使用消息本身持久化的 activities；
 * 2) 若消息绑定了 replyToEventId / pendingEventId，严格按轮次 ID 匹配 previewSession：
 *    命中本轮 session 时直接以该 session 为准（即使为空也不穿透），且严禁借用属于其他轮次（pendingEventId 不同）的历史 session 或无轮次归属的全局 fallback 活动，
 *    防止「上轮带工具 → 本轮取消 → 下轮无工具回复」时错挂过期节奏条。
 */
export function resolveBubbleRhythmActivities(args: {
  msgActivities?: StreamingActivity[] | null;
  replyToEventId?: string | null;
  pendingEventId?: string | null;
  eventTs?: string | null;
  actorPreviewSessions?: readonly HeadlessPreviewSession[] | null;
  fallbackActorActivities?: readonly StreamingActivity[] | null;
}): StreamingActivity[] {
  if (Array.isArray(args.msgActivities) && args.msgActivities.length > 0) {
    return args.msgActivities.filter(Boolean);
  }
  const turnEventId =
    String(args.pendingEventId || "").trim() || String(args.replyToEventId || "").trim();
  const sessions = Array.isArray(args.actorPreviewSessions) ? args.actorPreviewSessions : [];

  if (sessions.length > 0) {
    if (turnEventId) {
      const exact = sessions.find(
        (session) => String(session.pendingEventId || "").trim() === turnEventId,
      );
      if (exact) {
        return Array.isArray(exact.activities) ? exact.activities.filter(Boolean) : [];
      }
    }
    const msgMs = Date.parse(String(args.eventTs || ""));
    if (Number.isFinite(msgMs)) {
      let best: { activities: StreamingActivity[]; delta: number } | null = null;
      for (const session of sessions) {
        const sessionPendingId = String(session.pendingEventId || "").trim();
        // 已有明确轮次归属且与本消息轮次不符的历史 session 绝不跨轮借用。
        if (turnEventId && sessionPendingId && sessionPendingId !== turnEventId) continue;
        if (!Array.isArray(session.activities) || session.activities.length === 0) continue;
        const sesMs = Date.parse(String(session.updatedAt || ""));
        if (!Number.isFinite(sesMs)) continue;
        const diff = sesMs - msgMs;
        if (diff >= -180_000 && diff <= 20_000) {
          const delta = Math.abs(diff);
          if (!best || delta < best.delta) {
            best = { activities: session.activities, delta };
          }
        }
      }
      if (best) return best.activities.filter(Boolean);
    }
  }

  // 若消息具备明确轮次 ID 且该成员已有按轮次追踪的 previewSessions，说明本轮确实无工具活动，不再穿透到无轮次归属的全局活动缓存。
  if (
    turnEventId &&
    sessions.some((session) => Boolean(String(session.pendingEventId || "").trim()))
  ) {
    return [];
  }

  const fallback = Array.isArray(args.fallbackActorActivities) ? args.fallbackActorActivities : [];
  if (fallback.length > 0) {
    const msgMs = Date.parse(String(args.eventTs || ""));
    if (Number.isFinite(msgMs)) {
      const withinWindow = fallback.filter((act) => {
        const actMs = Date.parse(String(act?.ts || ""));
        return Number.isFinite(actMs) && actMs - msgMs >= -60_000 && actMs - msgMs <= 10_000;
      });
      if (withinWindow.length > 0) return withinWindow;
    }
  }
  return [];
}
