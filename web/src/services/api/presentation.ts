import type {
  GroupPresentation,
  PresentationBrowserSurfaceState,
  PresentationCard,
  PresentationRefSnapshot,
  PresentationWorkspaceItem,
  PresentationWorkspaceListing,
} from "../../types";
import {
  apiForm,
  apiJson,
  type ApiResponse,
  asOptionalString,
  asRecord,
  asString,
  normalizePresentation,
  normalizePresentationBrowserSurfaceState,
  normalizePresentationCard,
  withAuthToken,
} from "./base";

export async function fetchPresentation(
  groupId: string,
  init?: RequestInit & { noCache?: boolean },
): Promise<ApiResponse<{ group_id: string; presentation: GroupPresentation }>> {
  const resp = await apiJson<{ group_id?: string; presentation?: unknown }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation`,
    init,
  );
  if (!resp.ok) return resp as ApiResponse<{ group_id: string; presentation: GroupPresentation }>;
  return {
    ok: true,
    result: {
      group_id: asString(resp.result.group_id).trim() || groupId,
      presentation: normalizePresentation(resp.result.presentation),
    },
  };
}

type PresentationMutationResult = {
  group_id: string;
  slot_id?: string;
  cleared_slots?: string[];
  card?: PresentationCard;
  presentation: GroupPresentation;
};

function normalizePresentationMutationResult(
  groupId: string,
  result: {
    group_id?: unknown;
    slot_id?: unknown;
    cleared_slots?: unknown;
    card?: unknown;
    presentation?: unknown;
  },
): PresentationMutationResult {
  return {
    group_id: asString(result.group_id).trim() || groupId,
    slot_id: asOptionalString(result.slot_id) || undefined,
    cleared_slots: Array.isArray(result.cleared_slots)
      ? result.cleared_slots.map((slot) => asString(slot).trim()).filter(Boolean)
      : undefined,
    card: normalizePresentationCard(result.card) || undefined,
    presentation: normalizePresentation(result.presentation),
  };
}

export async function publishPresentationUrl(
  groupId: string,
  payload: { slotId: string; url: string; title?: string; summary?: string },
): Promise<ApiResponse<PresentationMutationResult>> {
  const resp = await apiJson<{
    group_id?: unknown;
    slot_id?: unknown;
    card?: unknown;
    presentation?: unknown;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/presentation/publish`, {
    method: "POST",
    body: JSON.stringify({
      by: "user",
      slot: String(payload.slotId || "").trim() || "auto",
      url: String(payload.url || "").trim(),
      title: String(payload.title || "").trim(),
      summary: String(payload.summary || "").trim(),
    }),
  });
  if (!resp.ok) return resp as ApiResponse<PresentationMutationResult>;
  return { ok: true, result: normalizePresentationMutationResult(groupId, resp.result) };
}

export async function publishPresentationUpload(
  groupId: string,
  payload: { slotId: string; file: File; title?: string; summary?: string },
): Promise<ApiResponse<PresentationMutationResult>> {
  const form = new FormData();
  form.append("by", "user");
  form.append("slot", String(payload.slotId || "").trim() || "auto");
  form.append("title", String(payload.title || "").trim());
  form.append("summary", String(payload.summary || "").trim());
  form.append("file", payload.file);
  const resp = await apiForm<{
    group_id?: unknown;
    slot_id?: unknown;
    card?: unknown;
    presentation?: unknown;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/presentation/publish_upload`, form);
  if (!resp.ok) return resp as ApiResponse<PresentationMutationResult>;
  return { ok: true, result: normalizePresentationMutationResult(groupId, resp.result) };
}

export async function publishPresentationWorkspace(
  groupId: string,
  payload: { slotId: string; path: string; title?: string; summary?: string },
): Promise<ApiResponse<PresentationMutationResult>> {
  const resp = await apiJson<{
    group_id?: unknown;
    slot_id?: unknown;
    card?: unknown;
    presentation?: unknown;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/presentation/publish_workspace`, {
    method: "POST",
    body: JSON.stringify({
      by: "user",
      slot: String(payload.slotId || "").trim() || "auto",
      path: String(payload.path || "").trim(),
      title: String(payload.title || "").trim(),
      summary: String(payload.summary || "").trim(),
    }),
  });
  if (!resp.ok) return resp as ApiResponse<PresentationMutationResult>;
  return { ok: true, result: normalizePresentationMutationResult(groupId, resp.result) };
}

export async function clearPresentationSlot(
  groupId: string,
  slotId: string,
): Promise<ApiResponse<PresentationMutationResult>> {
  const resp = await apiJson<{
    group_id?: unknown;
    cleared_slots?: unknown;
    presentation?: unknown;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/presentation/clear`, {
    method: "POST",
    body: JSON.stringify({ by: "user", slot: String(slotId || "").trim() }),
  });
  if (!resp.ok) return resp as ApiResponse<PresentationMutationResult>;
  return { ok: true, result: normalizePresentationMutationResult(groupId, resp.result) };
}

function normalizePresentationWorkspaceItem(value: unknown): PresentationWorkspaceItem | null {
  const record = asRecord(value);
  if (!record) return null;
  const name = asString(record.name).trim();
  const path = asString(record.path).trim();
  if (!name || !path) return null;
  return { name, path, is_dir: !!record.is_dir, mime_type: asOptionalString(record.mime_type) };
}

export async function fetchPresentationWorkspaceListing(
  groupId: string,
  path = "",
): Promise<ApiResponse<PresentationWorkspaceListing>> {
  const params = new URLSearchParams();
  if (String(path || "").trim()) params.set("path", String(path).trim());
  const suffix = params.toString() ? `?${params.toString()}` : "";
  const resp = await apiJson<{
    root_path?: unknown;
    path?: unknown;
    parent?: unknown;
    items?: unknown;
  }>(`/api/v1/groups/${encodeURIComponent(groupId)}/presentation/workspace/list${suffix}`);
  if (!resp.ok) return resp as ApiResponse<PresentationWorkspaceListing>;
  const items = Array.isArray(resp.result.items)
    ? resp.result.items
        .map((item) => normalizePresentationWorkspaceItem(item))
        .filter((item): item is PresentationWorkspaceItem => !!item)
    : [];
  return {
    ok: true,
    result: {
      root_path: asString(resp.result.root_path).trim(),
      path: asString(resp.result.path).trim(),
      parent:
        typeof resp.result.parent === "string"
          ? String(resp.result.parent)
          : resp.result.parent == null
            ? null
            : String(resp.result.parent),
      items,
    },
  };
}

export function getPresentationAssetUrl(
  groupId: string,
  slotId: string,
  cacheBust?: string | number,
): string {
  const base = withAuthToken(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation/slots/${encodeURIComponent(slotId)}/asset`,
  );
  if (cacheBust === undefined || cacheBust === null || cacheBust === "") return base;
  const separator = base.includes("?") ? "&" : "?";
  return `${base}${separator}v=${encodeURIComponent(String(cacheBust))}`;
}

export function getGroupBlobUrl(groupId: string, relPath: string): string {
  const gid = String(groupId || "").trim();
  const normalized = String(relPath || "").trim();
  if (!gid || !normalized.startsWith("state/blobs/")) return "";
  const blobName = normalized.split("/").pop() || "";
  if (!blobName) return "";
  return withAuthToken(
    `/api/v1/groups/${encodeURIComponent(gid)}/blobs/${encodeURIComponent(blobName)}`,
  );
}

export async function fetchPresentationBrowserSurfaceSession(
  groupId: string,
  slotId: string,
): Promise<ApiResponse<{ group_id: string; browser_surface: PresentationBrowserSurfaceState }>> {
  const resp = await apiJson<{ group_id?: unknown; browser_surface?: unknown }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation/browser_surface/session?slot=${encodeURIComponent(slotId)}`,
  );
  if (!resp.ok)
    return resp as ApiResponse<{
      group_id: string;
      browser_surface: PresentationBrowserSurfaceState;
    }>;
  return {
    ok: true,
    result: {
      group_id: asString(resp.result.group_id).trim() || groupId,
      browser_surface: normalizePresentationBrowserSurfaceState(resp.result.browser_surface),
    },
  };
}

export async function startPresentationBrowserSurfaceSession(
  groupId: string,
  payload: {
    slotId: string;
    url: string;
    width?: number;
    height?: number;
    reuseExistingSession?: boolean;
  },
): Promise<ApiResponse<{ group_id: string; browser_surface: PresentationBrowserSurfaceState }>> {
  const resp = await apiJson<{ group_id?: unknown; browser_surface?: unknown }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation/browser_surface/session`,
    {
      method: "POST",
      body: JSON.stringify({
        by: "user",
        slot: String(payload.slotId || "").trim(),
        url: String(payload.url || "").trim(),
        width: Number.isFinite(Number(payload.width)) ? Number(payload.width) : 1280,
        height: Number.isFinite(Number(payload.height)) ? Number(payload.height) : 800,
        ...(payload.reuseExistingSession ? { reuse_existing: true } : {}),
      }),
    },
  );
  if (!resp.ok)
    return resp as ApiResponse<{
      group_id: string;
      browser_surface: PresentationBrowserSurfaceState;
    }>;
  return {
    ok: true,
    result: {
      group_id: asString(resp.result.group_id).trim() || groupId,
      browser_surface: normalizePresentationBrowserSurfaceState(resp.result.browser_surface),
    },
  };
}

export async function uploadPresentationReferenceSnapshot(
  groupId: string,
  payload: {
    slotId: string;
    file: File;
    source?: string;
    capturedAt?: string;
    width?: number;
    height?: number;
  },
): Promise<ApiResponse<{ group_id: string; snapshot: PresentationRefSnapshot }>> {
  const form = new FormData();
  form.append("by", "user");
  form.append("slot", String(payload.slotId || "").trim());
  form.append("source", String(payload.source || "").trim() || "browser_surface");
  form.append("captured_at", String(payload.capturedAt || "").trim());
  form.append("width", String(Number.isFinite(Number(payload.width)) ? Number(payload.width) : 0));
  form.append(
    "height",
    String(Number.isFinite(Number(payload.height)) ? Number(payload.height) : 0),
  );
  form.append("file", payload.file);
  const resp = await apiForm<{ group_id?: unknown; snapshot?: unknown }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation/ref_snapshot`,
    form,
  );
  if (!resp.ok) return resp as ApiResponse<{ group_id: string; snapshot: PresentationRefSnapshot }>;
  const snapshot = asRecord(resp.result.snapshot);
  return {
    ok: true,
    result: {
      group_id: asString(resp.result.group_id).trim() || groupId,
      snapshot: {
        path: asString(snapshot?.path).trim(),
        mime_type: asOptionalString(snapshot?.mime_type) || undefined,
        bytes: Number.isFinite(Number(snapshot?.bytes)) ? Number(snapshot?.bytes) : undefined,
        sha256: asOptionalString(snapshot?.sha256) || undefined,
        width: Number.isFinite(Number(snapshot?.width)) ? Number(snapshot?.width) : undefined,
        height: Number.isFinite(Number(snapshot?.height)) ? Number(snapshot?.height) : undefined,
        captured_at: asOptionalString(snapshot?.captured_at) || undefined,
        source: asOptionalString(snapshot?.source) || undefined,
      },
    },
  };
}

export async function closePresentationBrowserSurfaceSession(
  groupId: string,
  slotId: string,
): Promise<
  ApiResponse<{
    group_id: string;
    closed: boolean;
    browser_surface: PresentationBrowserSurfaceState;
  }>
> {
  const resp = await apiJson<{ group_id?: unknown; closed?: unknown; browser_surface?: unknown }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/presentation/browser_surface/session/close`,
    { method: "POST", body: JSON.stringify({ by: "user", slot: String(slotId || "").trim() }) },
  );
  if (!resp.ok) {
    return resp as ApiResponse<{
      group_id: string;
      closed: boolean;
      browser_surface: PresentationBrowserSurfaceState;
    }>;
  }
  return {
    ok: true,
    result: {
      group_id: asString(resp.result.group_id).trim() || groupId,
      closed: !!resp.result.closed,
      browser_surface: normalizePresentationBrowserSurfaceState(resp.result.browser_surface),
    },
  };
}

export function getPresentationBrowserSurfaceWebSocketUrl(groupId: string, slotId: string): string {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  const base = `${protocol}//${window.location.host}/api/v1/groups/${encodeURIComponent(groupId)}/presentation/browser_surface/ws?slot=${encodeURIComponent(slotId)}`;
  return withAuthToken(base);
}
