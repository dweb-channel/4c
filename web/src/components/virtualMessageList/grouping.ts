import type { ChatDisplayEvent } from "../../hooks/chat/chatInternalChatter";
import type { ChatMessageData, LedgerEvent } from "../../types";
import { projectMessageMode } from "../../utils/crossGroupRecipients";

// Who wrote a message. Messages relayed from another instance or an IM chat share
// one sender ID per channel, so the author they name, on its platform, and the Group
// a relay came from, tell their writers apart.
function messageAuthor(message: LedgerEvent): string {
  const by = String(message.by || "").trim();
  if (!by) return "";
  const data = message.data as ChatMessageData | undefined;
  const source = [
    data?.src_group_id,
    data?.source_platform,
    data?.source_user_id,
    data?.source_user_name,
  ].map((part) => String(part || "").trim());
  return source.some(Boolean) ? [by, ...source].join("\u0000") : by;
}

export function getMessageRowGrouping(
  previousMessage: ChatDisplayEvent | undefined,
  message: ChatDisplayEvent | undefined,
): { collapseHeader: boolean; compactSpacing: boolean; sameSender: boolean } {
  const separate = { collapseHeader: false, compactSpacing: false, sameSender: false };
  if (!previousMessage || !message) return separate;
  if (previousMessage._chatterGroup || message._chatterGroup || message._chatterExpandedHeader) {
    return separate;
  }
  if (previousMessage.kind !== "chat.message" || message.kind !== "chat.message") {
    return separate;
  }

  const previousSender = messageAuthor(previousMessage);
  const sameSender = !!previousSender && previousSender === messageAuthor(message);
  const previousData = previousMessage.data as ChatMessageData;
  const data = message.data as ChatMessageData;
  const previousMode = projectMessageMode(previousData);
  const mode = projectMessageMode(data);
  const preventsCollapse =
    !sameSender ||
    previousMode !== mode ||
    mode === "request_reply" ||
    !!data?.reply_to ||
    !previousMessage.ts ||
    !message.ts;
  if (preventsCollapse) return { collapseHeader: false, compactSpacing: false, sameSender };

  const previousTime = new Date(String(previousMessage.ts)).getTime();
  const currentTime = new Date(String(message.ts)).getTime();
  const collapseHeader =
    Number.isFinite(previousTime) &&
    Number.isFinite(currentTime) &&
    Math.abs(currentTime - previousTime) < 3 * 60 * 1000;
  return { collapseHeader, compactSpacing: collapseHeader, sameSender };
}

/** Whether to show a calm centered time divider above a chat row in preview mode (>= 5 min gap). */
export function shouldShowPreviewTimeDivider(
  previousMessage: ChatDisplayEvent | undefined,
  message: ChatDisplayEvent | undefined,
): boolean {
  if (!message || message._chatterGroup || message.kind !== "chat.message" || !message.ts) {
    return false;
  }
  const currentTime = new Date(String(message.ts)).getTime();
  if (!Number.isFinite(currentTime)) return false;
  if (!previousMessage || !previousMessage.ts) return true;
  const previousTime = new Date(String(previousMessage.ts)).getTime();
  if (!Number.isFinite(previousTime)) return false;
  return Math.abs(currentTime - previousTime) >= 5 * 60 * 1000;
}

export function formatTurnDuration(deltaMs: number): string {
  const sec = Math.max(1, Math.round(deltaMs / 1000));
  if (sec < 60) return `${sec}s`;
  if (sec < 3600) {
    const mins = Math.floor(sec / 60);
    const rem = sec % 60;
    return rem === 0 ? `${mins}m` : `${mins}m ${rem}s`;
  }
  const hours = Math.floor(sec / 3600);
  const mins = Math.floor((sec % 3600) / 60);
  return mins === 0 ? `${hours}h` : `${hours}h ${mins}m`;
}

const MAX_EXPLICIT_REPLY_TURN_MS = 2 * 60 * 60 * 1000;
const MAX_ADJACENT_USER_TURN_MS = 30 * 60 * 1000;

function isUserPromptAddressedToActor(data: ChatMessageData | undefined, actorId: string): boolean {
  if (!Array.isArray(data?.to) || data.to.length === 0) return true;
  const targets = data.to.map((item) => String(item || "").trim()).filter(Boolean);
  if (targets.length === 0) return true;
  return targets.some(
    (target) =>
      target === actorId ||
      target === "@all" ||
      target === "all" ||
      target === "@foreman" ||
      target === "@peers",
  );
}

/**
 * Computes end-to-end turn elapsed labels (e.g. "6s", "1m 12s") for agent replies
 * from ledger timestamps (`reply_to` target timestamp or preceding user prompt).
 */
export function computeMessageTurnDurations(messages: readonly ChatDisplayEvent[]): string[] {
  const tsById = new Map<string, number>();
  for (const msg of messages) {
    if (!msg) continue;
    if (msg._chatterGroup?.events) {
      for (const inner of msg._chatterGroup.events) {
        if (!inner?.id || !inner.ts) continue;
        const innerMs = Date.parse(String(inner.ts));
        if (Number.isFinite(innerMs)) tsById.set(String(inner.id).trim(), innerMs);
      }
      continue;
    }
    if (!msg.id || !msg.ts) continue;
    const ms = Date.parse(String(msg.ts));
    if (Number.isFinite(ms)) tsById.set(String(msg.id).trim(), ms);
  }

  const prevReplyTsByActorTarget = new Map<string, number>();
  return messages.map((msg, index) => {
    if (!msg || msg._chatterGroup || msg._streaming || msg.kind !== "chat.message" || !msg.ts) {
      return "";
    }
    const by = String(msg.by || "").trim();
    if (!by || by === "user" || by === "system" || by === "svc:chet" || by.startsWith("connect:")) {
      return "";
    }
    const data = msg.data as ChatMessageData | undefined;
    if (
      data?.source_user_id ||
      data?.source_user_name ||
      data?.src_group_id ||
      data?.dst_group_id
    ) {
      return "";
    }

    const currentMs = Date.parse(String(msg.ts));
    if (!Number.isFinite(currentMs)) return "";

    const replyTo = typeof data?.reply_to === "string" ? data.reply_to.trim() : "";
    if (replyTo && tsById.has(replyTo)) {
      const pairKey = `${by}\u0000${replyTo}`;
      const startMs = prevReplyTsByActorTarget.get(pairKey) ?? tsById.get(replyTo)!;
      prevReplyTsByActorTarget.set(pairKey, currentMs);
      const delta = currentMs - startMs;
      if (delta >= 200 && delta <= MAX_EXPLICIT_REPLY_TURN_MS) {
        return formatTurnDuration(delta);
      }
      return "";
    }

    // Fallback for PTY / send-without-reply_to: walk back across folded internal chatter
    // to find the triggering user prompt, stopping if this actor already replied or another user turn passed.
    for (let cursor = index - 1; cursor >= 0 && index - cursor <= 8; cursor--) {
      const candidate = messages[cursor];
      if (!candidate) continue;
      if (candidate._chatterGroup) continue;
      if (candidate.kind !== "chat.message") continue;
      const candidateBy = String(candidate.by || "").trim();
      if (candidateBy === by) break;
      if (candidateBy === "user") {
        const candidateData = candidate.data as ChatMessageData | undefined;
        if (!candidate.ts || !isUserPromptAddressedToActor(candidateData, by)) return "";
        const prevMs = Date.parse(String(candidate.ts));
        if (Number.isFinite(prevMs)) {
          const delta = currentMs - prevMs;
          if (delta >= 200 && delta <= MAX_ADJACENT_USER_TURN_MS) {
            return formatTurnDuration(delta);
          }
        }
        return "";
      }
    }
    return "";
  });
}
