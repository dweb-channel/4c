// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { LiveElapsedTimer } from "./LiveElapsedTimer";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-29T00:00:10Z"));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const formatSeconds = (startMs: number | null, nowMs: number) => {
  if (startMs === null) return "";
  return `${Math.max(0, Math.floor((nowMs - startMs) / 1000))}s`;
};

describe("LiveElapsedTimer", () => {
  it("ticks every second inside the leaf node without re-rendering its parent", async () => {
    const startMs = Date.parse("2026-12-29T00:00:00Z");
    let parentRenders = 0;
    function Parent() {
      parentRenders += 1;
      return (
        <div>
          <LiveElapsedTimer startedAtMs={startMs} format={formatSeconds} showDot dataElapsed />
        </div>
      );
    }

    await act(async () => root.render(<Parent />));
    expect(parentRenders).toBe(1);
    expect(host.querySelector("[data-inline-live-elapsed]")?.textContent).toBe("·10s");

    await act(async () => {
      vi.advanceTimersByTime(3000);
    });
    expect(host.querySelector("[data-inline-live-elapsed]")?.textContent).toBe("·13s");
    // 父组件绝不因 1s 计时器触发重渲染
    expect(parentRenders).toBe(1);
  });

  it("renders nothing when startedAtMs is null", async () => {
    await act(async () =>
      root.render(<LiveElapsedTimer startedAtMs={null} format={formatSeconds} dataElapsed />),
    );
    expect(host.querySelector("[data-inline-live-elapsed]")?.textContent).toBeUndefined();
    expect(host.querySelector("[data-inline-live-elapsed]")).toBeNull();
  });

  it("inserts a leading dot separator before freshness when showDot is enabled", async () => {
    const startMs = Date.parse("2026-12-29T00:00:00Z");
    await act(async () =>
      root.render(
        <LiveElapsedTimer
          startedAtMs={startMs}
          activityAtMs={startMs + 8000}
          format={formatSeconds}
          showDot
          dataElapsed
        />,
      ),
    );
    expect(host.querySelector("[data-live-time-dot]")?.textContent).toBe("·");
    expect(host.querySelector("[data-inline-live-elapsed]")?.textContent).toBe(
      "·turnActivity.justNow·10s",
    );
  });
});
