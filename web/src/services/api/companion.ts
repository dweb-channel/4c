import { apiJson, type ApiResponse } from "./base";

export type NeedsYouKind = "waiting_approval" | "waiting_reply" | "member_error" | "done_unread";

export type NeedsYouItem = {
  host_id: string;
  group_id: string;
  actor_id: string;
  kind: NeedsYouKind;
  since: string;
  summary: string;
  action_payload: Record<string, unknown>;
  resolution_event_id?: string | null;
};

export type GroupNeedsYouCounts = {
  group_id: string;
  title: string;
  unread_count: number;
  running_count: number;
  needs_you_count: number;
};

export type NeedsYouWaitingTask = {
  group_id: string;
  task_id: string;
  title: string;
  assignee?: string;
  updated_at: string;
};

export type NeedsYouChetApproval = {
  chet_id?: string;
  generation: string;
  request_id: string;
  title: string;
  kind?: string;
  since: string;
};

export type NeedsYouSummary = {
  host_id: string;
  generated_at: string;
  total_count: number;
  items: NeedsYouItem[];
  groups: GroupNeedsYouCounts[];
  waiting_tasks?: NeedsYouWaitingTask[];
  chet_approvals?: NeedsYouChetApproval[];
};

export type DeviceScope = "read" | "reply" | "approve";

export const ALL_DEVICE_SCOPES: readonly DeviceScope[] = ["read", "reply", "approve"] as const;

export type PairingSessionCreateRequest = {
  label?: string;
  scopes: DeviceScope[];
  allowed_groups?: string[];
  ttl_seconds?: number;
  base_url?: string;
};

export type PairingSessionResponse = {
  pairing_id: string;
  pairing_code: string;
  host_id: string;
  host_public_key: string;
  label: string;
  scopes: DeviceScope[];
  allowed_groups: string[];
  expires_at: string;
  base_url?: string | null;
  lan_reachable?: boolean;
  relay_url?: string | null;
  host_e2ee_public_key?: string | null;
  relay_reachable?: boolean;
  qr_payload: string;
};

export type RelaySettingsView = {
  enabled: boolean;
  relay_url: string;
  e2ee_enabled: boolean;
  host_e2ee_public_key: string;
  e2ee_fingerprint: string;
  auth_token_configured: boolean;
  connected: boolean;
  last_error?: string | null;
};

export type RelaySettingsUpdateRequest = {
  enabled?: boolean;
  relay_url?: string;
  auth_token?: string;
  clear_auth_token?: boolean;
  e2ee_enabled?: boolean;
};

export type PairedDeviceView = {
  device_id: string;
  device_name: string;
  public_key: string;
  scopes: DeviceScope[];
  allowed_groups: string[];
  paired_at: string;
  last_seen_at?: string | null;
  revoked_at?: string | null;
};

export type RevokeDeviceResponse = {
  revoked: boolean;
  device: PairedDeviceView;
  purged_push_devices: number;
};

/** 判定旧版本 daemon/Web 是否尚未提供伴侣 API 路由（404 / not_found / unknown_op）。 */
export function isCompanionRouteUnsupported(response: ApiResponse<unknown> | null): boolean {
  if (!response || response.ok) return false;
  if (response.error?.httpStatus === 404) return true;
  const code = String(response.error?.code || "").toLowerCase();
  return code === "not_found" || code === "unknown_op" || code === "http_404";
}

export async function fetchNeedsYouSummary(init?: RequestInit) {
  return apiJson<NeedsYouSummary>("/api/v1/needs-you", { ...init, cache: "no-store" });
}

export async function fetchCompanionDevices(init?: RequestInit) {
  return apiJson<{ devices: PairedDeviceView[] }>("/api/v1/devices", {
    ...init,
    cache: "no-store",
  });
}

export async function createCompanionPairing(request: PairingSessionCreateRequest) {
  return apiJson<PairingSessionResponse>("/api/v1/devices/pairing", {
    method: "POST",
    body: JSON.stringify(request),
  });
}

export async function revokeCompanionPairings() {
  return apiJson<{ revoked_count: number }>("/api/v1/devices/pairing", { method: "DELETE" });
}

export async function revokeCompanionDevice(deviceId: string) {
  return apiJson<RevokeDeviceResponse>(`/api/v1/devices/${encodeURIComponent(deviceId)}`, {
    method: "DELETE",
  });
}

export async function fetchRelaySettings(init?: RequestInit) {
  return apiJson<RelaySettingsView>("/api/v1/relay/settings", { ...init, cache: "no-store" });
}

export async function updateRelaySettings(request: RelaySettingsUpdateRequest) {
  return apiJson<RelaySettingsView>("/api/v1/relay/settings", {
    method: "PUT",
    body: JSON.stringify(request),
  });
}
