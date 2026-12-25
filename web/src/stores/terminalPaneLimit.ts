import { useSyncExternalStore } from "react";

// The most terminals one page of the terminal view may show. This browser remembers the
// choice for every Group. A work area too small for the choice shows fewer panes; it never
// shows more.
export type TerminalPaneLimit = 1 | 2 | 4;
/** The layout a pane's restore key returns to after 「一屏 1 个」. */
export type TerminalRestoreLimit = 2 | 4;

export const TERMINAL_PANE_LIMIT_STORAGE_KEY = "cccc-terminal-pane-limit";
export const TERMINAL_PANE_RESTORE_STORAGE_KEY = "cccc-terminal-pane-restore-limit";
export const DEFAULT_TERMINAL_PANE_LIMIT: TerminalPaneLimit = 1;
export const TERMINAL_PANE_LIMITS: readonly TerminalPaneLimit[] = [1, 2, 4];

export function normalizeTerminalPaneLimit(value: unknown): TerminalPaneLimit {
  const limit = typeof value === "string" ? Number(value) : value;
  return limit === 1 || limit === 2 || limit === 4 ? limit : DEFAULT_TERMINAL_PANE_LIMIT;
}

function normalizeRestoreLimit(value: unknown): TerminalRestoreLimit {
  const limit = typeof value === "string" ? Number(value) : value;
  return limit === 2 ? 2 : 4;
}

function load<T>(key: string, normalize: (value: unknown) => T, fallback: T): T {
  try {
    if (typeof localStorage === "undefined") return fallback;
    return normalize(localStorage.getItem(key));
  } catch (error) {
    console.warn("Failed to read the terminal layout from localStorage:", error);
    return fallback;
  }
}

function save(key: string, value: number): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(key, String(value));
  } catch (error) {
    console.warn("Failed to persist the terminal layout to localStorage:", error);
  }
}

// One page holds one value, as with the composer send key: localStorage only tells a new
// page the saved choice, and other tabs keep theirs until their user changes it there.
const limitListeners = new Set<() => void>();
let pageLimit: TerminalPaneLimit | undefined;
let pageRestoreLimit: TerminalRestoreLimit | undefined;
/** 仅当本次通过分屏窗格的「最大化」进入单页时记录来源分屏数，默认单页或外观菜单主动切单页时为 null。 */
let pageMaximizedFrom: TerminalRestoreLimit | null = null;

export function readTerminalPaneLimit(): TerminalPaneLimit {
  pageLimit ??= load(
    TERMINAL_PANE_LIMIT_STORAGE_KEY,
    normalizeTerminalPaneLimit,
    DEFAULT_TERMINAL_PANE_LIMIT,
  );
  return pageLimit;
}

export function readTerminalRestoreLimit(): TerminalRestoreLimit {
  pageRestoreLimit ??= load(TERMINAL_PANE_RESTORE_STORAGE_KEY, normalizeRestoreLimit, 4);
  return pageRestoreLimit;
}

export function readTerminalMaximizedFrom(): TerminalRestoreLimit | null {
  return pageMaximizedFrom;
}

function subscribeTerminalPaneLimit(listener: () => void): () => void {
  limitListeners.add(listener);
  return () => {
    limitListeners.delete(listener);
  };
}

/** Changes this page's limit at once, then persists it; a failed save still applies here.
 * Only maximizing a split pane records a restore target; choosing Single directly clears it. */
export function setTerminalPaneLimit(
  next: TerminalPaneLimit,
  options?: { fromMaximize?: boolean },
): void {
  const previous = readTerminalPaneLimit();
  if (next === 1 && previous !== 1 && options?.fromMaximize) {
    pageRestoreLimit = previous;
    pageMaximizedFrom = previous;
    save(TERMINAL_PANE_RESTORE_STORAGE_KEY, previous);
  } else {
    pageMaximizedFrom = null;
  }
  pageLimit = next;
  save(TERMINAL_PANE_LIMIT_STORAGE_KEY, next);
  for (const notify of limitListeners) notify();
}

export function useTerminalPaneLimit(): TerminalPaneLimit {
  return useSyncExternalStore(
    subscribeTerminalPaneLimit,
    readTerminalPaneLimit,
    () => DEFAULT_TERMINAL_PANE_LIMIT,
  );
}

export function useTerminalRestoreLimit(): TerminalRestoreLimit {
  return useSyncExternalStore(subscribeTerminalPaneLimit, readTerminalRestoreLimit, () => 4);
}

export function useTerminalMaximizedFrom(): TerminalRestoreLimit | null {
  return useSyncExternalStore(subscribeTerminalPaneLimit, readTerminalMaximizedFrom, () => null);
}
