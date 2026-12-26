import { matchesDirectMemberChat } from "../hooks/chat/chatMessageFilters";
import type { LedgerEvent } from "../types";
import {
  mergeEventWithExistingStatus,
  projectCrossGroupReceipts,
} from "../utils/mergeLedgerEvents";

export type SenderHistoryMember = { id: string; role?: string };

export type SenderHistory = {
  key: string;
  senders: readonly string[];
  /** When set, tracks a member Tab's dedicated timeline (chat messages + member notifications). */
  member?: SenderHistoryMember | null;
  events: LedgerEvent[];
  messageRevision: number;
  receiptRevision: number;
};

function isTrackedHistoryKind(event: LedgerEvent, hasMember: boolean): boolean {
  if (event.kind === "chat.message") return true;
  return hasMember && event.kind === "system.notify";
}

function matchesHistoryScope(event: LedgerEvent, history: SenderHistory): boolean {
  const hasMember = Boolean(history.member?.id);
  if (!isTrackedHistoryKind(event, hasMember)) return false;
  if (history.senders.length > 0 && !history.senders.includes(event.by ?? "")) return false;
  if (history.member?.id) {
    return matchesDirectMemberChat(event, history.member.id, history.member.role);
  }
  return true;
}

/** Reads order new rows; transport updates only hydrate known rows and invalidate the forward read. */
export function projectSenderHistory(
  history: SenderHistory,
  incoming: readonly LedgerEvent[],
  previousRaw: readonly LedgerEvent[],
): SenderHistory {
  const hasMember = Boolean(history.member?.id);
  const known = new Set(history.events.map((event) => event.id));
  const alreadyReceived = new Set(previousRaw.map((event) => event.id));
  const incomingById = new Map(incoming.map((event) => [event.id, event]));
  const events = projectCrossGroupReceipts([
    ...history.events.map((event) => {
      const update = incomingById.get(event.id);
      return update ? mergeEventWithExistingStatus(update, event) : event;
    }),
    ...incoming.filter((event) => !isTrackedHistoryKind(event, hasMember)),
  ]).filter((event) => isTrackedHistoryKind(event, hasMember));
  const hasUnseen = incoming.some(
    (event) =>
      matchesHistoryScope(event, history) && !known.has(event.id) && !alreadyReceived.has(event.id),
  );
  const hasReceipt = incoming.some(
    (event) =>
      event.kind === "chat.cross_group_receipt" || event.kind === "chat.reply_request.cancelled",
  );
  return {
    ...history,
    events,
    messageRevision: history.messageRevision + Number(hasUnseen),
    receiptRevision: history.receiptRevision + Number(hasReceipt),
  };
}
