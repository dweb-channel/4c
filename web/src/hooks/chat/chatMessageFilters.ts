import { usePinStore } from "../../features/pins/pinStore";
import type { ChatFilter } from "../../stores/useUIStore";
import type { ChatMessageData, LedgerEvent } from "../../types";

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

/**
 * 成员 Tab「1 对 1 对话模式」过滤规则（只看「你 ↔ 该成员」双向对话）：
 * - 该成员发给你或全员（@all）的消息；
 * - 你发给该成员、@all、或按角色覆盖到该成员（@foreman / 空收件人命中领班，@peers 命中普通成员）的消息；
 * - 针对该成员的系统通知（target_actor_id === memberId）。
 * 过滤掉该成员与其他成员之间的内部协作，以及你单独发给其他成员的消息。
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
  if (String(data?.dst_group_id || "").trim()) return false;
  const to = Array.isArray(data?.to)
    ? data.to.map((item) => String(item || "").trim()).filter(Boolean)
    : [];
  const by = String(event.by || "").trim();

  if (by === targetId) {
    if (to.length === 0) return true;
    return to.some((recipient) => {
      const lower = recipient.toLowerCase();
      return lower === "user" || lower === "@user" || lower === "@all" || lower === "all";
    });
  }

  if (by === "user") {
    if (to.includes(targetId)) return true;
    if (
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

  return false;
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
