import type { HeadlessPreviewSession, StreamingActivity } from "../../types";

export interface BubbleTurnTrace {
  activities: StreamingActivity[];
  thoughtText: string;
  turnEventId: string;
}

function isThinkingActivity(activity: StreamingActivity | null | undefined): boolean {
  if (!activity) return false;
  const kind = String(activity.kind || "")
    .trim()
    .toLowerCase();
  const rawType = String(activity.raw_item_type || "")
    .trim()
    .toLowerCase();
  const hasToolTarget = Boolean(
    String(activity.tool_name || "").trim() ||
    String(activity.command || "").trim() ||
    (Array.isArray(activity.file_paths) && activity.file_paths.length > 0),
  );
  if (hasToolTarget) return false;
  return kind === "thinking" || rawType === "reasoning";
}

function extractThoughtFromSession(
  session: HeadlessPreviewSession | undefined,
  activities: readonly StreamingActivity[],
): string {
  const parts: string[] = [];
  if (session && Array.isArray(session.transcriptBlocks)) {
    for (const block of session.transcriptBlocks) {
      const phase = String(block?.streamPhase || "")
        .trim()
        .toLowerCase();
      if (phase !== "thinking" && phase !== "reasoning") continue;
      const text = String(block?.text || "").trim();
      if (text && !parts.includes(text)) parts.push(text);
    }
  }
  if (parts.length === 0) {
    for (const activity of activities) {
      if (!isThinkingActivity(activity)) continue;
      const text = String(activity.detail || activity.summary || "").trim();
      if (text && !parts.includes(text)) parts.push(text);
    }
  }
  return parts.join("\n").trim();
}

/**
 * 为已落盘的正式消息严格按轮次解析本轮工具活动与思考摘要：
 * 1) 工具活动优先使用消息本身持久化的 activities；
 * 2) 思考摘要仅从与本消息轮次 ID（pendingEventId / replyToEventId）精确匹配的 session 或本消息自带活动中提取；
 * 3) 命中本轮 session 时直接以该 session 为准（即使为空也不穿透），且严禁借用属于其他轮次（pendingEventId 不同）的历史 session，
 *    彻底防止「上轮带工具/思考 → 本轮取消 → 下轮无工具回复」时串出上轮思考或工具节奏条。
 */
export function resolveBubbleTurnTrace(args: {
  msgActivities?: StreamingActivity[] | null;
  replyToEventId?: string | null;
  pendingEventId?: string | null;
  eventTs?: string | null;
  actorPreviewSessions?: readonly HeadlessPreviewSession[] | null;
  fallbackActorActivities?: readonly StreamingActivity[] | null;
}): BubbleTurnTrace {
  const turnEventId =
    String(args.pendingEventId || "").trim() || String(args.replyToEventId || "").trim();
  const sessions = Array.isArray(args.actorPreviewSessions) ? args.actorPreviewSessions : [];
  const exactSession = turnEventId
    ? sessions.find((session) => String(session.pendingEventId || "").trim() === turnEventId)
    : undefined;

  if (Array.isArray(args.msgActivities) && args.msgActivities.length > 0) {
    const cleanMsgActivities = args.msgActivities.filter(Boolean);
    return {
      activities: cleanMsgActivities,
      thoughtText: extractThoughtFromSession(exactSession, cleanMsgActivities),
      turnEventId,
    };
  }

  if (sessions.length > 0) {
    if (exactSession) {
      const exactActivities = Array.isArray(exactSession.activities)
        ? exactSession.activities.filter(Boolean)
        : [];
      return {
        activities: exactActivities,
        thoughtText: extractThoughtFromSession(exactSession, exactActivities),
        turnEventId,
      };
    }

    const msgMs = Date.parse(String(args.eventTs || ""));
    if (Number.isFinite(msgMs)) {
      let best: { session: HeadlessPreviewSession; delta: number } | null = null;
      for (const session of sessions) {
        const sessionPendingId = String(session.pendingEventId || "").trim();
        // 已有明确轮次归属且与本消息轮次不符的历史 session 绝不跨轮借用。
        if (turnEventId && sessionPendingId && sessionPendingId !== turnEventId) continue;
        const hasActivities = Array.isArray(session.activities) && session.activities.length > 0;
        const hasThought = Boolean(extractThoughtFromSession(session, session.activities ?? []));
        if (!hasActivities && !hasThought) continue;
        const sesMs = Date.parse(String(session.updatedAt || ""));
        if (!Number.isFinite(sesMs)) continue;
        const diff = sesMs - msgMs;
        if (diff >= -180_000 && diff <= 20_000) {
          const delta = Math.abs(diff);
          if (!best || delta < best.delta) {
            best = { session, delta };
          }
        }
      }
      if (best) {
        const matchedActivities = Array.isArray(best.session.activities)
          ? best.session.activities.filter(Boolean)
          : [];
        return {
          activities: matchedActivities,
          thoughtText: extractThoughtFromSession(best.session, matchedActivities),
          turnEventId,
        };
      }
    }
  }

  // 若消息具备明确轮次 ID 且该成员已有按轮次追踪的 previewSessions，说明本轮确实无工具/思考记录，不再穿透到无轮次归属的全局活动缓存。
  if (
    turnEventId &&
    sessions.some((session) => Boolean(String(session.pendingEventId || "").trim()))
  ) {
    return { activities: [], thoughtText: "", turnEventId };
  }

  const fallback = Array.isArray(args.fallbackActorActivities) ? args.fallbackActorActivities : [];
  if (fallback.length > 0) {
    const msgMs = Date.parse(String(args.eventTs || ""));
    if (Number.isFinite(msgMs)) {
      const withinWindow = fallback.filter((act) => {
        const actMs = Date.parse(String(act?.ts || ""));
        return Number.isFinite(actMs) && actMs - msgMs >= -60_000 && actMs - msgMs <= 10_000;
      });
      if (withinWindow.length > 0) {
        return {
          activities: withinWindow,
          thoughtText: extractThoughtFromSession(undefined, withinWindow),
          turnEventId,
        };
      }
    }
  }
  return { activities: [], thoughtText: "", turnEventId };
}

/** 保持向后兼容的便捷包装：仅返回本轮归属的工具活动列表。 */
export function resolveBubbleRhythmActivities(args: {
  msgActivities?: StreamingActivity[] | null;
  replyToEventId?: string | null;
  pendingEventId?: string | null;
  eventTs?: string | null;
  actorPreviewSessions?: readonly HeadlessPreviewSession[] | null;
  fallbackActorActivities?: readonly StreamingActivity[] | null;
}): StreamingActivity[] {
  return resolveBubbleTurnTrace(args).activities;
}
