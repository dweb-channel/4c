import type { ActorUsageLimits, ActorUsageWindow } from "../types";

/** The daemon's report, or null when it is absent or not shaped like one. */
export function readActorUsageLimits(value: unknown): ActorUsageLimits | null {
  if (!value || typeof value !== "object") return null;
  const record = value as Partial<ActorUsageLimits>;
  if (!Array.isArray(record.windows) || typeof record.updated_at !== "string") return null;
  const windows = record.windows.filter(
    (window): window is ActorUsageWindow =>
      !!window &&
      typeof window.id === "string" &&
      typeof window.used_percent === "number" &&
      Number.isFinite(window.used_percent),
  );
  return {
    windows: windows.map((window) => ({
      ...window,
      display_label: typeof window.display_label === "string" ? window.display_label : null,
    })),
    plan: typeof record.plan === "string" ? record.plan : null,
    source: typeof record.source === "string" ? record.source : "",
    updated_at: record.updated_at,
  };
}

/** 比较两份额度快照是否完全等价（不仅比时间，也比来源、套餐与各窗口状态）。 */
export function sameActorUsageLimits(
  a: ActorUsageLimits | null | undefined,
  b: ActorUsageLimits | null | undefined,
): boolean {
  if (!a && !b) return true;
  if (!a || !b) return false;
  if (
    a.updated_at !== b.updated_at ||
    a.source !== b.source ||
    (a.plan ?? null) !== (b.plan ?? null) ||
    a.windows.length !== b.windows.length
  ) {
    return false;
  }
  return a.windows.every((left, index) => {
    const right = b.windows[index];
    return (
      left.id === right.id &&
      left.label_key === right.label_key &&
      (left.display_label ?? null) === (right.display_label ?? null) &&
      (left.window_minutes ?? null) === (right.window_minutes ?? null) &&
      left.used_percent === right.used_percent &&
      (left.resets_at ?? null) === (right.resets_at ?? null) &&
      left.reached === right.reached &&
      left.stale === right.stale
    );
  });
}

/** Bar width: the used share, kept within the bar even past the limit. */
export function usageBarPercent(window: ActorUsageWindow): number {
  return Math.min(100, Math.max(0, window.used_percent));
}

/** True when the daemon marked this window stale, or its reset time has already passed. */
export function isUsageWindowStale(window: ActorUsageWindow, now: number): boolean {
  if (window.stale) return true;
  if (!window.resets_at) return false;
  const resetAt = Date.parse(window.resets_at);
  return Number.isFinite(resetAt) && resetAt <= now;
}

/** "2h 05m", "3d 4h", "12m"; null once the moment has passed or is unknown. */
export function formatDurationUntil(iso: string | null | undefined, now: number): string | null {
  if (!iso) return null;
  const at = Date.parse(iso);
  if (!Number.isFinite(at) || at <= now) return null;
  const minutes = Math.ceil((at - now) / 60_000);
  const days = Math.floor(minutes / 1_440);
  const hours = Math.floor((minutes % 1_440) / 60);
  const rest = minutes % 60;
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${String(rest).padStart(2, "0")}m`;
  return `${rest}m`;
}

/** Whole minutes since a moment, never negative; null when unknown. */
export function minutesSince(iso: string | null | undefined, now: number): number | null {
  if (!iso) return null;
  const at = Date.parse(iso);
  if (!Number.isFinite(at)) return null;
  return Math.max(0, Math.floor((now - at) / 60_000));
}

/**
 * 汇总某个 Runtime 的主显示百分比：取所有未过期窗口中最高使用率（与底栏紧凑视图语义一致）。
 * 当全部窗口均已过期或无数据时返回 null。
 */
export function primaryUsageReading(
  usage: ActorUsageLimits | null | undefined,
  now: number,
): { percent: number; reached: boolean; tone: "ok" | "high" | "reached" } | null {
  if (!usage || usage.windows.length === 0) return null;
  const active = usage.windows.filter((window) => !isUsageWindowStale(window, now));
  if (active.length === 0) return null;
  const top = active.reduce((best, current) =>
    current.used_percent > best.used_percent ? current : best,
  );
  const percent = Math.round(top.used_percent);
  const reached = active.some((window) => window.reached) || percent >= 100;
  const tone = reached ? "reached" : percent >= 80 ? "high" : "ok";
  return { percent, reached, tone };
}

/** The label key and values for a window: a known one by its id, any other by its length. */
export function usageWindowLabel(window: ActorUsageWindow): {
  key: string;
  values?: Record<string, number>;
} {
  if (["five_hour", "seven_day", "thirty_day"].includes(window.label_key)) {
    return { key: `usageWindow.${window.label_key}` };
  }
  const minutes = Number(window.window_minutes || 0);
  if (minutes > 0 && minutes % 1_440 === 0) {
    return { key: "usageWindow.days", values: { count: minutes / 1_440 } };
  }
  if (minutes > 0 && minutes % 60 === 0) {
    return { key: "usageWindow.hours", values: { count: minutes / 60 } };
  }
  if (minutes > 0) return { key: "usageWindow.minutes", values: { count: minutes } };
  return { key: "usageWindow.other" };
}
