import type { Actor, GroupMeta, SharedGroupAgent } from "../../types";
import type { ConnectMentionGroup } from "../../hooks/useConnectMentionGroups";
import type { GroupTaskIndexEntry } from "../../hooks/chat/useGroupTaskIndex";

export type ComposerMentionKind = "agent" | "group";

export type ComposerMentionSuggestion = {
  kind: ComposerMentionKind | "task";
  value: string;
  label: string;
  badgeKind?: "remote";
  description?: string;
  meta?: string;
  keywords?: string[];
  remote?: ConnectMentionGroup;
  taskStatus?: string;
};

export function getGroupRouteDisplayName(group: GroupMeta): string {
  const groupId = String(group.group_id || "").trim();
  const title = String(group.title || "").trim();
  const topic = String(group.topic || "").trim();
  return title || topic || groupId;
}

export function getComposerGroupMentionInsertToken(selected: ComposerMentionSuggestion): string {
  const label = String(selected.label || "").trim();
  const value = String(selected.value || "").trim();
  const token = label || value;
  return token.startsWith("#") ? token : `#${token}`;
}

function matchesMentionFilter(item: ComposerMentionSuggestion, needle: string): boolean {
  if (!needle) return true;
  return [item.value, item.label, item.description, item.meta, ...(item.keywords || [])]
    .filter(Boolean)
    .some((part) => String(part).toLowerCase().includes(needle));
}

/** Recipient selectors offered after "@" alongside the Group's agents. */
export const MENTION_SELECTORS = ["@all", "@foreman", "@peers"];

/** An explicit menu selection, not a string parsed from the message body. */
export function sharedMentionSuggestions({
  filter,
  local,
  remote,
  allLabel,
  agentCount,
  chet,
}: {
  filter: string;
  local: Pick<Actor, "id" | "title">[];
  remote: SharedGroupAgent[];
  allLabel: string;
  agentCount: string;
  chet: boolean;
}): ComposerMentionSuggestion[] {
  const choices: ComposerMentionSuggestion[] = [];
  const add = (value: string, label: string, description?: string) =>
    choices.push({ kind: "agent", value, label, description });
  for (const actor of local)
    add(actor.id, actor.title || actor.id, actor.title ? actor.id : undefined);
  for (const agent of remote) add(agent.id, agent.title || agent.id, agent.handle);
  if (chet) add("@chet", "Chet");
  if (local.length + remote.length) add("@all", allLabel, agentCount);
  const needle = filter.trim().toLowerCase();
  const matches = choices.filter((item) => matchesMentionFilter(item, needle));
  if (!needle) return matches;
  const exact = (item: ComposerMentionSuggestion) =>
    [item.value.replace(/^@/, ""), item.label].some((text) => text.toLowerCase() === needle);
  return matches.sort((a, b) => Number(exact(b)) - Number(exact(a)));
}

function buildAgentMentionSuggestions(
  recipientActors: Pick<Actor, "id" | "title">[],
  needle: string,
): ComposerMentionSuggestion[] {
  const base = MENTION_SELECTORS;
  const actorItems = recipientActors
    .map((actor) => {
      const id = String(actor.id || "").trim();
      if (!id) return null;
      const title = String(actor.title || "").trim();
      return {
        kind: "agent" as const,
        value: id,
        label: title || id,
        description: title && title !== id ? id : undefined,
        keywords: [id, title].filter(Boolean),
      };
    })
    .filter((item): item is NonNullable<typeof item> => Boolean(item));

  return [
    ...actorItems,
    ...base.map((token) => ({
      kind: "agent" as const,
      value: token,
      label: token,
      description: undefined,
      keywords: [token],
    })),
  ].filter((item) => matchesMentionFilter(item, needle));
}

function buildGroupMentionSuggestions(
  groups: GroupMeta[],
  needle: string,
  remoteGroups: ConnectMentionGroup[],
): ComposerMentionSuggestion[] {
  const local = (groups || [])
    .filter((group) => String(group.group_id || "").trim())
    .map((group) => {
      const groupId = String(group.group_id || "").trim();
      const title = String(group.title || "").trim();
      const topic = String(group.topic || "").trim();
      const label = getGroupRouteDisplayName(group);
      return {
        kind: "group" as const,
        value: groupId,
        label,
        description: topic || undefined,
        meta: label !== groupId ? groupId : undefined,
        keywords: [groupId, title, topic].filter(Boolean),
      };
    })
    .filter((item) => matchesMentionFilter(item, needle));
  return [
    ...local,
    ...remoteGroups
      .map(
        (group): ComposerMentionSuggestion => ({
          kind: "group",
          value: group.group_id,
          label: `${group.title || group.group_id} · ${group.instance_name || group.instance_id}`,
          badgeKind: "remote",
          meta: `${group.instance_id} / ${group.group_id}`,
          keywords: [group.title, group.instance_name],
          remote: group,
        }),
      )
      .filter((item) => matchesMentionFilter(item, needle)),
  ];
}

function containsRouteToken(text: string, token: string): boolean {
  const route = `#${token}`;
  let index = text.indexOf(route);
  while (index >= 0) {
    const before = index === 0 ? "" : text[index - 1];
    const afterIndex = index + route.length;
    const after = afterIndex >= text.length ? "" : text[afterIndex];
    const startsOnBoundary = !before || before === " " || before === "\n";
    const endsOnBoundary = !after || after === " " || after === "\n";
    if (startsOnBoundary && endsOnBoundary) return true;
    index = text.indexOf(route, index + 1);
  }
  return false;
}

function getRouteTokenOccurrences(text: string, token: string): number[] {
  const route = `#${token}`;
  const out: number[] = [];
  let index = text.indexOf(route);
  while (index >= 0) {
    const before = index === 0 ? "" : text[index - 1];
    const afterIndex = index + route.length;
    const after = afterIndex >= text.length ? "" : text[afterIndex];
    const startsOnBoundary = !before || before === " " || before === "\n";
    const endsOnBoundary = !after || after === " " || after === "\n";
    if (startsOnBoundary && endsOnBoundary) out.push(index);
    index = text.indexOf(route, index + 1);
  }
  return out;
}

function getGroupRouteCandidates(group: GroupMeta): string[] {
  return [
    String(group.group_id || "").trim(),
    String(group.title || "").trim(),
    String(group.topic || "").trim(),
  ].filter(
    (value, index, list): value is string => Boolean(value) && list.indexOf(value) === index,
  );
}

export function hasComposerGroupRouteToken({
  text,
  destGroupId,
  selectedGroupId,
  groups,
}: {
  text: string;
  destGroupId: string;
  selectedGroupId: string;
  groups: GroupMeta[];
}): boolean {
  const dest = String(destGroupId || "").trim();
  const selected = String(selectedGroupId || "").trim();
  if (!dest || dest === selected) return true;

  const group = (groups || []).find((item) => String(item.group_id || "").trim() === dest);
  const candidates = group ? getGroupRouteCandidates(group) : [dest];

  return candidates.some((candidate) => containsRouteToken(String(text || ""), candidate));
}

export function getComposerGroupRouteDestination({
  text,
  selectedGroupId,
  groups,
}: {
  text: string;
  selectedGroupId: string;
  groups: GroupMeta[];
}): string {
  const selected = String(selectedGroupId || "").trim();
  const source = String(text || "");
  let best: { index: number; groupId: string } | null = null;

  for (const group of groups || []) {
    const groupId = String(group.group_id || "").trim();
    if (!groupId) continue;
    for (const candidate of getGroupRouteCandidates(group)) {
      for (const index of getRouteTokenOccurrences(source, candidate)) {
        if (!best || index >= best.index) {
          best = { index, groupId };
        }
      }
    }
  }

  return best?.groupId || selected;
}

export interface ComposerHashRouting {
  /** Destination group for the actual send. Always the local group: a user's
   *  `#<group>` token is a local-group agent delegation hint, never a direct
   *  cross-group route. */
  destGroupId: string;
  /** The group referenced by the `#` token, kept as delegation context for the
   *  local agent (empty when the token matches no real group). */
  delegationGroupId: string;
}

// Resolve how a user's `#<group>` token should route. Policy: never set a
// cross-group destination from composer input — the message stays in the local
// group so its agent can decide how to contact the referenced group. The
// referenced group id is surfaced separately as delegation context.
export function resolveComposerHashRouting({
  text,
  selectedGroupId,
  groups,
}: {
  text: string;
  selectedGroupId: string;
  groups: GroupMeta[];
}): ComposerHashRouting {
  const selected = String(selectedGroupId || "").trim();
  const matched = getComposerGroupRouteDestination({ text, selectedGroupId, groups });
  const delegationGroupId = matched && matched !== selected ? matched : "";
  return { destGroupId: selected, delegationGroupId };
}

// A `#group` token only governs `@` tokens in the same "segment" — i.e. the
// same line, with no newline between them. Sending clears the composer, so a
// prior turn never leaks in. This prevents an arbitrary/historical `#` from
// polluting a later bare `@`.
function _segmentStart(text: string, index: number): number {
  const nl = text.lastIndexOf("\n", Math.max(0, index - 1));
  return nl >= 0 ? nl + 1 : 0;
}

function _latestValidHashInRange(
  text: string,
  start: number,
  end: number,
  selected: string,
  groups: GroupMeta[],
): { index: number; end: number; groupId: string } | null {
  const window = text.slice(start, end);
  let best: { index: number; end: number; groupId: string } | null = null;
  for (const group of groups || []) {
    const groupId = String(group.group_id || "").trim();
    if (!groupId || groupId === selected) continue;
    for (const candidate of getGroupRouteCandidates(group)) {
      for (const idx of getRouteTokenOccurrences(window, candidate)) {
        const absIdx = start + idx;
        if (!best || absIdx >= best.index) {
          best = { index: absIdx, end: absIdx + 1 + candidate.length, groupId };
        }
      }
    }
  }
  return best;
}

export interface ComposerMentionContext {
  scope: "selected" | "destination";
  mentionTargetGroupId: string;
}

// Decide the actor scope for an `@` being typed at ``atIndex``: a valid,
// nearest, same-segment `#group` before it switches the mention to that target
// group's actors; otherwise the local group.
export function resolveComposerMentionContext({
  text,
  atIndex,
  selectedGroupId,
  groups,
}: {
  text: string;
  atIndex: number;
  selectedGroupId: string;
  groups: GroupMeta[];
}): ComposerMentionContext {
  const src = String(text || "");
  const selected = String(selectedGroupId || "").trim();
  const segStart = _segmentStart(src, atIndex);
  const best = _latestValidHashInRange(src, segStart, atIndex, selected, groups);
  if (best) {
    return { scope: "destination", mentionTargetGroupId: best.groupId };
  }
  return { scope: "selected", mentionTargetGroupId: "" };
}

function extractGroupDirectoryName(scopeUrl?: string | null): string {
  const cleaned = String(scopeUrl || "")
    .trim()
    .replace(/[\\/]+$/u, "");
  if (!cleaned) return "";
  const parts = cleaned.split(/[\\/]+/u).filter(Boolean);
  return parts[parts.length - 1] || "";
}

export interface GroupDisambiguationItem {
  groupId: string;
  label: string;
  scopeUrl?: string | null;
  /** False for historical message Groups no longer present locally (directory unknown). */
  known?: boolean;
}

/**
 * Shared Group name disambiguation rule used across "@" mentions, the linked-Groups picker,
 * the pinned strip, and message Group chips.
 * - `onlyWhenDuplicateName: false` (menus): returns directory name, or `dir · id` / `id` when
 *   both name and directory collide.
 * - `onlyWhenDuplicateName: true` (chips): returns nothing for unique names; for duplicate names,
 *   returns directory name, or `id` only when directories also collide (or are missing on live
 *   Groups). When `fallbackIdOnUnknownDir` is false, historical Groups whose directory cannot be
 *   resolved (`known === false`) stay unqualified.
 */
export function disambiguateGroupLabels(
  items: readonly GroupDisambiguationItem[],
  options: { onlyWhenDuplicateName?: boolean; fallbackIdOnUnknownDir?: boolean } = {},
): Map<string, string | undefined> {
  const { onlyWhenDuplicateName = false, fallbackIdOnUnknownDir = true } = options;
  const normalized = items.map((item) => ({
    groupId: String(item.groupId || "").trim(),
    label: String(item.label || "").trim(),
    dirName: extractGroupDirectoryName(item.scopeUrl),
    known: item.known !== false,
  }));

  const nameCounts = new Map<string, number>();
  const pairCounts = new Map<string, number>();
  for (const entry of normalized) {
    nameCounts.set(entry.label, (nameCounts.get(entry.label) || 0) + 1);
    const pairKey = `${entry.label}\u0000${entry.dirName}`;
    pairCounts.set(pairKey, (pairCounts.get(pairKey) || 0) + 1);
  }

  const result = new Map<string, string | undefined>();
  for (const entry of normalized) {
    const pairKey = `${entry.label}\u0000${entry.dirName}`;
    const ambiguousPair = (pairCounts.get(pairKey) || 0) > 1;
    if (!onlyWhenDuplicateName) {
      result.set(
        entry.groupId,
        ambiguousPair
          ? entry.dirName
            ? `${entry.dirName} · ${entry.groupId}`
            : entry.groupId
          : entry.dirName || undefined,
      );
      continue;
    }
    if ((nameCounts.get(entry.label) || 0) <= 1) {
      result.set(entry.groupId, undefined);
      continue;
    }
    if (entry.dirName && !ambiguousPair) {
      result.set(entry.groupId, entry.dirName);
    } else if (!fallbackIdOnUnknownDir && !entry.known) {
      result.set(entry.groupId, undefined);
    } else {
      result.set(entry.groupId, entry.groupId);
    }
  }
  return result;
}

/** Local Working Groups for Chet "@" mentions: current Group first, then sidebar order. */
export function buildChetGroupMentionSuggestions(
  groups: readonly GroupMeta[],
  selectedGroupId: string,
  filter: string,
): ComposerMentionSuggestion[] {
  const needle = String(filter || "")
    .trim()
    .toLowerCase();
  const currentId = String(selectedGroupId || "").trim();
  const ordered: GroupMeta[] = [];
  const seen = new Set<string>();
  const current = currentId
    ? groups.find((group) => String(group.group_id || "").trim() === currentId)
    : undefined;
  if (current) {
    ordered.push(current);
    seen.add(currentId);
  }
  for (const group of groups) {
    const groupId = String(group.group_id || "").trim();
    if (!groupId || seen.has(groupId)) continue;
    seen.add(groupId);
    ordered.push(group);
  }

  const entries = ordered.map((group) => {
    const groupId = String(group.group_id || "").trim();
    const title = String(group.title || "").trim();
    const topic = String(group.topic || "").trim();
    const label = getGroupRouteDisplayName(group);
    const dirName = extractGroupDirectoryName(group.active_scope_url);
    return { groupId, title, topic, label, dirName, scopeUrl: group.active_scope_url };
  });
  const qualifiers = disambiguateGroupLabels(entries);

  return entries
    .map(
      (entry): ComposerMentionSuggestion => ({
        kind: "group",
        value: entry.groupId,
        label: entry.label,
        description: entry.topic || undefined,
        meta: qualifiers.get(entry.groupId),
        keywords: [entry.groupId, entry.title, entry.topic, entry.dirName].filter(Boolean),
      }),
    )
    .filter((item) => matchesMentionFilter(item, needle));
}

export function buildComposerMentionSuggestions({
  kind,
  filter,
  recipientActors,
  groups,
  remoteGroups = [],
}: {
  kind: ComposerMentionKind;
  filter: string;
  recipientActors: Pick<Actor, "id" | "title">[];
  groups: GroupMeta[];
  remoteGroups?: ConnectMentionGroup[];
}): ComposerMentionSuggestion[] {
  const needle = String(filter || "")
    .trim()
    .toLowerCase();
  return kind === "agent"
    ? buildAgentMentionSuggestions(recipientActors, needle)
    : buildGroupMentionSuggestions(groups, needle, remoteGroups);
}

export function isComposerTaskMentionFilter(filter: string | undefined): filter is string {
  return filter !== undefined && !/^[0-9]+$/.test(filter);
}

function taskNumber(id: string): string {
  return id.slice(1).replace(/^0+(?=[0-9])/, "");
}

export function addComposerTaskMentionSuggestions(
  groups: ComposerMentionSuggestion[],
  filter: string,
  entries: readonly GroupTaskIndexEntry[],
): ComposerMentionSuggestion[] {
  if (!isComposerTaskMentionFilter(filter)) return groups;
  const upper = filter.toUpperCase();
  const byNumber = /^T[0-9]+$/.test(upper);
  // The Group index is already in descending task number order.
  let matches: readonly GroupTaskIndexEntry[];
  if (byNumber) {
    const number = taskNumber(upper);
    matches = entries.filter(
      (entry) => entry.id.startsWith(upper) || taskNumber(entry.id).startsWith(number),
    );
    const exact =
      matches.find((entry) => entry.id === upper) ||
      matches.find((entry) => taskNumber(entry.id) === number);
    if (exact) matches = [exact, ...matches.filter((entry) => entry !== exact)];
  } else if (filter) {
    const needle = filter.toLowerCase();
    matches = entries.filter((entry) => entry.title.toLowerCase().includes(needle));
  } else {
    matches = entries.filter((entry) => entry.status === "active" || entry.status === "planned");
  }
  if (!matches.length) return groups;
  const tasks = matches
    .slice(0, filter ? 8 : 5)
    .map(
      (entry): ComposerMentionSuggestion => ({
        kind: "task",
        value: entry.id,
        label: entry.title,
        taskStatus: entry.status,
      }),
    );
  return byNumber ? [...tasks, ...groups] : [...groups, ...tasks];
}
