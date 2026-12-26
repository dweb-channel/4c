// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../types";
import { GroupTopTabsBar, type GroupTopTabsBarProps } from "./GroupTopTabsBar";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

const baseActors: Actor[] = [
  {
    id: "dev",
    title: "dev",
    runtime: "claude",
    running: true,
    effective_working_state: "working",
    unread_count: 2,
  } as Actor,
  {
    id: "design",
    title: "design",
    runtime: "antigravity",
    running: true,
    effective_working_state: "error",
  } as Actor,
  { id: "idle-peer", title: "Tester", runtime: "codex", running: false } as Actor,
];

describe("GroupTopTabsBar", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  async function renderBar(overrides: Partial<GroupTopTabsBarProps> = {}) {
    const props: GroupTopTabsBarProps = {
      groupId: "g1",
      actors: baseActors,
      liveWorkCards: [],
      isDark: false,
      readOnly: false,
      actorStatusProvisional: false,
      messagesActive: true,
      activeMemberId: null,
      shownPaneIds: [],
      primaryPaneId: null,
      unreadCount: 0,
      terminal: { running: true },
      onSelectMessages: vi.fn(),
      onSelectActor: vi.fn(),
      onToggleTuiMode: vi.fn(),
      onAddAgent: vi.fn(),
      ...overrides,
    };
    await act(async () => {
      root.render(<GroupTopTabsBar {...props} />);
    });
    return props;
  }

  it("renders messages tab, member tabs with status/badges, group terminal, and add button", async () => {
    const props = await renderBar({ unreadCount: 5 });

    const messagesTab = host.querySelector<HTMLButtonElement>('[data-group-tab="messages"]')!;
    expect(messagesTab.getAttribute("aria-selected")).toBe("true");
    expect(messagesTab.textContent).toContain("workView.messages");
    expect(messagesTab.textContent).toContain("5");

    const devTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="dev"]')!;
    expect(devTab.textContent).toContain("dev");
    expect(devTab.querySelector('[data-member-tab-dot="working"]')).not.toBeNull();
    expect(devTab.querySelector('[data-tab-badge="mail"]')?.textContent).toContain("2");

    const designTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="design"]')!;
    expect(designTab.querySelector('[data-member-tab-dot="attention"]')).not.toBeNull();

    const stoppedTab = host.querySelector<HTMLButtonElement>(
      '[data-group-tab-member="idle-peer"]',
    )!;
    expect(stoppedTab.dataset.tone).toBe("stopped");
    expect(stoppedTab.textContent).toContain("Tester");

    await act(async () => devTab.click());
    expect(props.onSelectActor).toHaveBeenCalledWith("dev");

    const terminalTab = host.querySelector<HTMLButtonElement>("[data-group-terminal-key]")!;
    expect(terminalTab.dataset.groupTerminalKey).toBe("running");
    await act(async () => terminalTab.click());
    expect(props.onToggleTuiMode).toHaveBeenCalledTimes(1);

    const addBtn = host.querySelector<HTMLButtonElement>("[data-group-tab-add]")!;
    await act(async () => addBtn.click());
    expect(props.onAddAgent).toHaveBeenCalledTimes(1);
  });

  it("highlights active member tab in chat mode and offers TUI toggle even without group terminal", async () => {
    const props = await renderBar({
      messagesActive: true,
      activeMemberId: "design",
      terminal: null,
    });

    const messagesTab = host.querySelector<HTMLButtonElement>('[data-group-tab="messages"]')!;
    const designTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="design"]')!;
    const tuiToggle = host.querySelector<HTMLButtonElement>("[data-group-tui-toggle]")!;

    expect(messagesTab.getAttribute("aria-selected")).toBe("false");
    expect(designTab.dataset.groupTabActive).toBe("primary");
    expect(tuiToggle.dataset.groupTuiToggle).toBe("chat");
    expect(tuiToggle.getAttribute("aria-pressed")).toBe("false");

    await act(async () => tuiToggle.click());
    expect(props.onToggleTuiMode).toHaveBeenCalledTimes(1);

    await renderBar({
      messagesActive: false,
      activeMemberId: "design",
      shownPaneIds: ["design"],
      primaryPaneId: "design",
      terminal: null,
    });
    const activeToggle = host.querySelector<HTMLButtonElement>("[data-group-tui-toggle]")!;
    expect(activeToggle.dataset.groupTuiToggle).toBe("tui");
    expect(activeToggle.getAttribute("aria-pressed")).toBe("true");
  });

  it("marks primary and visible tabs in split mode and switches back to messages", async () => {
    const props = await renderBar({
      messagesActive: false,
      shownPaneIds: ["dev", "design"],
      primaryPaneId: "design",
    });

    const messagesTab = host.querySelector<HTMLButtonElement>('[data-group-tab="messages"]')!;
    const devTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="dev"]')!;
    const designTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="design"]')!;
    const stoppedTab = host.querySelector<HTMLButtonElement>(
      '[data-group-tab-member="idle-peer"]',
    )!;

    expect(messagesTab.getAttribute("aria-selected")).toBe("false");
    expect(designTab.dataset.groupTabActive).toBe("primary");
    expect(devTab.dataset.groupTabActive).toBe("visible");
    expect(stoppedTab.dataset.groupTabActive).toBeUndefined();

    await act(async () => messagesTab.click());
    expect(props.onSelectMessages).toHaveBeenCalledTimes(1);
  });

  it("supports keyboard tablist navigation and hides add button in read-only mode", async () => {
    await renderBar({ readOnly: true, terminal: null });
    expect(host.querySelector("[data-group-tab-add]")).toBeNull();
    expect(host.querySelector("[data-group-terminal-key]")).toBeNull();

    const messagesTab = host.querySelector<HTMLButtonElement>('[data-group-tab="messages"]')!;
    const devTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="dev"]')!;
    messagesTab.focus();
    await act(async () => {
      messagesTab.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    });
    expect(document.activeElement).toBe(devTab);
  });

  it("synchronizes member working dots with liveTurnSync active and settled sets", async () => {
    const syncActors: Actor[] = [
      {
        id: "dev",
        title: "dev",
        runtime: "claude",
        running: true,
        effective_working_state: "working",
      } as Actor,
      {
        id: "helper",
        title: "helper",
        runtime: "antigravity",
        running: true,
        effective_working_state: "idle",
      } as Actor,
    ];

    await renderBar({
      actors: syncActors,
      liveTurnSync: { activeActorIds: new Set(["helper"]), settledActorIds: new Set(["dev"]) },
    });

    const devTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="dev"]')!;
    const helperTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="helper"]')!;

    expect(devTab.dataset.tone).toBe("idle");
    expect(devTab.querySelector('[data-member-tab-dot="working"]')).toBeNull();
    expect(helperTab.dataset.tone).toBe("active");
    expect(helperTab.querySelector('[data-member-tab-dot="working"]')).not.toBeNull();
  });

  it("opens actor quick menu via right-click on any tab and subtle ellipsis on the active tab", async () => {
    const onEdit = vi.fn();
    const onToggleEnabled = vi.fn();
    const onRelaunch = vi.fn();
    const onRemove = vi.fn();
    const actors: Actor[] = [
      { id: "dev", title: "dev", runtime: "claude", running: true } as Actor,
      { id: "mac", title: "Mac Tauri", runtime: "antigravity", running: false } as Actor,
    ];

    await renderBar({
      actors,
      messagesActive: true,
      activeMemberId: "dev",
      actorActions: { onEdit, onToggleEnabled, onRelaunch, onRemove },
    });

    // 每个成员 Tab 固定预留 ⋮ 槽位避免切换抖动：仅当前选中项默认可见，未选中项默认透明隐藏。
    const devMenuEl = host.querySelector<HTMLButtonElement>('[data-group-tab-member-menu="dev"]')!;
    const macMenuEl = host.querySelector<HTMLButtonElement>('[data-group-tab-member-menu="mac"]')!;
    expect(devMenuEl).not.toBeNull();
    expect(devMenuEl.dataset.menuVisible).toBe("true");
    expect(macMenuEl).not.toBeNull();
    expect(macMenuEl.dataset.menuVisible).toBe("false");

    // 右键未选中的已停止成员 Tab，一步弹出菜单并可直接编辑。
    const macTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="mac"]')!;
    await act(async () => {
      macTab.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    });
    const editItem = document.body.querySelector<HTMLButtonElement>(
      '[role="menuitem"][data-menu-action="edit-actor"]',
    )!;
    expect(editItem).not.toBeNull();
    expect(
      document.body.querySelector('[role="menuitem"][data-menu-action="launch-actor"]'),
    ).not.toBeNull();
    expect(
      document.body.querySelector('[role="menuitem"][data-menu-action="remove-actor"]'),
    ).not.toBeNull();
    await act(async () => editItem.click());
    expect(onEdit).toHaveBeenCalledWith(actors[1]);

    // 点击选中成员 Tab 的 ⋯ 按钮弹出菜单，支持停止/重启/移除。
    const devMenuBtn = host.querySelector<HTMLButtonElement>('[data-group-tab-member-menu="dev"]')!;
    await act(async () => devMenuBtn.click());
    const removeItem = document.body.querySelector<HTMLButtonElement>(
      '[role="menuitem"][data-menu-action="remove-actor"]',
    )!;
    expect(
      document.body.querySelector('[role="menuitem"][data-menu-action="stop-actor"]'),
    ).not.toBeNull();
    expect(
      document.body.querySelector('[role="menuitem"][data-menu-action="relaunch-actor"]'),
    ).not.toBeNull();
    await act(async () => removeItem.click());
    expect(onRemove).toHaveBeenCalledWith(actors[0]);

    // 只读模式隐藏 ⋯ 且右键不弹菜单。
    await renderBar({
      actors,
      readOnly: true,
      messagesActive: true,
      activeMemberId: "dev",
      actorActions: { onEdit, onToggleEnabled, onRelaunch, onRemove },
    });
    expect(host.querySelector('[data-group-tab-member-menu="dev"]')).toBeNull();
  });
});
