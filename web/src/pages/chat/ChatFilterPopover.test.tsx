// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../types";
import { ChatFilterPopover, type ChatFilterPopoverProps } from "./ChatFilterPopover";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const actors: Actor[] = [
  { id: "design", title: "Design", runtime: "custom", role: "peer", enabled: true },
  { id: "leader", title: "Coordinator", runtime: "claude", role: "foreman", enabled: true },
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

function renderPopover(overrides: Partial<ChatFilterPopoverProps> = {}) {
  const props: ChatFilterPopoverProps = {
    filter: "all",
    senders: [],
    actors,
    isDark: false,
    pinned: { count: 3 },
    attachmentsOffered: true,
    collapseInternalChatter: true,
    onToggleCollapseInternalChatter: vi.fn(),
    onFilterChange: vi.fn(),
    onSendersChange: vi.fn(),
    onClearAll: vi.fn(),
    ...overrides,
  };
  act(() => {
    root.render(<ChatFilterPopover {...props} />);
  });
  return props;
}

describe("ChatFilterPopover", () => {
  it("shows an active dot only when a filter or sender is active", () => {
    renderPopover();
    const trigger = host.querySelector<HTMLButtonElement>("[data-chat-filter-trigger]")!;
    expect(trigger).not.toBeNull();
    expect(trigger.dataset.chatFilterActive).toBeUndefined();
    expect(trigger.querySelector("[data-chat-filter-dot]")).toBeNull();

    renderPopover({ filter: "user" });
    expect(trigger.dataset.chatFilterActive).toBe("true");
    expect(trigger.querySelector("[data-chat-filter-dot]")).not.toBeNull();
  });

  it("opens grouped sections, switches scope/views without starting a view transition, toggles internal chatter folding, and supports multi-sender selection", () => {
    const startViewTransition = vi.fn();
    Object.defineProperty(document, "startViewTransition", {
      value: startViewTransition,
      configurable: true,
    });
    const props = renderPopover();
    const trigger = host.querySelector<HTMLButtonElement>("[data-chat-filter-trigger]")!;
    act(() => trigger.click());

    const popover = document.querySelector("[data-chat-filter-popover]");
    expect(popover).not.toBeNull();

    // 切换为「与我相关」不触发浏览器 View Transition（避免 Top Layer 遮挡浮层）
    const userOption = popover!.querySelector<HTMLButtonElement>(
      '[data-chat-filter-option="user"]',
    )!;
    act(() => userOption.click());
    expect(props.onFilterChange).toHaveBeenCalledWith("user");
    expect(startViewTransition).not.toHaveBeenCalled();

    // 切换折叠内部协作开关
    const chatterToggle = popover!.querySelector<HTMLButtonElement>(
      "[data-chat-filter-collapse-chatter]",
    )!;
    expect(chatterToggle.getAttribute("aria-checked")).toBe("true");
    act(() => chatterToggle.click());
    expect(props.onToggleCollapseInternalChatter).toHaveBeenCalledTimes(1);

    // 领班排在普通成员前，用户项使用 messageAuthorYou 文案键
    const senderNodes = Array.from(
      popover!.querySelectorAll<HTMLButtonElement>("[data-chat-filter-sender]"),
    );
    expect(senderNodes.map((el) => el.dataset.chatFilterSender)).toEqual([
      "user",
      "leader",
      "design",
    ]);
    expect(senderNodes[0].textContent).toContain("messageAuthorYou");

    // 勾选发言者（多选不关闭面板）
    const leaderBtn = popover!.querySelector<HTMLButtonElement>(
      '[data-chat-filter-sender="leader"]',
    )!;
    act(() => leaderBtn.click());
    expect(props.onSendersChange).toHaveBeenCalledWith(["leader"]);
    expect(document.querySelector("[data-chat-filter-popover]")).not.toBeNull();

    // 点击「已固定」切换视图并关闭面板
    const pinnedBtn = popover!.querySelector<HTMLButtonElement>(
      '[data-chat-filter-option="pinned"]',
    )!;
    expect(pinnedBtn.querySelector("[data-chat-filter-pinned-count]")?.textContent).toBe("3");
    act(() => pinnedBtn.click());
    expect(props.onFilterChange).toHaveBeenCalledWith("pinned");
    expect(document.querySelector("[data-chat-filter-popover]")).toBeNull();
  });

  it("retains departed selected senders and supports clearing senders or resetting all filters", () => {
    const props = renderPopover({ filter: "attachments", senders: ["ghost", "leader"] });
    const trigger = host.querySelector<HTMLButtonElement>("[data-chat-filter-trigger]")!;
    act(() => trigger.click());

    const popover = document.querySelector("[data-chat-filter-popover]")!;
    const ghostBtn = popover.querySelector<HTMLButtonElement>('[data-chat-filter-sender="ghost"]');
    expect(ghostBtn).not.toBeNull();

    // 取消勾选某位发言者
    act(() => ghostBtn!.click());
    expect(props.onSendersChange).toHaveBeenCalledWith(["leader"]);

    // 一键清除发言者
    const clearSenders = popover.querySelector<HTMLButtonElement>(
      "[data-chat-filter-clear-senders]",
    )!;
    act(() => clearSenders.click());
    expect(props.onSendersChange).toHaveBeenCalledWith([]);

    // 底部恢复全部消息并关闭面板
    const resetAll = popover.querySelector<HTMLButtonElement>("[data-chat-filter-reset-all]")!;
    act(() => resetAll.click());
    expect(props.onClearAll).toHaveBeenCalledTimes(1);
    expect(document.querySelector("[data-chat-filter-popover]")).toBeNull();
  });

  it("lists shared-group remote people and enabled remote agents in the sender filter", () => {
    const props = renderPopover({
      sharedGroup: {
        handle: "me",
        people: [
          { handle: "me", name: "Me", removed: false },
          { handle: "mumu", name: "Mumu MacBook", removed: false },
          { handle: "gone", name: "Removed User", removed: true },
        ],
        agents: [
          { id: "mumu-agent", handle: "mumu", title: "木木", enabled: true },
          { id: "mumu-disabled", handle: "mumu", title: "停用助手", enabled: false },
          { id: "gone-agent", handle: "gone", title: "旧助手", enabled: true },
        ],
      },
    });
    const trigger = host.querySelector<HTMLButtonElement>("[data-chat-filter-trigger]")!;
    act(() => trigger.click());

    const popover = document.querySelector("[data-chat-filter-popover]")!;
    const senderNodes = Array.from(
      popover.querySelectorAll<HTMLButtonElement>("[data-chat-filter-sender]"),
    );
    expect(senderNodes.map((el) => el.dataset.chatFilterSender)).toEqual([
      "user",
      "leader",
      "design",
      "user:mumu",
      "mumu-agent",
    ]);
    expect(senderNodes[3].textContent).toContain("Mumu MacBook");
    expect(senderNodes[4].textContent).toContain("木木");

    act(() => senderNodes[4].click());
    expect(props.onSendersChange).toHaveBeenCalledWith(["mumu-agent"]);
  });
});
