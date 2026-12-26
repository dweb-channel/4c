import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  fetchNeedsYouSummary,
  isCompanionRouteUnsupported,
  type NeedsYouChetApproval,
  type NeedsYouItem,
  type NeedsYouKind,
  type NeedsYouWaitingTask,
} from "../../services/api/companion";
import {
  fetchPendingReplySummary,
  type PendingReplySummary,
} from "../../services/api/pendingReplies";
import { subscribePendingSummaryChanged } from "./pendingSummaryEvents";

export type UnattendedBreakdown =
  | { state: "fresh"; needsUser: number; withChet: number; unknown: number }
  | { state: "unknown"; needsUser: null; withChet: null; unknown: null };

export type Summary = {
  state: "fresh" | "stale" | "unknown";
  pending: number | null;
  /** 来自 /api/v1/needs-you 的强待处理增量（待审批 + 成员异常，不含 done_unread）。 */
  urgentExtra?: number;
  unattended?: UnattendedBreakdown;
  revision?: string;
  oldestTs?: string | null;
  asOf?: string;
  accessDenied?: boolean;
  /** The running daemon has no such operation, as one from another build may not. */
  daemonUnsupported?: boolean;
  /** No read has finished yet: the state is not known to be unavailable. */
  unread?: boolean;
};

export type NeedsYouState = {
  status: "fresh" | "stale" | "unsupported" | "unknown";
  items: NeedsYouItem[];
  waitingTasks?: NeedsYouWaitingTask[];
  chetApprovals?: NeedsYouChetApproval[];
  generatedAt?: string;
};

const UNKNOWN: Summary = { state: "unknown", pending: null };
// Every finished read replaces it, by a summary or by one of the UNKNOWN forms above.
const UNREAD: Summary = { ...UNKNOWN, unread: true };
const UNATTENDED_UNKNOWN: UnattendedBreakdown = {
  state: "unknown",
  needsUser: null,
  withChet: null,
  unknown: null,
};
const EMPTY_NEEDS_YOU: NeedsYouState = { status: "unknown", items: [] };
const VALID_KINDS = new Set<NeedsYouKind>([
  "waiting_approval",
  "waiting_reply",
  "member_error",
  "done_unread",
]);
const FALLBACK_INTERVAL_MS = 30_000;
const EVENT_DEBOUNCE_MS = 200;

function nonNegativeInt(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 0;
}

function parseUnattended(value: unknown, pending: number): UnattendedBreakdown | undefined {
  if (value === undefined) return undefined;
  if (!value || typeof value !== "object" || Array.isArray(value)) return UNATTENDED_UNKNOWN;
  const record = value as Record<string, unknown>;
  if (
    record.state === "fresh" &&
    nonNegativeInt(record.needs_user) &&
    nonNegativeInt(record.with_chet) &&
    nonNegativeInt(record.unknown) &&
    record.needs_user + record.with_chet + record.unknown === pending
  ) {
    return {
      state: "fresh",
      needsUser: record.needs_user,
      withChet: record.with_chet,
      unknown: record.unknown,
    };
  }
  return UNATTENDED_UNKNOWN;
}

function validSummary(value: PendingReplySummary): Summary {
  if (
    value.state !== "fresh" ||
    !Number.isSafeInteger(value.pending) ||
    (value.pending as number) < 0 ||
    typeof value.revision !== "string" ||
    !value.revision
  )
    return UNKNOWN;
  const unattended = parseUnattended(value.unattended, value.pending as number);
  return {
    state: "fresh",
    pending: value.pending,
    ...(unattended ? { unattended } : {}),
    revision: value.revision,
    oldestTs: value.oldest_ts,
    asOf: value.as_of,
  };
}

function normalizeNeedsYouItems(raw: unknown, allowed: Set<string>): NeedsYouItem[] {
  if (!Array.isArray(raw)) return [];
  const items: NeedsYouItem[] = [];
  for (const entry of raw) {
    if (!entry || typeof entry !== "object") continue;
    const item = entry as Partial<NeedsYouItem>;
    if (
      typeof item.group_id !== "string" ||
      !allowed.has(item.group_id) ||
      typeof item.actor_id !== "string" ||
      typeof item.kind !== "string" ||
      !VALID_KINDS.has(item.kind as NeedsYouKind)
    ) {
      continue;
    }
    items.push({
      host_id: typeof item.host_id === "string" ? item.host_id : "",
      group_id: item.group_id,
      actor_id: item.actor_id,
      kind: item.kind as NeedsYouKind,
      since: typeof item.since === "string" ? item.since : "",
      summary: typeof item.summary === "string" ? item.summary : "",
      action_payload:
        item.action_payload &&
        typeof item.action_payload === "object" &&
        !Array.isArray(item.action_payload)
          ? (item.action_payload as Record<string, unknown>)
          : {},
      resolution_event_id:
        typeof item.resolution_event_id === "string" ? item.resolution_event_id : null,
    });
  }
  return items;
}

function countUrgentExtraByGroup(items: readonly NeedsYouItem[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const item of items) {
    // 仅审批和成员异常计入强待处理角标，done_unread 不轰炸红点。
    if (item.kind !== "waiting_approval" && item.kind !== "member_error") continue;
    counts.set(item.group_id, (counts.get(item.group_id) ?? 0) + 1);
  }
  return counts;
}

function withUrgentExtra(summary: Summary, extra: number): Summary {
  if (extra <= 0) {
    if (summary.urgentExtra === undefined) return summary;
    const next = { ...summary };
    delete next.urgentExtra;
    return next;
  }
  return { ...summary, urgentExtra: extra };
}

/** A single user-scoped read supplies all sidebar counts; failures are never zero. */
export function usePendingSummary(enabled: boolean, groupIds: readonly string[]) {
  const key = JSON.stringify([...new Set(groupIds.filter(Boolean))].sort());
  const ids = useMemo<string[]>(() => JSON.parse(key), [key]);
  const [entries, setEntries] = useState<Record<string, Summary>>({});
  const [needsYou, setNeedsYou] = useState<NeedsYouState>(EMPTY_NEEDS_YOU);
  const trigger = useRef<() => void>(() => {});
  const refresh = useCallback(() => trigger.current(), []);

  useEffect(() => {
    if (!enabled) {
      setEntries({});
      setNeedsYou(EMPTY_NEEDS_YOU);
      trigger.current = () => {};
      return;
    }
    let closed = false;
    let pending = false;
    let again = false;
    let needsYouSupported = true;
    const controller = new AbortController();
    const allowed = new Set(ids);
    setEntries((current) => Object.fromEntries(ids.map((id) => [id, current[id] ?? UNREAD])));
    setNeedsYou((current) => ({
      ...current,
      items: current.items.filter((item) => allowed.has(item.group_id)),
    }));
    const read = async () => {
      if (!enabled || !ids.length || closed) return;
      if (pending) {
        again = true;
        return;
      }
      pending = true;
      const [replyResp, needsResp] = await Promise.all([
        fetchPendingReplySummary({ signal: controller.signal }).catch(() => null),
        needsYouSupported
          ? fetchNeedsYouSummary({ signal: controller.signal }).catch(() => null)
          : Promise.resolve(null),
      ]);
      if (!closed) {
        // null 表示本次 needs-you 抖动失败且保留 stale 列表，不覆写已有 urgentExtra；
        // Map 表示成功或确认 404 不支持，按新值覆盖。
        let extraByGroup: Map<string, number> | null = needsYouSupported ? null : new Map();
        if (needsYouSupported) {
          if (needsResp?.ok && needsResp.result && Array.isArray(needsResp.result.items)) {
            const items = normalizeNeedsYouItems(needsResp.result.items, allowed);
            const waitingTasks = Array.isArray(needsResp.result.waiting_tasks)
              ? needsResp.result.waiting_tasks.filter(
                  (task) => task && typeof task.group_id === "string" && allowed.has(task.group_id),
                )
              : undefined;
            const chetApprovals = Array.isArray(needsResp.result.chet_approvals)
              ? needsResp.result.chet_approvals
              : undefined;
            extraByGroup = countUrgentExtraByGroup(items);
            setNeedsYou({
              status: "fresh",
              items,
              ...(waitingTasks && waitingTasks.length > 0 ? { waitingTasks } : {}),
              ...(chetApprovals && chetApprovals.length > 0 ? { chetApprovals } : {}),
              generatedAt:
                typeof needsResp.result.generated_at === "string"
                  ? needsResp.result.generated_at
                  : undefined,
            });
          } else if (isCompanionRouteUnsupported(needsResp)) {
            // 旧 daemon 无 /api/v1/needs-you 路由时优雅回退，后续轮询不再重复打 404。
            needsYouSupported = false;
            extraByGroup = new Map();
            setNeedsYou({ status: "unsupported", items: [] });
          } else {
            setNeedsYou((current) =>
              current.items.length > 0
                ? { ...current, status: "stale" }
                : { status: "unknown", items: [] },
            );
          }
        }

        if (replyResp?.ok && replyResp.result && Array.isArray(replyResp.result.groups)) {
          const found = new Map<string, Summary>();
          const duplicates = new Set<string>();
          for (const group of replyResp.result.groups) {
            if (!group || typeof group.group_id !== "string" || !allowed.has(group.group_id))
              continue;
            if (found.has(group.group_id)) duplicates.add(group.group_id);
            else found.set(group.group_id, validSummary(group));
          }
          setEntries((current) =>
            Object.fromEntries(
              ids.map((id) => {
                const base = duplicates.has(id) ? UNKNOWN : (found.get(id) ?? UNKNOWN);
                const extra =
                  extraByGroup !== null
                    ? (extraByGroup.get(id) ?? 0)
                    : (current[id]?.urgentExtra ?? 0);
                return [id, withUrgentExtra(base, extra)];
              }),
            ),
          );
        } else {
          const code =
            replyResp && !replyResp.ok ? String(replyResp.error?.code || "").toLowerCase() : "";
          const denied = [
            "auth_required",
            "unauthorized",
            "permission_denied",
            "forbidden",
            "read_only",
          ].includes(code);
          const daemonUnsupported = code === "unknown_op";
          setEntries((current) =>
            Object.fromEntries(
              ids.map((id) => {
                const previous = current[id];
                const extra =
                  extraByGroup !== null
                    ? (extraByGroup.get(id) ?? 0)
                    : (previous?.urgentExtra ?? 0);
                const next = denied
                  ? { ...UNKNOWN, accessDenied: true }
                  : daemonUnsupported
                    ? { ...UNKNOWN, daemonUnsupported: true }
                    : previous?.accessDenied
                      ? previous
                      : previous?.pending != null
                        ? { ...previous, state: "stale" as const }
                        : UNKNOWN;
                return [id, denied || daemonUnsupported ? next : withUrgentExtra(next, extra)];
              }),
            ),
          );
        }
      }
      pending = false;
      if (again && !closed) {
        again = false;
        void read();
      }
    };
    let eventDebounceTimer: number | null = null;
    const visibleRead = () => {
      if (document.visibilityState !== "hidden") void read();
    };
    const scheduleEventRead = () => {
      if (closed || document.visibilityState === "hidden") return;
      if (eventDebounceTimer !== null) return;
      eventDebounceTimer = window.setTimeout(() => {
        eventDebounceTimer = null;
        visibleRead();
      }, EVENT_DEBOUNCE_MS);
    };
    trigger.current = () => void read();
    visibleRead();
    // Primary updates come from global SSE events; keep a low-frequency fallback for disconnects.
    const unsubscribeEvents = subscribePendingSummaryChanged(scheduleEventRead);
    const timer = window.setInterval(visibleRead, FALLBACK_INTERVAL_MS);
    document.addEventListener("visibilitychange", visibleRead);
    return () => {
      closed = true;
      controller.abort();
      unsubscribeEvents();
      if (eventDebounceTimer !== null) window.clearTimeout(eventDebounceTimer);
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", visibleRead);
      trigger.current = () => {};
    };
  }, [enabled, ids]);

  // A scope change is applied immediately, even before the effect runs.
  const summaries = useMemo(
    () => (enabled ? Object.fromEntries(ids.map((id) => [id, entries[id] ?? UNREAD])) : {}),
    [enabled, entries, ids],
  );
  return { summaries, needsYou, refresh };
}
