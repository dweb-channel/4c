import type { ComposerGroupMentionToken } from "../../hooks/composerGroupMentions";
import {
  isChetAttachment,
  type ChetAttachment,
  type ChetGroupContext,
  type ChetTextRequest,
} from "../../services/api/chet";

/**
 * A sent request this browser has not yet seen in history. `unknown`: the registration may
 * or may not have happened, so only a retry with the same ID is safe. `registered`: the host
 * accepted it and history will show it. Each request has its own key, so tabs sending at
 * the same time cannot overwrite each other's IDs.
 */
export type ChetPendingRequest = {
  id: string;
  request: ChetTextRequest;
  state: "registered" | "unknown";
  createdAt: string;
};

/** The unsent text, kept only in this browser. Its tabs share one draft. */
export const CHET_DRAFT_KEY = "cccc.chet.draft.v1";
export const CHET_GROUPS_KEY = "cccc.chet.groups.v1";
export const CHET_PENDING_PREFIX = "cccc.chet.pending.";
/** Where this browser had read history to with the conversation open: the host's cursor. */
export const CHET_SEEN_KEY = "cccc.chet.seen.v2";

/** Where one Chet's draft, sends and place in history are kept; the first keeps its old keys. */
export type ChetStorageKeys = { draft: string; groups: string; pending: string; seen: string };
export const FIRST_CHET_KEYS: ChetStorageKeys = {
  draft: CHET_DRAFT_KEY,
  groups: CHET_GROUPS_KEY,
  pending: CHET_PENDING_PREFIX,
  seen: CHET_SEEN_KEY,
};
export function chetStorageKeys(chet?: string): ChetStorageKeys {
  if (!chet) return FIRST_CHET_KEYS;
  // Outside the first Chet's prefixes, so neither reads the other's sends.
  const prefix = `cccc.chets.${chet}.`;
  return {
    draft: `${prefix}draft`,
    groups: `${prefix}groups`,
    pending: `${prefix}pending.`,
    seen: `${prefix}seen`,
  };
}

/** Null when nothing was seen here, or this browser gives no storage access. */
export function loadChetSeen(keys = FIRST_CHET_KEYS): string | null {
  try {
    return window.localStorage.getItem(keys.seen) || null;
  } catch {
    return null;
  }
}

/** Stores `cursor` unless another tab has read further; returns what is stored now. */
export function saveChetSeen(cursor: string, keys = FIRST_CHET_KEYS): string {
  try {
    const current = window.localStorage.getItem(keys.seen);
    if (current && !chetCursorAhead(cursor, current)) return current;
    window.localStorage.setItem(keys.seen, cursor);
  } catch {
    // Without storage, what was seen lasts as long as this page.
  }
  return cursor;
}

/** Forgets `cursor` if it is still the one stored; history no longer has that place. */
export function forgetChetSeen(cursor: string, keys = FIRST_CHET_KEYS): void {
  try {
    if (window.localStorage.getItem(keys.seen) === cursor) {
      window.localStorage.removeItem(keys.seen);
    }
  } catch {
    // Nothing is stored.
  }
}

/**
 * Whether `next` is further on than `current`. The API keeps cursors opaque; this page ships
 * with a host whose cursors are positions in history, and uses that only so a tab that has
 * read less does not move what was seen back. Cursors it cannot compare count as further on:
 * moving back can only mark something seen as new again, never hide something new.
 */
export function chetCursorAhead(next: string, current: string): boolean {
  const position = /^\d+$/;
  if (!position.test(next) || !position.test(current)) return true;
  return BigInt(next) > BigInt(current);
}

function isContext(value: unknown): value is ChetGroupContext {
  if (!value || typeof value !== "object") return false;
  const context = value as Record<string, unknown>;
  return (
    typeof context.group_id === "string" &&
    typeof context.group_title === "string" &&
    (context.scope_key === null ||
      context.scope_key === undefined ||
      typeof context.scope_key === "string")
  );
}

function isGroupMentionToken(value: unknown): value is ComposerGroupMentionToken {
  if (!value || typeof value !== "object") return false;
  const entry = value as Record<string, unknown>;
  return (
    typeof entry.groupId === "string" &&
    entry.groupId.trim().length > 0 &&
    typeof entry.token === "string" &&
    entry.token.trim().length > 0 &&
    typeof entry.start === "number" &&
    Number.isFinite(entry.start) &&
    entry.start >= 0 &&
    typeof entry.end === "number" &&
    Number.isFinite(entry.end) &&
    entry.end > entry.start
  );
}

export function parseChetGroupTokens(raw: string | null): ComposerGroupMentionToken[] {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(isGroupMentionToken)
      .map((token) => ({
        groupId: token.groupId,
        token: token.token,
        start: token.start,
        end: token.end,
      }));
  } catch {
    return [];
  }
}

export function loadChetGroupTokens(keys = FIRST_CHET_KEYS): ComposerGroupMentionToken[] {
  try {
    return parseChetGroupTokens(window.localStorage.getItem(keys.groups));
  } catch {
    return [];
  }
}

export function saveChetGroupTokens(
  tokens: readonly ComposerGroupMentionToken[],
  keys = FIRST_CHET_KEYS,
): boolean {
  try {
    if (!tokens.length) window.localStorage.removeItem(keys.groups);
    else window.localStorage.setItem(keys.groups, JSON.stringify(tokens));
    return true;
  } catch {
    return false;
  }
}

export function parseChetPending(id: string, raw: string | null): ChetPendingRequest | null {
  if (!raw) return null;
  try {
    const value = JSON.parse(raw) as Record<string, unknown>;
    const request = value.request as Record<string, unknown> | null | undefined;
    if (
      !request ||
      typeof request.text !== "string" ||
      !(request.context === null || isContext(request.context))
    ) {
      return null;
    }
    const groups = Array.isArray(request.groups)
      ? request.groups
          .filter(isContext)
          .map((group) => ({
            group_id: group.group_id,
            group_title: group.group_title,
            scope_key: group.scope_key ?? null,
          }))
      : undefined;
    const attachments: ChetAttachment[] | undefined = Array.isArray(request.attachments)
      ? request.attachments.filter(isChetAttachment)
      : undefined;
    return {
      id,
      request: {
        text: request.text,
        context: request.context,
        ...(groups?.length ? { groups } : {}),
        ...(attachments?.length ? { attachments } : {}),
      },
      state: value.state === "registered" ? "registered" : "unknown",
      createdAt: typeof value.createdAt === "string" ? value.createdAt : "",
    };
  } catch {
    return null;
  }
}

/** The stored draft, or null when this browser gives no storage access. */
export function loadChetDraft(keys = FIRST_CHET_KEYS): string | null {
  try {
    return window.localStorage.getItem(keys.draft) ?? "";
  } catch {
    return null;
  }
}

/** Returns false when this browser keeps no storage; the draft then lives only in the page. */
export function saveChetDraft(text: string, keys = FIRST_CHET_KEYS): boolean {
  try {
    if (!text) window.localStorage.removeItem(keys.draft);
    else window.localStorage.setItem(keys.draft, text);
    return true;
  } catch {
    return false;
  }
}

export function loadChetPending(keys = FIRST_CHET_KEYS): ChetPendingRequest[] {
  try {
    const pending: ChetPendingRequest[] = [];
    for (let index = 0; index < window.localStorage.length; index += 1) {
      const key = window.localStorage.key(index);
      if (!key?.startsWith(keys.pending)) continue;
      const entry = parseChetPending(
        key.slice(keys.pending.length),
        window.localStorage.getItem(key),
      );
      if (entry) pending.push(entry);
    }
    return pending.sort((left, right) => left.createdAt.localeCompare(right.createdAt));
  } catch {
    return [];
  }
}

/** Returns false when the ID cannot outlive this page. */
export function saveChetPending(entry: ChetPendingRequest, keys = FIRST_CHET_KEYS): boolean {
  try {
    const { request, state, createdAt } = entry;
    window.localStorage.setItem(
      keys.pending + entry.id,
      JSON.stringify({ request, state, createdAt }),
    );
    return true;
  } catch {
    return false;
  }
}

export function removeChetPending(id: string, keys = FIRST_CHET_KEYS): void {
  try {
    window.localStorage.removeItem(keys.pending + id);
  } catch {
    // Nothing was stored.
  }
}
