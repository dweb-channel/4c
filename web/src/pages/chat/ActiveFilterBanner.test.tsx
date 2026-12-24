// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../types";
import { ActiveFilterBanner } from "./ActiveFilterBanner";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const actors: Actor[] = [
  { id: "leader", title: "Coordinator", runtime: "claude", role: "foreman", enabled: true },
  { id: "design", title: "Design", runtime: "custom", role: "peer", enabled: true },
];

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

describe("ActiveFilterBanner", () => {
  it("renders removable chips for scope and each sender, plus a clear-all action", () => {
    const onClear = vi.fn();
    const onClearFilter = vi.fn();
    const onRemoveSender = vi.fn();

    act(() => {
      root.render(
        <ActiveFilterBanner
          filter="pinned"
          senders={["leader", "user"]}
          actors={actors}
          pinnedCount={5}
          onClear={onClear}
          onClearFilter={onClearFilter}
          onRemoveSender={onRemoveSender}
        />,
      );
    });

    expect(host.querySelector('[data-active-filter-chip="scope"]')).not.toBeNull();
    expect(host.querySelector("[data-pinned-count]")?.textContent).toBe("5");
    expect(host.querySelector('[data-active-filter-chip="sender:leader"]')).not.toBeNull();
    expect(host.querySelector('[data-active-filter-chip="sender:user"]')).not.toBeNull();

    // 移除范围条件
    act(() => {
      host.querySelector<HTMLButtonElement>('[data-active-filter-remove="scope"]')!.click();
    });
    expect(onClearFilter).toHaveBeenCalledTimes(1);

    // 精准移除单个发言者
    act(() => {
      host.querySelector<HTMLButtonElement>('[data-active-filter-remove="sender:leader"]')!.click();
    });
    expect(onRemoveSender).toHaveBeenCalledWith("leader");

    // 全部退出
    act(() => {
      host.querySelector<HTMLButtonElement>("[data-active-filter-exit]")!.click();
    });
    expect(onClear).toHaveBeenCalledTimes(1);
  });

  it("clears on Escape outside editable inputs", () => {
    const onClear = vi.fn();
    act(() => {
      root.render(
        <div>
          <input data-test-input />
          <ActiveFilterBanner
            filter="user"
            senders={[]}
            actors={actors}
            pinnedCount={null}
            onClear={onClear}
          />
        </div>,
      );
    });

    const input = host.querySelector<HTMLInputElement>("[data-test-input]")!;
    act(() => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(onClear).not.toHaveBeenCalled();

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(onClear).toHaveBeenCalledTimes(1);
  });

  it("displays readable shared-group member and remote agent labels in sender chips", () => {
    act(() => {
      root.render(
        <ActiveFilterBanner
          filter="all"
          senders={["user:mumu", "mumu-agent"]}
          actors={actors}
          sharedGroup={{
            handle: "me",
            people: [{ handle: "mumu", name: "Mumu MacBook", removed: false }],
            agents: [{ id: "mumu-agent", handle: "mumu", title: "木木", enabled: true }],
          }}
          pinnedCount={null}
          onClear={vi.fn()}
        />,
      );
    });

    expect(
      host.querySelector('[data-active-filter-chip="sender:user:mumu"]')?.textContent,
    ).toContain("Mumu MacBook");
    expect(
      host.querySelector('[data-active-filter-chip="sender:mumu-agent"]')?.textContent,
    ).toContain("木木");
  });
});
