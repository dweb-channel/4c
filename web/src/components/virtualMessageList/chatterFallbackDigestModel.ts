import type { ChatMessageData, LedgerEvent, Task } from "../../types";
import {
  chatterSender,
  formatInternalChatterParticipants,
  latestChatterDirection,
  summarizeInternalChatter,
  type ChatDisplayEvent,
} from "../../hooks/chat/chatInternalChatter";

import { isHumanAuthor } from "./grouping";

export interface ChatterFallbackDigestItem {
  toggleKey: string;
  topicLabel: string;
  direction: string;
  snippet: string;
  count: number;
}

export interface ChatterFallbackDigest {
  totalMessages: number;
  collapsedKeys: string[];
  items: ChatterFallbackDigestItem[];
  hiddenTopicCount: number;
}

const MAX_DIGEST_ITEMS = 4;
const MAX_DIGEST_SNIPPET_CHARS = 120;

// Short acknowledgements rarely carry outcome details; prefer the preceding substantive update.
const LOW_SIGNAL_ACK_RE =
  /^(?:(?:ok(?:ay)?|ack(?:nowledged)?|got it|copy(?: that)?|roger|sounds good|will do|on it|noted|lgtm|sure|yep|yup|yes|done|收到|好的|好哒|明白|了解|知道了|行|可以|没问题|已收到|了解しました|承知しました|了解です|はい)(?:[,，、\s]+(?:thanks?(?: you)?|thx|ty|谢谢|多谢|辛苦了?|ありがとう(?:ございます)?))?|thanks?(?: you)?|thx|ty|谢谢|多谢|辛苦了?|ありがとう(?:ございます)?)[.!~。！～\s]*$/i;

function isFoldedDisplayRow(event: ChatDisplayEvent): boolean {
  return Boolean(event._chatterGroup || event._chatterMore || event._chatterMember);
}

function cleanDigestLine(raw: string): string {
  const firstLine = raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0 && !line.startsWith("```") && !line.startsWith("---"));
  if (!firstLine) return "";
  const stripped = firstLine
    .replace(/^#{1,6}\s+/, "")
    .replace(/^[-*+]\s+/, "")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  if (stripped.length <= MAX_DIGEST_SNIPPET_CHARS) return stripped;
  return `${stripped.slice(0, MAX_DIGEST_SNIPPET_CHARS - 1).trimEnd()}…`;
}

function eventSnippet(event: LedgerEvent, taskById: ReadonlyMap<string, Task>): string {
  const data = event.data as ChatMessageData | undefined;
  return (
    cleanDigestLine(String(data?.text || "")) ||
    summarizeInternalChatter({ events: [event] }, taskById) ||
    ""
  );
}

function pickSubstantiveSnippet(
  events: readonly LedgerEvent[],
  taskById: ReadonlyMap<string, Task>,
): string {
  let fallback = "";
  for (let i = events.length - 1; i >= 0; i -= 1) {
    const snippet = eventSnippet(events[i], taskById).trim();
    if (!snippet) continue;
    if (!fallback) fallback = snippet;
    if (!LOW_SIGNAL_ACK_RE.test(snippet)) {
      return snippet;
    }
  }
  return fallback;
}

export function buildChatterFallbackDigest(args: {
  messages: readonly ChatDisplayEvent[];
  displayNameMap: ReadonlyMap<string, string>;
  groupLabelById: Readonly<Record<string, string>>;
  taskById: ReadonlyMap<string, Task>;
  separator: string;
  hasActiveTurn: boolean;
}): ChatterFallbackDigest | null {
  const { messages, displayNameMap, groupLabelById, taskById, separator, hasActiveTurn } = args;
  if (hasActiveTurn || messages.length === 0) return null;

  // Walk backwards from the tail until the first non-folded visible row.
  let tailStart = messages.length;
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    if (!isFoldedDisplayRow(messages[i])) break;
    tailStart = i;
  }
  if (tailStart >= messages.length) return null;

  // The last visible conversation row must start a turn. A reply followed
  // by more peer chatter, or a truncated history, cannot establish that.
  const prompt = messages[tailStart - 1];
  const scheduled =
    prompt?.kind === "system.notify" && (prompt.data as { kind?: string })?.kind === "automation";
  if (!scheduled && !(prompt?.kind === "chat.message" && isHumanAuthor(prompt.by ?? "")))
    return null;

  const tail = messages.slice(tailStart);
  let totalMessages = 0;
  const collapsedKeys: string[] = [];
  const allItems: (ChatterFallbackDigestItem & { lowSignalSolo?: boolean })[] = [];

  for (const row of tail) {
    if (row._chatterGroup) {
      const group = row._chatterGroup;
      if (group.open) continue;
      totalMessages += group.events.length;
      collapsedKeys.push(group.groupId);
      const latest = group.events[group.events.length - 1];
      const participants = formatInternalChatterParticipants(
        group,
        displayNameMap,
        separator,
        groupLabelById,
      );
      const direction =
        latestChatterDirection(group.events, displayNameMap, separator, groupLabelById) ||
        participants ||
        (latest ? chatterSender(latest, displayNameMap, groupLabelById) : "");
      const rawTopic = group.topicLabel?.trim() || "";
      const topicLabel =
        rawTopic && !direction.toLowerCase().includes(rawTopic.toLowerCase()) ? rawTopic : "";
      allItems.push({
        toggleKey: group.groupId,
        topicLabel,
        direction,
        snippet: pickSubstantiveSnippet(group.events, taskById),
        count: group.events.length,
      });
      continue;
    }

    if (row._chatterMember?.solo) {
      if (row._chatterMember.open) continue;
      totalMessages += 1;
      collapsedKeys.push(row._chatterMember.key);
      const direction =
        formatInternalChatterParticipants(
          { senders: [], recipients: [], events: [row] },
          displayNameMap,
          separator,
          groupLabelById,
        ) || chatterSender(row, displayNameMap, groupLabelById);
      const snippet = eventSnippet(row, taskById);
      allItems.push({
        toggleKey: row._chatterMember.key,
        topicLabel: "",
        direction,
        snippet,
        count: 1,
        lowSignalSolo: Boolean(snippet && LOW_SIGNAL_ACK_RE.test(snippet)),
      });
    }
  }

  // A single collapsed solo row already displays its full one-line preview directly above.
  if (totalMessages < 2 || collapsedKeys.length === 0) return null;

  const substantiveItems = allItems.filter((item) => !item.lowSignalSolo);
  const candidateItems = substantiveItems.length > 0 ? substantiveItems : allItems;
  const hiddenTopicCount = Math.max(0, candidateItems.length - MAX_DIGEST_ITEMS);
  const items =
    hiddenTopicCount > 0
      ? candidateItems.slice(candidateItems.length - MAX_DIGEST_ITEMS)
      : candidateItems;

  return { totalMessages, collapsedKeys, items, hiddenTopicCount };
}
