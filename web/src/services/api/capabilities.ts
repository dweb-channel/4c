import type {
  CapabilityBlockEntry,
  CapabilityDomain,
  CapabilityImportRecord,
  CapabilityOverviewItem,
  CapabilitySourceState,
  CapabilityStateResult,
} from "../../types";
import {
  apiJson,
  capabilityStateRequestKey,
  clearCapabilityStateRequests,
  reuseSharedReadRequest,
} from "./base";

export async function fetchCapabilityOverview(opts?: {
  query?: string;
  limit?: number;
  offset?: number;
  includeIndexed?: boolean;
  kind?: "all" | "pack" | "mcp" | "skill";
  policy?: "all" | "actionable" | "blocked" | "indexed";
  sourceId?: string;
  groupId?: string;
  /** The language the daemon localizes release recommendations into. */
  locale?: string;
}) {
  const params = new URLSearchParams();
  if (String(opts?.locale || "").trim()) params.set("locale", String(opts?.locale || "").trim());
  if (String(opts?.query || "").trim()) params.set("query", String(opts?.query || "").trim());
  if (typeof opts?.limit === "number" && Number.isFinite(opts.limit)) {
    params.set("limit", String(Math.max(1, Math.trunc(opts.limit))));
  }
  if (typeof opts?.offset === "number" && Number.isFinite(opts.offset)) {
    params.set("offset", String(Math.max(0, Math.trunc(opts.offset))));
  }
  if (typeof opts?.includeIndexed === "boolean") {
    params.set("include_indexed", opts.includeIndexed ? "true" : "false");
  }
  if (String(opts?.kind || "").trim() && String(opts?.kind || "").trim() !== "all") {
    params.set("kind", String(opts?.kind || "").trim());
  }
  if (String(opts?.policy || "").trim() && String(opts?.policy || "").trim() !== "all") {
    params.set("policy", String(opts?.policy || "").trim());
  }
  if (String(opts?.sourceId || "").trim() && String(opts?.sourceId || "").trim() !== "all") {
    params.set("source_id", String(opts?.sourceId || "").trim());
  }
  if (String(opts?.groupId || "").trim()) {
    params.set("group_id", String(opts?.groupId || "").trim());
  }
  const suffix = params.toString() ? `?${params.toString()}` : "";
  return apiJson<{
    items: CapabilityOverviewItem[];
    count: number;
    total_count: number;
    offset: number;
    limit: number;
    has_more: boolean;
    query?: string;
    kind_counts?: { skill?: number; mcp?: number; pack?: number };
    /** Matches of the query enabled for the user in the Group, across every page. */
    enabled_count?: number;
    sources?: Record<string, CapabilitySourceState>;
    blocked_capabilities?: CapabilityBlockEntry[];
    allowlist_revision?: string;
    /** The release's recommendation areas, in its order and in the requested language. */
    domains?: CapabilityDomain[];
  }>(`/api/v1/capabilities/overview${suffix}`);
}

export async function fetchCapabilityAllowlist() {
  return apiJson<{
    revision: string;
    default: Record<string, unknown>;
    overlay: Record<string, unknown>;
    effective: Record<string, unknown>;
    default_source?: string;
    overlay_source?: string;
    overlay_error?: string;
    policy_source?: string;
    policy_error?: string;
    external_capability_safety_mode?: string;
  }>(`/api/v1/capabilities/allowlist?by=user`);
}

/** Blocks everywhere by default; a block an agent set for one Group is lifted with scope "group". */
export async function setCapabilityBlocked(
  capabilityId: string,
  blocked: boolean,
  reason: string = "",
  groupId?: string,
  scope: "global" | "group" = "global",
) {
  const body: Record<string, unknown> = {
    by: "user",
    actor_id: "user",
    capability_id: capabilityId,
    blocked,
    reason,
    scope,
  };
  if (String(groupId || "").trim()) body.group_id = String(groupId || "").trim();
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(`/api/v1/capabilities/block`, {
      method: "POST",
      body: JSON.stringify(body),
    });
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

/** Replaces the one global installation of an MCP; the fingerprint is the one the user reviewed. */
export async function updateCapabilityInstallation(
  capabilityId: string,
  expectedRecipeFingerprint: string,
  groupId?: string,
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<{
      capability_id: string;
      updated: boolean;
      state: string;
      enabled_group_count?: number;
      refresh_required?: boolean;
    }>(`/api/v1/capabilities/update`, {
      method: "POST",
      body: JSON.stringify({
        by: "user",
        capability_id: capabilityId,
        expected_recipe_fingerprint: expectedRecipeFingerprint,
      }),
    });
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function fetchGroupCapabilityState(
  groupId: string,
  actorId: string = "user",
  opts?: { capabilityId?: string; noCache?: boolean; signal?: AbortSignal; view?: string },
) {
  const gid = String(groupId || "").trim();
  const aid = String(actorId || "user").trim() || "user";
  const capabilityId = String(opts?.capabilityId || "").trim();
  const params = new URLSearchParams();
  params.set("actor_id", aid);
  if (capabilityId) params.set("capability_id", capabilityId);
  const view = String(opts?.view || "").trim();
  if (view) params.set("view", view);
  if (opts?.noCache) params.set("_", String(Date.now()));
  const load = () => {
    const suffix = params.toString() ? `?${params.toString()}` : "";
    return apiJson<CapabilityStateResult>(
      `/api/v1/groups/${encodeURIComponent(gid)}/capabilities/state${suffix}`,
      { signal: opts?.signal },
    );
  };
  if (opts?.signal) return load();
  if (opts?.noCache) {
    return reuseSharedReadRequest(
      `${capabilityStateRequestKey(gid, aid, capabilityId, view)}:no-cache`,
      load,
    );
  }
  return reuseSharedReadRequest(capabilityStateRequestKey(gid, aid, capabilityId, view), load);
}

export async function fetchSlashCommandCapabilityState(
  groupId: string,
  actorId: string = "user",
  opts?: { noCache?: boolean; signal?: AbortSignal },
) {
  return fetchGroupCapabilityState(groupId, actorId, { ...opts, view: "slash_commands" });
}

export async function enableGroupCapability(
  groupId: string,
  capabilityId: string,
  opts?: {
    enabled?: boolean;
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/enable`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          enabled: opts?.enabled ?? true,
          scope: opts?.scope || "session",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function updateGroupCapabilityVisibility(
  groupId: string,
  capabilityId: string,
  opts?: { hidden?: boolean; actorId?: string; reason?: string },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/visibility`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          hidden: opts?.hidden ?? true,
          actor_id: opts?.actorId || "user",
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    // A read started before this write cannot reconcile its completed outcome.
    clearCapabilityStateRequests(groupId);
  }
}

export async function useGroupCapability(
  groupId: string,
  args: {
    capabilityId: string;
    actorId?: string;
    toolName?: string;
    toolArguments?: Record<string, unknown>;
    scope?: "session" | "actor" | "group";
    ttlSeconds?: number;
    reason?: string;
  },
) {
  const body: Record<string, unknown> = {
    capability_id: args.capabilityId,
    actor_id: args.actorId || "user",
    scope: args.scope || "session",
    ttl_seconds: args.ttlSeconds || 3600,
    reason: args.reason || "",
  };
  if (String(args.toolName || "").trim()) body.tool_name = String(args.toolName || "").trim();
  if (args.toolArguments) body.arguments = args.toolArguments;
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/use`,
      { method: "POST", body: JSON.stringify(body) },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function importCapability(
  groupId: string,
  record: CapabilityImportRecord,
  opts?: {
    dryRun?: boolean;
    enableAfterImport?: boolean;
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/import`,
      {
        method: "POST",
        body: JSON.stringify({
          record,
          dry_run: opts?.dryRun || false,
          enable_after_import: opts?.enableAfterImport || false,
          scope: opts?.scope || "session",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function installCapabilityTarget(
  groupId: string,
  target: string,
  opts?: {
    scope?: "session" | "actor" | "group";
    actorId?: string;
    ttlSeconds?: number;
    reason?: string;
  },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/install`,
      {
        method: "POST",
        body: JSON.stringify({
          target,
          scope: opts?.scope || "actor",
          actor_id: opts?.actorId || "user",
          ttl_seconds: opts?.ttlSeconds || 3600,
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function uninstallCapability(
  groupId: string,
  capabilityId: string,
  opts?: { actorId?: string; reason?: string },
) {
  clearCapabilityStateRequests(groupId);
  try {
    return await apiJson<Record<string, unknown>>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/uninstall`,
      {
        method: "POST",
        body: JSON.stringify({
          capability_id: capabilityId,
          actor_id: opts?.actorId || "user",
          reason: opts?.reason || "",
        }),
      },
    );
  } finally {
    clearCapabilityStateRequests(groupId);
  }
}

export async function deleteCapabilitySource(
  groupId: string,
  sourceId: string,
  opts?: { actorId?: string; reason?: string },
) {
  return apiJson<Record<string, unknown>>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/capabilities/sources/delete`,
    {
      method: "POST",
      body: JSON.stringify({
        source_id: sourceId,
        actor_id: opts?.actorId || "user",
        reason: opts?.reason || "",
      }),
    },
  );
}
