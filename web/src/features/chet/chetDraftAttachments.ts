import {
  pruneComposerGroupMentionTokens,
  type ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import { partitionReadableAttachments } from "../../hooks/useDragDrop";
import {
  CHET_MAX_ATTACHMENTS,
  CHET_MAX_GROUPS,
  uploadChetAttachment,
  type ChetAttachment,
  type ChetGroupContext,
} from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import type { GroupDoc, GroupMeta } from "../../types";
import { newClientId } from "../../utils/clientId";
import type { ChetPendingRequest } from "./chetDraft";
import type { ChetRecord, ChetTextRequest } from "../../services/api/chet";

/** Single-file upload limit aligned with Working Group attachments (100 MiB). */
export const CHET_MAX_FILE_MB = 100;
export const CHET_MAX_FILE_BYTES = CHET_MAX_FILE_MB * 1024 * 1024;

/** Returns true when a DragEvent's DataTransfer carries files. */
export function hasDragTransferFiles(dt: DataTransfer | null | undefined): boolean {
  if (!dt) return false;
  try {
    if (dt.types && Array.from(dt.types).includes("Files")) return true;
    if (dt.items && Array.from(dt.items).some((item) => item.kind === "file")) return true;
  } catch {
    // Ignore restricted drag dataTransfer access.
  }
  return Boolean(dt.files && dt.files.length > 0);
}

/** Synthetic panelGroupId used by Chet's AttachmentLightbox and ComposerFileTray. */
export function chetPreviewPanelGroupId(chetId?: string): string {
  return chetId ? `__chet__:${chetId}` : "__chet__:default";
}

export function mergeAppendedRecords(current: ChetRecord[], appended: ChetRecord[]): ChetRecord[] {
  if (!appended.length) return current;
  const known = new Set(current.map((record) => record.id));
  const fresh = appended.filter((record) => !known.has(record.id));
  return fresh.length ? [...current, ...fresh] : current;
}

export function extractRequestIds(records: readonly ChetRecord[]): Set<string> {
  return new Set(
    records
      .filter((record) => record.kind === "input" || record.kind === "voice_delegation")
      .map((record) => record.id),
  );
}

export function chetStorageWorks(): boolean {
  try {
    // Outside the pending prefix, so other tabs do not take the probe for a send.
    const probe = "cccc.chet.storage-probe";
    window.localStorage.setItem(probe, "1");
    window.localStorage.removeItem(probe);
    return true;
  } catch {
    return false;
  }
}

export function createPendingEntry(
  request: ChetTextRequest,
  id = newClientId(),
): ChetPendingRequest {
  return { id, request, state: "unknown", createdAt: new Date().toISOString() };
}

export function appendDraftText(current: string, text: string): string {
  return current.trim() ? `${current.replace(/\s+$/, "")}\n\n${text}` : text;
}

export type ChetUploadProgress = { completed: number; total: number; currentName: string };

/** A refusal before registration: the message came back to the composer. */
export type ChetComposerProblem = {
  code: string;
  message: string;
  recoveryOwners: ProcessRecoveryOwner[];
};

/** Why a sent request is still held by this browser. */
export type ChetSendProblem =
  | { kind: "unknown"; code: string; message: string }
  /** A retry was refused, but the earlier attempt may still have registered. */
  | { kind: "retry_refused"; code: string; message: string; recoveryOwners: ProcessRecoveryOwner[] }
  | { kind: "conflict"; code: string; message: string };

export type ChetLifecycleAction = "start" | "stop" | "restart";

export type ChetLifecycleFailure = {
  action: ChetLifecycleAction;
  code: string;
  message: string;
  details?: unknown;
  /** The session a restart failed on; another running session later makes the failure stale. */
  generation?: string;
};

/**
 * Resolves pinned Group IDs against local groups.
 * Once the Group list is loaded, deleted/unknown IDs are omitted so only sendable groups show.
 * While the Group list has not finished loading yet, pinned IDs from the host are preserved
 * as-is (the host GET already strips deleted Groups) so early sends never silently drop pins.
 */
export function resolveChetLinkedGroups(
  linkedGroupIds: readonly string[],
  groups: readonly GroupMeta[],
  groupDoc: GroupDoc | null,
  groupsLoaded = true,
): ChetGroupContext[] {
  if (!linkedGroupIds.length) return [];
  const byId = new Map<string, GroupMeta>();
  for (const group of groups) {
    const id = String(group.group_id || "").trim();
    if (id) byId.set(id, group);
  }
  const listResolved = groupsLoaded || byId.size > 0;
  const seen = new Set<string>();
  const resolved: ChetGroupContext[] = [];
  for (const rawId of linkedGroupIds) {
    const id = String(rawId || "").trim();
    if (!id || seen.has(id)) continue;
    const doc = groupDoc?.group_id === id ? groupDoc : null;
    const meta = byId.get(id);
    if (listResolved && !meta && !doc) continue;
    seen.add(id);
    const title = doc?.title?.trim() || meta?.title?.trim() || id;
    resolved.push({ group_id: id, group_title: title, scope_key: doc?.active_scope_key || null });
    if (resolved.length >= CHET_MAX_GROUPS) break;
  }
  return resolved;
}

/**
 * Merges pinned Groups (first, preserving order) with inline @group mentions (second, deduplicated).
 * Reports overflow when the combined unique count exceeds CHET_MAX_GROUPS instead of silently dropping mentions.
 */
export function mergeChetRequestGroups(
  linkedGroupIds: readonly string[],
  text: string,
  tokens: readonly ComposerGroupMentionToken[],
  groups: readonly GroupMeta[],
  groupDoc: GroupDoc | null,
  groupsLoaded = true,
): { groups: ChetGroupContext[]; overflow: number } {
  const pinned = resolveChetLinkedGroups(linkedGroupIds, groups, groupDoc, groupsLoaded);
  const mentioned = resolveChetMentionedGroups(text, tokens, groups, groupDoc);
  const seen = new Set<string>();
  const merged: ChetGroupContext[] = [];
  for (const group of [...pinned, ...mentioned]) {
    if (seen.has(group.group_id)) continue;
    seen.add(group.group_id);
    merged.push(group);
  }
  const overflow = Math.max(0, merged.length - CHET_MAX_GROUPS);
  return { groups: merged.slice(0, CHET_MAX_GROUPS), overflow };
}

/** Resolves live @group tokens in order into deduplicated ChetGroupContext payloads (capped at 10). */
export function resolveChetMentionedGroups(
  text: string,
  tokens: readonly ComposerGroupMentionToken[],
  groups: readonly GroupMeta[],
  groupDoc: GroupDoc | null,
): ChetGroupContext[] {
  const live = pruneComposerGroupMentionTokens({ text, tokens: [...tokens] });
  if (!live.length) return [];
  const byId = new Map<string, GroupMeta>();
  for (const group of groups) {
    const id = String(group.group_id || "").trim();
    if (id) byId.set(id, group);
  }
  const seen = new Set<string>();
  const resolved: ChetGroupContext[] = [];
  for (const token of [...live].sort((a, b) => a.start - b.start)) {
    const id = String(token.groupId || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const doc = groupDoc?.group_id === id ? groupDoc : null;
    const meta = byId.get(id);
    const title =
      doc?.title?.trim() || meta?.title?.trim() || token.token.replace(/^[@#]/, "").trim() || id;
    resolved.push({ group_id: id, group_title: title, scope_key: doc?.active_scope_key || null });
    if (resolved.length >= CHET_MAX_GROUPS) break;
  }
  return resolved;
}

/** Validates incoming files against readability, single-file size limit, and per-message count limit. */
export async function partitionChetFiles(
  incoming: readonly File[],
  existingCount: number,
  maxCount = CHET_MAX_ATTACHMENTS,
  maxFileBytes = CHET_MAX_FILE_BYTES,
): Promise<{ accepted: File[]; folders: File[]; tooLarge: File[]; overflow: File[] }> {
  const files = Array.from(incoming || []);
  if (!files.length) return { accepted: [], folders: [], tooLarge: [], overflow: [] };
  const { readable, folders } = await partitionReadableAttachments(files);
  const tooLarge: File[] = [];
  const sized: File[] = [];
  for (const file of readable) {
    if (file.size > maxFileBytes) tooLarge.push(file);
    else sized.push(file);
  }
  const remaining = Math.max(0, maxCount - Math.max(0, existingCount));
  const accepted = sized.slice(0, remaining);
  const overflow = sized.slice(remaining);
  return { accepted, folders, tooLarge, overflow };
}

/** Uploads attachments sequentially, reusing cached server metadata for files already uploaded in this draft. */
export async function uploadChetAttachments(
  files: readonly File[],
  cache: WeakMap<File, ChetAttachment>,
  chet: string | undefined,
  onProgress: (progress: ChetUploadProgress) => void,
  signal?: AbortSignal,
): Promise<
  | { ok: true; attachments: ChetAttachment[] }
  | { ok: false; aborted: true }
  | { ok: false; aborted?: false; code: string; message: string; fileName: string }
> {
  const total = files.length;
  const uploaded: ChetAttachment[] = [];
  for (let index = 0; index < total; index += 1) {
    if (signal?.aborted) return { ok: false, aborted: true };
    const file = files[index];
    const cached = cache.get(file);
    if (cached) {
      uploaded.push(cached);
      onProgress({ completed: index + 1, total, currentName: file.name });
      continue;
    }
    onProgress({ completed: index, total, currentName: file.name });
    const response = await uploadChetAttachment(file, chet, signal);
    if (signal?.aborted) return { ok: false, aborted: true };
    if (!response.ok) {
      return {
        ok: false,
        code: response.error.code,
        message: response.error.message,
        fileName: file.name,
      };
    }
    cache.set(file, response.result);
    uploaded.push(response.result);
    onProgress({ completed: index + 1, total, currentName: file.name });
  }
  return { ok: true, attachments: uploaded };
}

/** Builds a ChetTextRequest with optional merged groups and attachments. */
export function buildChetTextRequest(
  text: string,
  groups: readonly ChetGroupContext[],
  attachments: readonly ChetAttachment[],
): ChetTextRequest {
  return {
    text,
    context: null,
    ...(groups.length ? { groups: [...groups] } : {}),
    ...(attachments.length ? { attachments: [...attachments] } : {}),
  };
}
