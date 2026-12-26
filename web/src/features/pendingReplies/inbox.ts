import type { NeedsYouItem } from "../../services/api/companion";
import type { GroupMeta, LedgerEvent } from "../../types";
import { pendingReplyView } from "./model";
import type { Summary } from "./usePendingSummary";

export function approvalItemKey(item: NeedsYouItem): string {
  const value = item.action_payload?.request_id;
  const requestId = typeof value === "string" ? value.trim() : "";
  return `${item.group_id}:${item.actor_id}:${requestId || item.since}`;
}

export function groupTitleFor(
  groupId: string,
  groupById: ReadonlyMap<string, GroupMeta>,
  groupLabelById: Record<string, string>,
): string {
  const meta = groupById.get(groupId);
  return String(meta?.title || groupLabelById[groupId] || groupId).trim();
}

/**
 * A Group's requests are read only once its summary has confirmed that some are open. A failed
 * refresh keeps the last confirmed count, marked stale, so a brief outage does not clear the list.
 */
export function inboxReadable(summary: Summary | undefined): boolean {
  return (
    !!summary &&
    (summary.state === "fresh" || summary.state === "stale") &&
    (summary.pending ?? 0) > 0
  );
}

/** Without a count, or with a zero that a failed refresh left behind, a Group gets one line. */
export function inboxUnknown(summary: Summary | undefined): boolean {
  return (
    !summary || summary.pending === null || (summary.state !== "fresh" && summary.pending === 0)
  );
}

/** An open request stays listed until the ledger confirms an answer or a withdrawal. */
export function inboxStillOpen(event: LedgerEvent): boolean {
  const state = pendingReplyView(event)?.state;
  return state !== "answered" && state !== "withdrawn";
}

/** Working Groups first, then archived ones, each in the sidebar's order. */
export function inboxGroupOrder(
  orderedGroups: readonly GroupMeta[],
  archivedGroupIds: readonly string[],
): GroupMeta[] {
  const archived = new Set(archivedGroupIds);
  const id = (group: GroupMeta) => String(group.group_id || "").trim();
  return [
    ...orderedGroups.filter((group) => id(group) && !archived.has(id(group))),
    ...orderedGroups.filter((group) => id(group) && archived.has(id(group))),
  ];
}
