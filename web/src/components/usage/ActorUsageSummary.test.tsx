// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { ActorUsageLimits } from "../../types";
import { isUsageWindowStale } from "../../utils/actorUsageLimits";
import { ActorUsageSummary } from "./ActorUsageSummary";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options?.time !== undefined ? `${key}:${String(options.time)}` : key,
    i18n: { language: "en" },
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-11T10:00:00Z"));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
});

async function render(usage: ActorUsageLimits | null, variant: "compact" | "full" = "compact") {
  await act(async () => root.render(<ActorUsageSummary usage={usage} variant={variant} />));
}

it("treats both daemon-marked stale windows and past reset timestamps as stale", () => {
  const now = Date.parse("2026-12-11T10:00:00Z");
  expect(
    isUsageWindowStale(
      {
        id: "five_hour",
        label_key: "five_hour",
        used_percent: 2,
        resets_at: "2026-12-11T12:00:00Z",
        reached: false,
        stale: true,
      },
      now,
    ),
  ).toBe(true);
  expect(
    isUsageWindowStale(
      {
        id: "five_hour",
        label_key: "five_hour",
        used_percent: 2,
        resets_at: "2026-12-11T09:59:00Z",
        reached: false,
        stale: false,
      },
      now,
    ),
  ).toBe(true);
  expect(
    isUsageWindowStale(
      {
        id: "seven_day",
        label_key: "seven_day",
        used_percent: 11,
        resets_at: "2026-12-15T00:00:00Z",
        reached: false,
        stale: false,
      },
      now,
    ),
  ).toBe(false);
});

it("hides old percentages, progress bars, and reached badges for stale windows in compact and full views", async () => {
  const usage: ActorUsageLimits = {
    windows: [
      {
        id: "five_hour",
        label_key: "five_hour",
        window_minutes: 300,
        used_percent: 100,
        resets_at: "2026-12-10T18:00:00Z",
        reached: true,
        stale: true,
      },
      {
        id: "seven_day",
        label_key: "seven_day",
        window_minutes: 10080,
        used_percent: 11,
        resets_at: "2026-12-16T08:00:00Z",
        reached: false,
        stale: false,
      },
    ],
    plan: "Max",
    source: "claude_statusline",
    updated_at: "2026-12-10T10:00:00Z",
  };

  for (const variant of ["compact", "full"] as const) {
    await render(usage, variant);
    const staleRow = host.querySelector('[data-usage-window="five_hour"]')!;
    expect(staleRow.getAttribute("data-usage-tone")).toBe("stale");
    expect(staleRow.querySelector("[data-usage-stale]")?.textContent).toBe("usageWindowEnded");
    expect(staleRow.querySelector("[data-usage-bar]")).toBeNull();
    expect(staleRow.querySelector("[data-usage-reached]")).toBeNull();
    expect(staleRow.textContent).not.toContain("100%");

    const activeRow = host.querySelector('[data-usage-window="seven_day"]')!;
    expect(activeRow.getAttribute("data-usage-tone")).toBe("ok");
    expect(activeRow.querySelector("[data-usage-bar]")).not.toBeNull();
    expect(activeRow.textContent).toContain("11%");

    const freshness = host.querySelector("[data-usage-freshness]")!;
    expect(freshness.textContent).toContain("usageUpdated:");
    if (variant === "full") {
      expect(freshness.textContent).toContain("usageSource.claude_statusline");
      expect(freshness.textContent).toContain("Max");
    }
  }
});

it("transitions a window to stale once its resets_at passes on the client clock", async () => {
  const usage: ActorUsageLimits = {
    windows: [
      {
        id: "five_hour",
        label_key: "five_hour",
        window_minutes: 300,
        used_percent: 2,
        resets_at: "2026-12-11T09:00:00Z",
        reached: false,
        stale: false,
      },
    ],
    plan: null,
    source: "claude_statusline",
    updated_at: "2026-12-11T08:00:00Z",
  };

  await render(usage, "compact");
  const row = host.querySelector('[data-usage-window="five_hour"]')!;
  expect(row.getAttribute("data-usage-tone")).toBe("stale");
  expect(row.querySelector("[data-usage-bar]")).toBeNull();
  expect(row.textContent).not.toContain("2%");
});
