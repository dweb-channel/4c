import { useCallback, useEffect, useRef, useState } from "react";
import {
  CHET_MAX_GROUPS,
  fetchChetLinkedGroups,
  updateChetLinkedGroups,
} from "../../services/api/chet";
import { useGroupStore } from "../../stores";

export type ChetLinkedGroupsError = "save_failed" | "invalid" | "read_only" | "limit_reached";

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

/**
 * Manages per-Chet pinned Group IDs persisted via GET/PUT `/chet/linked_groups`.
 * Applies optimistic updates with serialized saves and rolls back to the last
 * server-confirmed list whenever a save fails.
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
  const [groupIds, setGroupIds] = useState<string[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<ChetLinkedGroupsError | null>(null);

  const mountedRef = useRef(true);
  const currentIdsRef = useRef<string[]>([]);
  const confirmedIdsRef = useRef<string[]>([]);
  const mutationSeqRef = useRef(0);
  const saveChainRef = useRef<Promise<void>>(Promise.resolve());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Reset state if this hook instance ever switches to a different Chet scope.
  useEffect(() => {
    currentIdsRef.current = [];
    confirmedIdsRef.current = [];
    mutationSeqRef.current = 0;
    setGroupIds([]);
    setLoaded(false);
    setSaving(false);
    setError(null);
  }, [chet]);

  const refresh = useCallback(
    async (signal?: AbortSignal) => {
      if (!enabled) return;
      const mutationAtStart = mutationSeqRef.current;
      const response = await fetchChetLinkedGroups(chet, signal);
      if (!mountedRef.current || signal?.aborted) return;
      if (!response.ok) {
        setLoaded(true);
        return;
      }
      // Do not overwrite a newer optimistic/confirmed mutation with a stale read.
      if (mutationSeqRef.current !== mutationAtStart) return;
      const next = normalizeIds(response.result);
      confirmedIdsRef.current = next;
      currentIdsRef.current = next;
      setGroupIds(next);
      setLoaded(true);
    },
    [chet, enabled],
  );

  useEffect(() => {
    if (!enabled || !open) return;
    const controller = new AbortController();
    void refresh(controller.signal);
    return () => controller.abort();
  }, [enabled, open, refresh]);

  const commit = useCallback(
    (buildNext: (current: readonly string[]) => string[] | null) => {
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
        setError("limit_reached");
        return;
      }

      const seq = ++mutationSeqRef.current;
      currentIdsRef.current = next;
      setGroupIds(next);
      setError(null);
      setSaving(true);

      saveChainRef.current = saveChainRef.current.then(async () => {
        const response = await updateChetLinkedGroups(next, chet);
        if (!mountedRef.current) return;
        if (response.ok) {
          const saved = normalizeIds(response.result);
          confirmedIdsRef.current = saved;
          if (mutationSeqRef.current === seq) {
            currentIdsRef.current = saved;
            setGroupIds(saved);
            setError(null);
            setSaving(false);
          }
          return;
        }
        // Roll back to the last server-confirmed snapshot so UI never claims unsaved pins.
        if (mutationSeqRef.current === seq) {
          const fallback = confirmedIdsRef.current;
          currentIdsRef.current = fallback;
          setGroupIds(fallback);
          setError(mapLinkedGroupsError(response.error.code));
          setSaving(false);
        }
      });
    },
    [chet],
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

  const clearError = useCallback(() => setError(null), []);

  return { groupIds, loaded, saving, error, toggleGroup, removeGroup, clearError, refresh };
}
