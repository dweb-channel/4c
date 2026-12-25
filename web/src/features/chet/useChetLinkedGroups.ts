import { useCallback, useEffect, useRef, useState } from "react";
import {
  CHET_MAX_GROUPS,
  fetchChetLinkedGroups,
  updateChetLinkedGroups,
} from "../../services/api/chet";
import { useGroupStore } from "../../stores";

export type ChetLinkedGroupsError = "save_failed" | "invalid" | "read_only" | "limit_reached";
export type ChetLinkedGroupsLoadState = "loading" | "ready" | "error";

export interface ChetLinkedGroupsLoadResult {
  ok: boolean;
  groupIds: string[];
}

function mapLinkedGroupsError(code: string): ChetLinkedGroupsError {
  if (code === "read_only" || code === "permission_denied" || code === "admin_required") {
    return "read_only";
  }
  if (code === "chet_linked_groups_invalid") return "invalid";
  return "save_failed";
}

function normalizeIds(ids: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of ids) {
    const id = String(raw || "").trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}

interface LinkedGroupsState {
  syncKey: string;
  groupIds: string[];
  loadState: ChetLinkedGroupsLoadState;
  saving: boolean;
  error: ChetLinkedGroupsError | null;
}

function initialState(syncKey: string, enabled: boolean): LinkedGroupsState {
  return {
    syncKey,
    groupIds: [],
    loadState: enabled ? "loading" : "ready",
    saving: false,
    error: null,
  };
}

/**
 * Manages per-Chet pinned Group IDs persisted via GET/PUT `/chet/linked_groups`.
 * Uses a single ref-backed state source so Chet switches and `enabled` transitions
 * reset synchronously without stale refs, re-reads once when a save hits a just-deleted
 * Group, and distinguishes loading/error states from an empty pinned list.
 */
export function useChetLinkedGroups({
  chet,
  enabled,
  open,
}: {
  chet?: string;
  enabled: boolean;
  open: boolean;
}) {
  const syncKey = `${chet ?? "__default__"}|${enabled ? "1" : "0"}`;
  const stateRef = useRef<LinkedGroupsState>(initialState(syncKey, enabled));
  const [, setVersion] = useState(0);

  const mountedRef = useRef(true);
  const scopeTokenRef = useRef(0);
  const confirmedIdsRef = useRef<string[]>([]);
  const mutationSeqRef = useRef(0);
  const saveChainRef = useRef<Promise<void>>(Promise.resolve());
  const inFlightLoadRef = useRef<{
    token: number;
    promise: Promise<ChetLinkedGroupsLoadResult>;
  } | null>(null);

  // Synchronously reset whenever the Chet scope or `enabled` changes so stale refs/UI never leak.
  if (stateRef.current.syncKey !== syncKey) {
    scopeTokenRef.current += 1;
    stateRef.current = initialState(syncKey, enabled);
    confirmedIdsRef.current = [];
    mutationSeqRef.current = 0;
    inFlightLoadRef.current = null;
  }

  const updateState = useCallback((updater: (current: LinkedGroupsState) => LinkedGroupsState) => {
    const next = updater(stateRef.current);
    if (next === stateRef.current) return;
    stateRef.current = next;
    setVersion((v) => v + 1);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refresh = useCallback(async (): Promise<ChetLinkedGroupsLoadResult> => {
    if (!enabled) {
      return { ok: true, groupIds: [] };
    }
    const token = scopeTokenRef.current;
    if (inFlightLoadRef.current && inFlightLoadRef.current.token === token) {
      return inFlightLoadRef.current.promise;
    }

    const mutationAtStart = mutationSeqRef.current;
    if (stateRef.current.loadState !== "ready") {
      updateState((current) =>
        current.syncKey === syncKey ? { ...current, loadState: "loading" } : current,
      );
    }

    const promise: Promise<ChetLinkedGroupsLoadResult> = (async () => {
      const response = await fetchChetLinkedGroups(chet);
      if (!mountedRef.current || scopeTokenRef.current !== token) {
        return { ok: false, groupIds: [] };
      }
      if (!response.ok) {
        if (stateRef.current.loadState !== "ready") {
          updateState((current) =>
            current.syncKey === syncKey
              ? { ...current, groupIds: [], loadState: "error" }
              : current,
          );
        }
        return { ok: false, groupIds: stateRef.current.groupIds };
      }
      // Do not overwrite a newer optimistic/confirmed mutation with a stale read.
      if (mutationSeqRef.current !== mutationAtStart) {
        if (stateRef.current.loadState !== "ready") {
          updateState((current) =>
            current.syncKey === syncKey ? { ...current, loadState: "ready" } : current,
          );
        }
        return { ok: true, groupIds: stateRef.current.groupIds };
      }
      const next = normalizeIds(response.result);
      confirmedIdsRef.current = next;
      updateState((current) =>
        current.syncKey === syncKey ? { ...current, groupIds: next, loadState: "ready" } : current,
      );
      return { ok: true, groupIds: next };
    })();

    const tracked = { token, promise };
    inFlightLoadRef.current = tracked;
    void promise.finally(() => {
      if (inFlightLoadRef.current === tracked) inFlightLoadRef.current = null;
    });
    return promise;
  }, [chet, enabled, syncKey, updateState]);

  const ensureLoaded = useCallback(async (): Promise<ChetLinkedGroupsLoadResult> => {
    if (!enabled) return { ok: true, groupIds: [] };
    const current = stateRef.current;
    if (current.loadState === "ready") {
      return { ok: true, groupIds: current.groupIds };
    }
    if (current.loadState === "error") {
      return { ok: false, groupIds: [] };
    }
    return refresh();
  }, [enabled, refresh]);

  useEffect(() => {
    if (!enabled || !open) return;
    void refresh();
  }, [enabled, open, refresh]);

  const commit = useCallback(
    (buildNext: (current: readonly string[]) => string[] | null) => {
      if (stateRef.current.loadState !== "ready") return;
      const { groups: storeGroups, groupsLoaded } = useGroupStore.getState();
      const knownIds =
        groupsLoaded || storeGroups.length > 0
          ? new Set(storeGroups.map((group) => String(group.group_id || "").trim()).filter(Boolean))
          : null;
      // Drop already-deleted local Group IDs before PUT once the Group list is loaded.
      const base = knownIds
        ? stateRef.current.groupIds.filter((id) => knownIds.has(id))
        : stateRef.current.groupIds;
      const candidate = buildNext(base);
      if (candidate === null) return;
      const next = normalizeIds(candidate);
      if (next.length > CHET_MAX_GROUPS) {
        updateState((current) =>
          current.syncKey === syncKey ? { ...current, error: "limit_reached" } : current,
        );
        return;
      }

      const token = scopeTokenRef.current;
      const seq = ++mutationSeqRef.current;
      updateState((current) =>
        current.syncKey === syncKey
          ? { ...current, groupIds: next, error: null, saving: true }
          : current,
      );

      saveChainRef.current = saveChainRef.current.then(async () => {
        if (!mountedRef.current || scopeTokenRef.current !== token) return;
        const response = await updateChetLinkedGroups(next, chet);
        if (!mountedRef.current || scopeTokenRef.current !== token) return;
        if (response.ok) {
          const saved = normalizeIds(response.result);
          confirmedIdsRef.current = saved;
          if (mutationSeqRef.current === seq) {
            updateState((current) =>
              current.syncKey === syncKey
                ? { ...current, groupIds: saved, error: null, saving: false }
                : current,
            );
          }
          return;
        }
        // When rejected as invalid (e.g. a pinned Group was just deleted server-side),
        // re-read once so stale deleted IDs are cleared before surfacing the error.
        let fallback = confirmedIdsRef.current;
        if (response.error.code === "chet_linked_groups_invalid") {
          const reloaded = await fetchChetLinkedGroups(chet);
          if (!mountedRef.current || scopeTokenRef.current !== token) return;
          if (reloaded.ok) {
            fallback = normalizeIds(reloaded.result);
            confirmedIdsRef.current = fallback;
          }
        }
        if (mutationSeqRef.current === seq) {
          updateState((current) =>
            current.syncKey === syncKey
              ? {
                  ...current,
                  groupIds: fallback,
                  error: mapLinkedGroupsError(response.error.code),
                  saving: false,
                }
              : current,
          );
        }
      });
    },
    [chet, syncKey, updateState],
  );

  const toggleGroup = useCallback(
    (groupId: string) => {
      const id = String(groupId || "").trim();
      if (!id) return;
      commit((current) =>
        current.includes(id) ? current.filter((item) => item !== id) : [...current, id],
      );
    },
    [commit],
  );

  const removeGroup = useCallback(
    (groupId: string) => {
      const id = String(groupId || "").trim();
      if (!id) return;
      commit((current) => (current.includes(id) ? current.filter((item) => item !== id) : null));
    },
    [commit],
  );

  const clearError = useCallback(() => {
    updateState((current) => (current.syncKey === syncKey ? { ...current, error: null } : current));
  }, [syncKey, updateState]);

  const active = stateRef.current;

  return {
    groupIds: active.groupIds,
    loaded: active.loadState === "ready",
    loadState: active.loadState,
    saving: active.saving,
    error: active.error,
    toggleGroup,
    removeGroup,
    clearError,
    refresh,
    ensureLoaded,
  };
}
