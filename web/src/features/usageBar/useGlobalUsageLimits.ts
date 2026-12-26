import { useSyncExternalStore } from "react";
import type { ActorUsageLimits } from "../../types";
import { fetchGlobalUsageLimits } from "../../services/api/usageLimits";
import { readActorUsageLimits } from "../../utils/actorUsageLimits";

export const GLOBAL_USAGE_INTERVAL_MS = 60_000;
const GLOBAL_USAGE_RETRY_MS = 2_500;
const GLOBAL_USAGE_TIMEOUT_MS = 12_000;

export type GlobalUsageProvider = {
  runtime: string;
  displayName: string;
  usage: ActorUsageLimits | null;
  error: string | null;
};

export type GlobalUsageSnapshot = {
  providers: GlobalUsageProvider[];
  refreshing: boolean;
  unavailable: "denied" | "unsupported" | null;
  failed: boolean;
};

const EMPTY: GlobalUsageSnapshot = {
  providers: [],
  refreshing: false,
  unavailable: null,
  failed: false,
};

let snapshot = EMPTY;
const listeners = new Set<() => void>();
let timer: number | undefined;
let inflight: AbortController | null = null;
let bgFollowUpDone = false;

function publish(next: GlobalUsageSnapshot) {
  snapshot = next;
  for (const notify of listeners) notify();
}

function clearTimer() {
  if (timer !== undefined) window.clearTimeout(timer);
  timer = undefined;
}

function visible() {
  return document.visibilityState !== "hidden";
}

function normalizeProviders(raw: unknown): GlobalUsageProvider[] {
  if (!Array.isArray(raw)) return [];
  const list: GlobalUsageProvider[] = [];
  for (const entry of raw) {
    if (!entry || typeof entry !== "object") continue;
    const item = entry as Record<string, unknown>;
    const runtime = typeof item.runtime === "string" ? item.runtime.trim() : "";
    if (!runtime) continue;
    const displayName =
      typeof item.display_name === "string" && item.display_name.trim()
        ? item.display_name.trim()
        : runtime;
    const usage = readActorUsageLimits(item.usage);
    const error = typeof item.error === "string" && item.error.trim() ? item.error.trim() : null;
    if (!usage && !error) continue;
    list.push({ runtime, displayName, usage, error });
  }
  return list;
}

async function fetchNow(forceRefresh: boolean) {
  clearTimer();
  if (!listeners.size || (!forceRefresh && !visible()) || snapshot.unavailable) return;
  if (inflight) {
    if (!forceRefresh) return;
    inflight.abort();
    inflight = null;
  }

  const controller = new AbortController();
  inflight = controller;
  if (forceRefresh) {
    publish({ ...snapshot, refreshing: true, failed: false });
  }

  const response = await fetchGlobalUsageLimits(forceRefresh, {
    signal: AbortSignal.any([controller.signal, AbortSignal.timeout(GLOBAL_USAGE_TIMEOUT_MS)]),
  }).catch(() => null);

  if (inflight !== controller) return;
  inflight = null;

  let nextDelayMs = GLOBAL_USAGE_INTERVAL_MS;
  if (response?.ok) {
    const providers = normalizeProviders(response.result?.providers);
    const backendRefreshing = Boolean(response.result?.refreshing);
    if (forceRefresh) bgFollowUpDone = false;
    if (backendRefreshing && !bgFollowUpDone) {
      bgFollowUpDone = true;
      nextDelayMs = GLOBAL_USAGE_RETRY_MS;
    }
    publish({
      providers,
      refreshing: backendRefreshing && nextDelayMs === GLOBAL_USAGE_RETRY_MS,
      unavailable: null,
      failed: false,
    });
  } else if (response && !response.ok) {
    const status = response.error.httpStatus;
    const code = response.error.code;
    if (status === 401 || status === 403 || code === "permission_denied") {
      publish({ ...EMPTY, unavailable: "denied" });
      return;
    }
    if (status === 404 || code === "unknown_op" || code === "not_found") {
      publish({ ...EMPTY, unavailable: "unsupported" });
      return;
    }
    publish({ ...snapshot, refreshing: false, failed: true });
  } else {
    publish({ ...snapshot, refreshing: false, failed: true });
  }

  if (listeners.size && visible() && !snapshot.unavailable) {
    clearTimer();
    timer = window.setTimeout(() => void fetchNow(false), nextDelayMs);
  }
}

function onVisibilityChange() {
  if (visible()) {
    bgFollowUpDone = false;
    void fetchNow(false);
  } else {
    clearTimer();
    inflight?.abort();
    inflight = null;
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1) {
    document.addEventListener("visibilitychange", onVisibilityChange);
    void fetchNow(false);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      document.removeEventListener("visibilitychange", onVisibilityChange);
      clearTimer();
      inflight?.abort();
      inflight = null;
    }
  };
}

const ignore = () => () => {};

/**
 * 订阅本机各 AI Runtime 的全局额度汇总；仅在启用且页面可见时拉取，多处消费共享一份状态。
 */
export function useGlobalUsageLimits(enabled: boolean): GlobalUsageSnapshot {
  return useSyncExternalStore(
    enabled ? subscribe : ignore,
    () => (enabled ? snapshot : EMPTY),
    () => EMPTY,
  );
}

/** 手动触发一次最新额度刷新（同时主动探测 Antigravity CLI 等支持主动查询的引擎）。 */
export function refreshGlobalUsageLimits() {
  if (snapshot.unavailable) return;
  void fetchNow(true);
}

export function resetGlobalUsageLimitsForTests() {
  clearTimer();
  inflight?.abort();
  inflight = null;
  listeners.clear();
  bgFollowUpDone = false;
  snapshot = EMPTY;
}
