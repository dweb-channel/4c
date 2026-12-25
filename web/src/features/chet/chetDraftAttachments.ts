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
import type { GroupDoc, GroupMeta } from "../../types";
import { newClientId } from "../../utils/clientId";
import type { ChetPendingRequest } from "./chetDraft";
import type { ChetRecord, ChetTextRequest } from "../../services/api/chet";

/** Single-file upload limit aligned with Working Group attachments (100 MiB). */
export const CHET_MAX_FILE_MB = 100;
export const CHET_MAX_FILE_BYTES = CHET_MAX_FILE_MB * 1024 * 1024;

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
): Promise<
  | { ok: true; attachments: ChetAttachment[] }
  | { ok: false; code: string; message: string; fileName: string }
> {
  const total = files.length;
  const uploaded: ChetAttachment[] = [];
  for (let index = 0; index < total; index += 1) {
    const file = files[index];
    const cached = cache.get(file);
    if (cached) {
      uploaded.push(cached);
      onProgress({ completed: index + 1, total, currentName: file.name });
      continue;
    }
    onProgress({ completed: index, total, currentName: file.name });
    const response = await uploadChetAttachment(file, chet);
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
