import type { SharedGroupAgent } from "../../types";
import { apiJson } from "../../services/api/base";

/** One person in a shared Group (CCCC_SHARED_GROUP_V1 §4), as this replica sees them. */
export type SharedMember = {
  handle: string;
  name: string;
  owner: boolean;
  removed: boolean;
  seq: number;
  /** Last contiguous event the member's device was verified to hold, by author. */
  received?: Record<string, number>;
};

export type SharedGroupSummary = {
  group_id: string;
  wire_group?: string;
  shared: boolean;
  owner?: boolean;
  handle?: string | null;
  read_only?: boolean;
  /** Asked the owner to be removed; read-only until the owner applies it. */
  leaving?: boolean;
  dissolved?: boolean;
  epoch?: number;
  members?: SharedMember[];
  agents?: SharedGroupAgent[];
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

export function isInvitation(text: string) {
  return text.trim().startsWith("cccc-group:");
}

export function hasSharedFolder(text: string) {
  return /^cccc-group:[^#\s]+#workspace=[^#\s]+:\d+$/.test(text.trim());
}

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

export type WorkspaceReview = {
  branch: string;
  at: string;
  expected: string;
  files: string[];
  diff: string;
  truncated: boolean;
};

export type WorkspaceState = {
  available: boolean;
  active: boolean;
  owner: boolean;
  source?: string;
  path?: string;
  main?: string;
  branches?: Record<string, string>;
  watching?: string[];
  paths?: Record<string, string>;
  update_available?: boolean;
  updates?: Record<string, { revision: string; files: string[]; file_count: number }>;
  error?: string;
  endpoint?: string;
  review?: WorkspaceReview;
};

// The standalone CLI also reports transport and disk failures on stderr.
export function workspaceProblem(message: string) {
  if (/disk full|insufficient space|no space left|storage full/i.test(message))
    return "workspace.noSpace" as const;
  if (
    /install Git (?:for Windows )?to share|initialize Git workspace with SHA-256 support|xcrun: error|invalid active developer path/i.test(
      message,
    )
  )
    return "workspace.gitRequired" as const;
  if (
    /legacy workspace exporter|needs the previous exporter|previous workspace exporter failed/i.test(
      message,
    )
  )
    return "workspace.legacyImport" as const;
  if (/legacy workspace import/i.test(message)) return "workspace.importFailed" as const;
  if (
    /timed out|timeout|deadline|offline|connection (lost|refused)|unreachable|stream finished early|project is not shared/i.test(
      message,
    )
  )
    return "workspace.offline" as const;
  if (/branch publish: conflict/i.test(message)) return "workspace.diverged" as const;
  if (/conflict|stale review|branch moved/i.test(message)) return "workspace.stale" as const;
  if (/already exists|must not already exist|choose a workspace directory/i.test(message))
    return "workspace.chooseAnother" as const;
  if (/workspace command failed|workspace exited|request refused/i.test(message))
    return "workspace.unavailable" as const;
  return undefined;
}
