// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { appBadgeCount, useAppBadge } from "./appBadge";
import type { Summary } from "./usePendingSummary";

const fresh = (pending: number): Summary => ({ state: "fresh", pending });

it("counts what waits for the user across groups", () => {
  expect(appBadgeCount({})).toBe(0);
  expect(appBadgeCount({ a: fresh(2), b: fresh(3) })).toBe(5);
  expect(
    appBadgeCount({
      a: fresh(1),
      b: {
        state: "fresh",
        pending: 4,
        unattended: { state: "fresh", needsUser: 1, withChet: 3, unknown: 0 },
      },
    }),
  ).toBe(2);
});

it("does not guess while any count is uncertain", () => {
  expect(appBadgeCount({ a: fresh(1), b: { state: "stale", pending: 2 } })).toBeNull();
  expect(appBadgeCount({ a: { state: "unknown", pending: null } })).toBeNull();
  expect(
    appBadgeCount({
      a: {
        state: "fresh",
        pending: 2,
        unattended: { state: "unknown", needsUser: null, withChet: null, unknown: null },
      },
    }),
  ).toBeNull();
});

const setAppBadge = vi.fn().mockResolvedValue(undefined);
const clearAppBadge = vi.fn().mockResolvedValue(undefined);
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

function Probe({ enabled, summaries }: { enabled: boolean; summaries: Record<string, Summary> }) {
  useAppBadge(enabled, summaries);
  return null;
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.clearAllMocks();
  Object.assign(navigator, { setAppBadge, clearAppBadge });
  host = document.createElement("div");
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  Reflect.deleteProperty(navigator, "setAppBadge");
  Reflect.deleteProperty(navigator, "clearAppBadge");
});

it("sets, keeps and clears the badge as the count changes", () => {
  act(() => root.render(<Probe enabled summaries={{ a: fresh(3) }} />));
  expect(setAppBadge).toHaveBeenLastCalledWith(3);

  act(() => root.render(<Probe enabled summaries={{ a: { state: "stale", pending: 3 } }} />));
  expect(setAppBadge).toHaveBeenCalledTimes(1);
  expect(clearAppBadge).not.toHaveBeenCalled();

  act(() => root.render(<Probe enabled summaries={{ a: fresh(0) }} />));
  expect(clearAppBadge).toHaveBeenCalledTimes(1);

  act(() => root.render(<Probe enabled summaries={{ a: fresh(2) }} />));
  act(() => root.render(<Probe enabled={false} summaries={{ a: fresh(2) }} />));
  expect(clearAppBadge).toHaveBeenCalledTimes(2);
});
