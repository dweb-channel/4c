import type { GroupDoc, GroupMeta, SharedAgentPresenceState } from "../../types";
import {
  apiForm,
  apiJson,
  type ApiResponse,
  clearActorsReadOnlyRequest,
  clearGroupsReadRequest,
  clearSharedReadRequest,
  filenameFromContentDisposition,
  groupPromptsRequestKey,
  groupsRequestKey,
  RECENT_BOOTSTRAP_READ_TTL_MS,
  reuseRecentReadRequest,
  reuseSharedReadRequest,
  withAuthToken,
} from "./base";
import { routeRead } from "../lan/lanRoute";
import type { GroupLayout } from "./groupLayout";

export {
  assistantStateRequestKey,
  normalizeAssistantStateResult,
  normalizeAssistantVoiceDocument,
} from "./assistantNormalizers";
export * from "./voiceAssistant";
export * from "./presentation";

export async function fetchGroups() {
  return reuseRecentReadRequest(groupsRequestKey(), RECENT_BOOTSTRAP_READ_TTL_MS, () =>
    apiJson<{ groups: GroupMeta[]; group_layout?: GroupLayout | null }>("/api/v1/groups"),
  );
}

export async function fetchGroup(groupId: string, init?: RequestInit & { noCache?: boolean }) {
  return apiJson<{ group: GroupDoc; agent_states?: Record<string, SharedAgentPresenceState> }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}`,
    init,
  );
}

export type GroupCopyPreviewActor = {
  id?: string;
  title?: string;
  runtime?: string;
  runner?: string;
  enabled?: boolean;
  native_session: boolean;
};

export type GroupCopyPreview = {
  manifest?: Record<string, unknown>;
  source_group_id?: string;
  source_title?: string;
  actor_count?: number;
  actors?: GroupCopyPreviewActor[];
  source_workspace_root?: string;
  workspace_root_exists?: boolean;
  group_id_conflict?: boolean;
  target_default_scope_conflict?: boolean;
  requires_reconnect?: {
    chatgpt_web_model?: boolean;
    grok_web_model?: boolean;
    native_sessions?: boolean;
  };
  workspace_included?: boolean;
  contains_secrets?: boolean;
  runtime_reset?: {
    actors_stopped?: boolean;
    group_running?: boolean;
    group_state?: string;
    browser_sessions_cleared?: boolean;
    runtime_sessions_cleared?: boolean;
  };
};

export type GroupCopyPreviewResult = {
  preview?: GroupCopyPreview;
  upload_id?: string;
  package_size_bytes?: number;
};

export type GroupCopyImportResult = {
  group_id: string;
  source_group_id?: string;
  group_id_conflict?: boolean;
  workspace_root?: string;
  active_scope_key?: string;
};

export async function exportGroupCopy(
  groupId: string,
): Promise<ApiResponse<{ blob: Blob; filename: string }>> {
  try {
    const address = withAuthToken(`/api/v1/groups/${encodeURIComponent(groupId)}/copy/export`);
    return await routeRead(address, {}, async (resp) => {
      if (!resp.ok) {
        let message = `Server returned ${resp.status}`;
        try {
          const data = await resp.json();
          message = String(data?.error?.message || data?.detail?.message || message);
        } catch {
          void 0;
        }
        return { ok: false as const, error: { code: "COPY_EXPORT_FAILED", message } };
      }
      const filename = filenameFromContentDisposition(
        resp.headers.get("content-disposition") || "",
        `cccc-group-${groupId}.zip`,
      );
      return { ok: true as const, result: { blob: await resp.blob(), filename } };
    });
  } catch (error) {
    return {
      ok: false,
      error: {
        code: "NETWORK_ERROR",
        message: error instanceof Error ? error.message : "Network request failed",
      },
    };
  }
}

export async function previewGroupCopy(file: File) {
  const form = new FormData();
  form.append("file", file);
  return apiForm<GroupCopyPreviewResult>("/api/v1/groups/copy/preview_import", form);
}

export type GroupCopyImportSource = File | { file?: File | null; uploadId?: string };

export async function importGroupCopy(
  source: GroupCopyImportSource,
  workspaceRoot: string,
  title: string,
) {
  clearGroupsReadRequest();
  const form = new FormData();
  form.append("workspace_root", workspaceRoot);
  form.append("title", title || "");
  form.append("by", "user");
  if (typeof File !== "undefined" && source instanceof File) {
    form.append("file", source);
  } else {
    const stagedSource = source as { file?: File | null; uploadId?: string };
    const uploadId = String(stagedSource.uploadId || "").trim();
    if (uploadId) {
      form.append("upload_id", uploadId);
    } else if (stagedSource.file) {
      form.append("file", stagedSource.file);
    }
  }
  return apiForm<GroupCopyImportResult>("/api/v1/groups/copy/import", form);
}

export async function cleanupGroupCopyUpload(uploadId: string) {
  return apiJson<{ upload_id: string; deleted: boolean }>(
    `/api/v1/groups/copy/uploads/${encodeURIComponent(uploadId)}`,
    { method: "DELETE" },
  );
}

export async function updateGroup(groupId: string, title: string, topic: string) {
  clearGroupsReadRequest();
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}`, {
    method: "PUT",
    body: JSON.stringify({ title: title.trim(), topic: topic.trim(), by: "user" }),
  });
}

export interface DeleteGroupWorkspaceItem {
  path: string;
  kind: "file" | "dir";
  reason: "unsaved" | "unreached_owner" | "ignored";
}

export interface GroupDeletePreview {
  group_id: string;
  shared_member: boolean;
  is_owner: boolean;
  has_managed_workspace: boolean;
  workspace_path?: string;
  safe_to_delete_workspace: boolean;
  owner_reachable: boolean;
  unsynced_total: number;
  unsynced_items?: DeleteGroupWorkspaceItem[];
  workspace_fingerprint?: string;
  /** Absent when the daemon is older than this page. */
  reclaimable_bytes?: number;
}

export interface DeleteGroupWorkspaceOptions {
  workspaceAction?: "keep" | "auto" | "delete";
  workspaceFingerprint?: string;
}

export interface DeleteGroupResult {
  group_id?: string;
  deleted?: boolean;
  workspace?: {
    status: "none" | "deleted" | "kept" | "kept_owner" | "kept_changed" | "delete_failed";
    path?: string;
    message?: string;
  };
}

export async function previewDeleteGroup(groupId: string) {
  return apiJson<GroupDeletePreview>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/delete_preview?by=user`,
  );
}

export async function deleteGroup(groupId: string, options?: DeleteGroupWorkspaceOptions) {
  clearGroupsReadRequest();
  const params = new URLSearchParams({ confirm: groupId, by: "user" });
  if (options?.workspaceAction) params.set("workspace_action", options.workspaceAction);
  if (options?.workspaceFingerprint)
    params.set("workspace_fingerprint", options.workspaceFingerprint);
  return apiJson<DeleteGroupResult>(
    `/api/v1/groups/${encodeURIComponent(groupId)}?${params.toString()}`,
    { method: "DELETE" },
  );
}

export interface GroupClearResult {
  group_id?: string;
  /** The Group is empty, but some of its old files are still on disk. */
  cleanup_error?: string | null;
}

export async function clearGroupData(groupId: string) {
  clearActorsReadOnlyRequest(groupId);
  clearGroupsReadRequest();
  return apiJson<GroupClearResult>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/clear?confirm=${encodeURIComponent(groupId)}`,
    { method: "POST" },
  );
}

export type AttachScopeResult = {
  group_id: string;
  scope_key: string;
  title?: string;
  scope: { scope_key: string; url: string; label: string; git_remote: string };
};

export async function attachScope(groupId: string, path: string, options?: { activate?: boolean }) {
  return apiJson<AttachScopeResult>(`/api/v1/groups/${encodeURIComponent(groupId)}/attach`, {
    method: "POST",
    body: JSON.stringify({ path, by: "user", activate: options?.activate }),
  });
}

export async function startGroup(groupId: string) {
  clearActorsReadOnlyRequest(groupId);
  clearGroupsReadRequest();
  return apiJson<{
    group: GroupDoc;
    /** Enabled members skipped because their configured runtime has retired. */
    skipped_retired_actor_ids?: string[];
    /** Each member whose start began a new conversation instead of its saved one. */
    runtime_sessions_replaced?: Array<{
      actor_id: string;
      at: string;
      reasons: string[];
      message?: string;
    }>;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/start?by=user`, { method: "POST" });
}

export async function stopGroup(groupId: string) {
  clearActorsReadOnlyRequest(groupId);
  clearGroupsReadRequest();
  return apiJson<{ group: GroupDoc }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/stop?by=user`,
    { method: "POST" },
  );
}

/** Makes a visible member the Foreman; the daemon accepts it only while the whole Group is stopped. */
export async function setGroupForeman(groupId: string, actorId: string) {
  clearActorsReadOnlyRequest(groupId);
  return apiJson<{
    group_id: string;
    previous_foreman_id: string;
    foreman_id: string;
    changed: boolean;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/foreman`, {
    method: "POST",
    body: JSON.stringify({ actor_id: actorId }),
  });
}

export async function setGroupState(groupId: string, state: "active" | "idle" | "paused") {
  clearActorsReadOnlyRequest(groupId);
  clearGroupsReadRequest();
  return apiJson<{ group: GroupDoc }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/state?state=${encodeURIComponent(state)}&by=user`,
    { method: "POST" },
  );
}

export type GroupPromptKind = "preamble" | "help";

export type GroupPromptInfo = {
  kind: GroupPromptKind;
  source: "home" | "builtin";
  filename: string;
  path?: string | null;
  content: string;
};

export type GroupPromptsResponse = { preamble: GroupPromptInfo; help: GroupPromptInfo };

export type PromptUpdateOptions = { editorMode?: "structured" | "raw"; changedBlocks?: string[] };

export async function fetchGroupPrompts(groupId: string) {
  const gid = String(groupId || "").trim();
  return reuseSharedReadRequest(groupPromptsRequestKey(gid), () =>
    apiJson<GroupPromptsResponse>(`/api/v1/groups/${encodeURIComponent(gid)}/prompts`),
  );
}

export async function updateGroupPrompt(
  groupId: string,
  kind: GroupPromptKind,
  content: string,
  opts?: PromptUpdateOptions,
) {
  clearSharedReadRequest(groupPromptsRequestKey(groupId));
  const body: Record<string, unknown> = { content, by: "user" };
  if (opts?.editorMode) body.editor_mode = opts.editorMode;
  if (Array.isArray(opts?.changedBlocks)) body.changed_blocks = opts.changedBlocks;
  try {
    return await apiJson<GroupPromptInfo>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/prompts/${kind}`,
      { method: "PUT", body: JSON.stringify(body) },
    );
  } finally {
    clearSharedReadRequest(groupPromptsRequestKey(groupId));
  }
}

export async function resetGroupPrompt(groupId: string, kind: GroupPromptKind) {
  clearSharedReadRequest(groupPromptsRequestKey(groupId));
  try {
    return await apiJson<GroupPromptInfo>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/prompts/${kind}?confirm=${encodeURIComponent(kind)}`,
      { method: "DELETE" },
    );
  } finally {
    clearSharedReadRequest(groupPromptsRequestKey(groupId));
  }
}
