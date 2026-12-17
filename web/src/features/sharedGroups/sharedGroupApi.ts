import { apiJson } from "../../services/api/base";

/** One person in a shared Group (CCCC_SHARED_GROUP_V1 §4), as this replica sees them. */
export type SharedMember = {
  handle: string;
  name: string;
  owner: boolean;
  removed: boolean;
  seq: number;
};

export type SharedGroupSummary = {
  group_id: string;
  shared: boolean;
  owner?: boolean;
  handle?: string | null;
  read_only?: boolean;
  /** Asked the owner to be removed; read-only until the owner applies it. */
  leaving?: boolean;
  dissolved?: boolean;
  epoch?: number;
  members?: SharedMember[];
};

export type SharedJoining = { group_id: string; error: string | null; refused: boolean };

export type SharedStatus = {
  groups: SharedGroupSummary[];
  joining: SharedJoining[];
  addresses: string[];
};

export type SharedKey = {
  key_id: string;
  /** Older services do not support retrieving an existing invitation. */
  copy_status?: "ready" | "legacy" | "expired" | "exhausted" | "revoked";
  expires_at: string;
  max_uses: number | null;
  uses: number;
  revoked: boolean;
  created_at: string;
};

const PATH = "/api/v1/shared-groups";

export function readSharedStatus(groupId?: string) {
  return apiJson<SharedStatus>(groupId ? `${PATH}?group_id=${encodeURIComponent(groupId)}` : PATH);
}

export async function sharedAction<T>(action: string, body: Record<string, unknown>) {
  const post = (args: Record<string, unknown>) =>
    apiJson<T>(PATH, { method: "POST", body: JSON.stringify({ action, ...args }) });
  const result = await post(body);
  // Old daemons require null for unlimited uses. Only this validation failure
  // guarantees that the first request did not create a key.
  if (
    action === "invite" &&
    body.max_uses === 0 &&
    !result.ok &&
    result.error.code === "invalid_args" &&
    result.error.message === "max_uses must be a positive integer"
  ) {
    return post({ ...body, max_uses: null });
  }
  return result;
}

/** Seconds until a new key expires; 0 means it never does. */
export const KEY_LIFETIMES = [0, 3600, 86400, 604800] as const;
/** Instances that may join with a new key; 0 means unlimited. */
export const KEY_USES = [0, 1, 5, 20] as const;
