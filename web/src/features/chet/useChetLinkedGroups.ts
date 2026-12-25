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
  scopeKey: string;
  groupIds: string[];
  loadState: ChetLinkedGroupsLoadState;
  saving: boolean;
  error: ChetLinkedGroupsError | null;
}

function initialState(scopeKey: string, enabled: boolean): LinkedGroupsState {
  return {
    scopeKey,
    groupIds: [],
    loadState: enabled ? "loading" : "ready",
    saving: false,
    error: null,
  };
}

/**
 * Manages per-Chet pinned Group IDs persisted via GET/PUT `/chet/linked_groups`.
 * Keeps scope isolation synchronous across Chet switches, refreshes from the host
 * if a save is rejected because a pinned Group was just deleted, and distinguishes
 * loading/error states from an empty pinned list so sends never silently drop pins.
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
  const scopeKey = chet ?? "__default__";
  const [state, setState] = useState<LinkedGroupsState>(() => initialState(scopeKey, enabled));

  const mountedRef = useRef(true);
  const scopeKeyRef = useRef(scopeKey);
  const scopeTokenRef = useRef(0);
  const currentIdsRef = useRef<string[]>([]);
  const confirmedIdsRef = useRef<string[]>([]);
  const loadStateRef = useRef<ChetLinkedGroupsLoadState>(enabled ? "loading" : "ready");
  const mutationSeqRef = useRef(0);
  const saveChainRef = useRef<Promise<void>>(Promise.resolve());
  const inFlightLoadRef = useRef<{
    token: number;
    promise: Promise<ChetLinkedGroupsLoadResult>;
  } | null>(null);

  // Synchronously reset refs on Chet switch so the previous Chet's pins never leak for even one frame.
  if (scopeKeyRef.current !== scopeKey) {
    scopeKeyRef.current = scopeKey;
    scopeTokenRef.current += 1;
    currentIdsRef.current = [];
    confirmedIdsRef.current = [];
    loadStateRef.current = enabled ? "loading" : "ready";
    mutationSeqRef.current = 0;
    inFlightLoadRef.current = null;
  }

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setState(initialState(scopeKey, enabled));
  }, [enabled, scopeKey]);

  const refresh = useCallback(async (): Promise<ChetLinkedGroupsLoadResult> => {
    if (!enabled) {
      loadStateRef.current = "ready";
      return { ok: true, groupIds: [] };
    }
    const token = scopeTokenRef.current;
    if (inFlightLoadRef.current && inFlightLoadRef.current.token === token) {
      return inFlightLoadRef.current.promise;
    }

    const mutationAtStart = mutationSeqRef.current;
    if (loadStateRef.current !== "ready") {
      loadStateRef.current = "loading";
      setState((current) =>
        current.scopeKey === scopeKey
          ? { ...current, loadState: "loading" }
          : initialState(scopeKey, true),
      );
    }

    const promise: Promise<ChetLinkedGroupsLoadResult> = (async () => {
      const response = await fetchChetLinkedGroups(chet);
      const stale = !mountedRef.current || scopeTokenRef.current !== token;
      if (stale) return { ok: false, groupIds: [] };
      if (!response.ok) {
        if (loadStateRef.current !== "ready") {
          loadStateRef.current = "error";
          setState((current) =>
            current.scopeKey === scopeKey
              ? { ...current, groupIds: [], loadState: "error" }
              : { scopeKey, groupIds: [], loadState: "error", saving: false, error: null },
          );
        }
        return { ok: false, groupIds: currentIdsRef.current };
      }
      // Do not overwrite a newer optimistic/confirmed mutation with a stale read.
      if (mutationSeqRef.current !== mutationAtStart) {
        loadStateRef.current = "ready";
        return { ok: true, groupIds: currentIdsRef.current };
      }
      const next = normalizeIds(response.result);
      confirmedIdsRef.current = next;
      currentIdsRef.current = next;
      loadStateRef.current = "ready";
      setState((current) =>
        current.scopeKey === scopeKey
          ? { ...current, groupIds: next, loadState: "ready" }
          : { scopeKey, groupIds: next, loadState: "ready", saving: false, error: null },
      );
      return { ok: true, groupIds: next };
    })();

    const tracked = { token, promise };
    inFlightLoadRef.current = tracked;
    void promise.finally(() => {
      if (inFlightLoadRef.current === tracked) inFlightLoadRef.current = null;
    });
    return promise;
  }, [chet, enabled, scopeKey]);

  const ensureLoaded = useCallback(async (): Promise<ChetLinkedGroupsLoadResult> => {
    if (!enabled) return { ok: true, groupIds: [] };
    if (loadStateRef.current === "ready") {
      return { ok: true, groupIds: currentIdsRef.current };
    }
    if (loadStateRef.current === "error") {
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
      if (loadStateRef.current !== "ready") return;
      const storeGroups = useGroupStore.getState().groups;
      const knownIds =
        storeGroups.length > 0
          ? new Set(storeGroups.map((group) => String(group.group_id || "").trim()).filter(Boolean))
          : null;
      // Drop already-deleted local Group IDs before PUT so the backend won't reject the whole save.
      const base = knownIds
        ? currentIdsRef.current.filter((id) => knownIds.has(id))
        : currentIdsRef.current;
      const candidate = buildNext(base);
      if (candidate === null) return;
      const next = normalizeIds(candidate);
      if (next.length > CHET_MAX_GROUPS) {
        setState((current) =>
          current.scopeKey === scopeKey ? { ...current, error: "limit_reached" } : current,
        );
        return;
      }

      const token = scopeTokenRef.current;
      const seq = ++mutationSeqRef.current;
      currentIdsRef.current = next;
      setState((current) =>
        current.scopeKey === scopeKey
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
            currentIdsRef.current = saved;
            setState((current) =>
              current.scopeKey === scopeKey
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
          currentIdsRef.current = fallback;
          setState((current) =>
            current.scopeKey === scopeKey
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
    [chet, scopeKey],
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
    setState((current) => (current.scopeKey === scopeKey ? { ...current, error: null } : current));
  }, [scopeKey]);

  const active = state.scopeKey === scopeKey ? state : initialState(scopeKey, enabled);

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
