import { usePinStore } from "../../features/pins/pinStore";
import type { ChatFilter } from "../../stores/useUIStore";
import type { ChatMessageData, LedgerEvent, ReplyTarget } from "../../types";

/** Which optional filter tabs this view offers. */
export type OfferedChatFilters = { pinned: boolean; attachments: boolean };

/**
 * The filter a Group's messages show under. A stored filter whose tab is not offered shows
 * every message: Pinned in an exhibit or where the daemon keeps no pins, and Attachments in an
 * exhibit, which shows no filter tabs to leave it by.
 */
export function shownChatFilter(stored: ChatFilter, offered: OfferedChatFilters): ChatFilter {
  if (stored === "pinned" && !offered.pinned) return "all";
  if (stored === "attachments" && !offered.attachments) return "all";
  return stored;
}

export function matchesChatFilters(
  event: LedgerEvent,
  kind: ChatFilter,
  senders: readonly string[],
) {
  if (senders.length > 0 && !senders.includes(event.by ?? "")) return false;
  const data = event.data as ChatMessageData;
  if (kind === "pinned") {
    const groupId = String(event.group_id || "");
    return !!event.id && !!usePinStore.getState().groups[groupId]?.pinned[event.id];
  }
  if (kind === "attachments") return hasMessageAttachments(event);
  if (kind === "user") {
    if (String(data?.dst_group_id || "").trim()) return false;
    const to = Array.isArray(data?.to) ? data.to : [];
    return event.by === "user" || to.includes("user") || to.includes("@user");
  }
  return true;
}

function isDirectChatHumanId(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return lower === "user" || lower === "@user" || lower.startsWith("user:");
}

function isUserVisibleRecipient(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return isDirectChatHumanId(lower) || lower === "@all" || lower === "all";
}

function isCrossGroupInboundEvent(by: string, data?: ChatMessageData): boolean {
  return (
    by.startsWith("connect:") ||
    by.startsWith("group_bridge:") ||
    by.includes("::") ||
    Boolean(String(data?.src_group_id || "").trim())
  );
}

/**
 * 成员 Tab「1 对 1 对话模式」过滤规则：
 * - 你 ↔ 该成员的双向对话（展开展示）：含发给你、@all、共享群公屏（group_chat），
 *   以及你发给该成员或按角色覆盖到该成员（@foreman / 空收件人命中领班，@peers 命中普通成员）的消息；
 * - 涉及该成员的同群协作与跨群/跨设备通信（在成员 Tab 中默认以折叠横条展示）：
 *   该成员发给其他成员/跨群的消息，以及其他成员或跨群入站发给该成员的协作消息；
 * - 针对该成员的系统通知（target_actor_id === memberId）。
 * 仍屏蔽与该成员无关的其他成员对话、你单聊其他成员、以及其他成员发往外群的消息。
 */
export function matchesDirectMemberChat(
  event: LedgerEvent,
  memberId: string,
  memberRole?: string,
): boolean {
  const targetId = String(memberId || "").trim();
  if (!targetId) return true;
  if (event.kind === "system.notify") {
    const data = event.data as { target_actor_id?: unknown } | undefined;
    return String(data?.target_actor_id || "").trim() === targetId;
  }
  const data = event.data as ChatMessageData | undefined;
  const hasDestination = Boolean(
    String(data?.dst_group_id || "").trim() || String(data?.dst_instance_id || "").trim(),
  );
  const to = Array.isArray(data?.to)
    ? data.to.map((item) => String(item || "").trim()).filter(Boolean)
    : [];
  const by = String(event.by || "").trim();
  const matchesMemberRole = (recipient: string) => {
    const lower = recipient.toLowerCase();
    return memberRole === "foreman" ? lower === "@foreman" : lower === "@peers";
  };

  if (by === targetId) {
    return true;
  }

  if (isDirectChatHumanId(by)) {
    if (hasDestination) return false;
    if (to.includes(targetId)) return true;
    if (
      data?.group_chat === true ||
      to.some(
        (recipient) => recipient.toLowerCase() === "@all" || recipient.toLowerCase() === "all",
      )
    )
      return true;
    if (memberRole === "foreman") {
      return to.length === 0 || to.some((recipient) => recipient.toLowerCase() === "@foreman");
    }
    return to.some((recipient) => recipient.toLowerCase() === "@peers");
  }

  // 其他成员发往外群的消息，其收件人属于目标群，与本群当前成员无关。
  if (hasDestination || data?.group_chat === true) return false;

  // 其他成员或跨群入站发给当前成员的协作消息（排除其他成员面向全员/真人的公开发言）。
  const isCrossInbound = isCrossGroupInboundEvent(by, data);
  if (!isCrossInbound && to.some(isUserVisibleRecipient)) return false;

  return to.includes(targetId) || to.some(matchesMemberRole);
}

/**
 * 判断本地回复草稿（replyTarget）是否属于当前成员的 1 对 1 对话。
 * 跨群 / Connect 固定回复走独立路由不受影响；本地回复若不属于当前成员双向对话则在切换 Tab 时清空，
 * 防止收件人已锁成新成员但 reply_to 仍挂错旧消息。
 */
export function replyTargetMatchesDirectMember(
  replyTarget: ReplyTarget,
  memberId: string,
  memberRole: string | undefined,
  events: readonly LedgerEvent[],
): boolean {
  if (!replyTarget) return true;
  if (replyTarget.crossGroup || replyTarget.connectInstanceId) return true;
  if (replyTarget.toChet) return false;
  const targetId = String(memberId || "").trim();
  if (!targetId) return true;

  const eventId = String(replyTarget.eventId || "").trim();
  if (eventId) {
    const matched = events.find((event) => String(event.id || "").trim() === eventId);
    if (matched) {
      return matchesDirectMemberChat(matched, targetId, memberRole);
    }
  }
  return String(replyTarget.by || "").trim() === targetId;
}

/** A chat message carrying at least one attachment, the same test the daemon's filter applies. */
export function hasMessageAttachments(event: LedgerEvent): boolean {
  if (event.kind !== "chat.message") return false;
  const attachments = (event.data as ChatMessageData | undefined)?.attachments;
  return Array.isArray(attachments) && attachments.length > 0;
}

/**
 * What the Pinned view says when it lists nothing. "No pinned messages" is only for a Group
 * known to have none: pins that the sender filter hides, pins that can no longer be read
 * (reported above the list), or a count not yet known get the general "No results" instead
 * (undefined here).
 */
export function pinnedEmptyKey(error: boolean, count: number | null): string | undefined {
  if (error) return "pins.loadFailed";
  return count === 0 ? "pins.empty" : undefined;
}
