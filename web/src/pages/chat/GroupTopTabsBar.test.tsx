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

  it("shows each member's own title without appending a foreman suffix and keeps selection by ID", async () => {
    const props = await renderBar({
      actors: [
        { ...baseActors[0], id: "lead", title: "dev", role: "foreman" },
        { ...baseActors[1], id: "dev", title: "", role: "peer" },
      ],
    });
    const tab = (id: string) =>
      host.querySelector<HTMLButtonElement>(`[data-group-tab-member="${id}"]`)!;
    expect(tab("lead").textContent).toContain("dev");
    expect(tab("lead").textContent).not.toContain("foreman");
    expect(tab("dev").textContent).not.toContain("foreman");
    await act(async () => tab("lead").click());
    expect(props.onSelectActor).toHaveBeenLastCalledWith("lead");
    await act(async () => tab("dev").click());
    expect(props.onSelectActor).toHaveBeenLastCalledWith("dev");
  });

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

  it("hides the member TUI toggle for structured and ACP members even alongside PTY members, and falls back to the Group shell", async () => {
    const member = { activeMemberId: "dev", terminal: { running: false } };
    const structured: Actor = { ...baseActors[0], runtime_mode: "structured" };
    const acp: Actor = { ...baseActors[1], runtime_mode: "acp" };
    const ptyPeer: Actor = { ...baseActors[2], effective_runtime_mode: "default" };
    for (const actors of [[structured], [acp], [structured, acp], [structured, ptyPeer]]) {
      await renderBar({ ...member, actors, activeMemberId: actors[0].id });
      // 选中结构化/ACP 成员时不再展示成员 TUI 切换键，若有工作组终端则直达工作组共享终端。
      expect(host.querySelector("[data-group-tui-toggle]")).toBeNull();
      expect(host.querySelector('[data-group-terminal-key="closed"]')).not.toBeNull();
      expect(host.querySelector("[data-group-tab-member]")?.getAttribute("aria-label")).toBe(
        actors[0].title,
      );
      expect(host.querySelector("[data-group-tab-add]")).not.toBeNull();
    }

    // 无工作组共享终端时，选中结构化/ACP 成员直接隐藏终端按钮。
    await renderBar({
      actors: [structured, ptyPeer],
      activeMemberId: structured.id,
      terminal: null,
    });
    expect(host.querySelector("[data-group-tui-toggle], [data-group-terminal-key]")).toBeNull();

    // 切到同组里的 PTY 成员时，恢复成员 TUI 切换按钮。
    await renderBar({ ...member, actors: [structured, ptyPeer], activeMemberId: ptyPeer.id });
    expect(host.querySelector('[data-group-tui-toggle="chat"]')).not.toBeNull();

    // The running mode wins over a saved change that has not taken effect yet.
    await renderBar({
      ...member,
      actors: [
        { ...structured, runtime_mode: "default", effective_runtime_mode: "structured" },
        acp,
      ],
      terminal: null,
    });
    expect(host.querySelector("[data-group-tui-toggle]")).toBeNull();
  });

  it("keeps the way back from a terminal and the separate Group shell in structured groups", async () => {
    const actors: Actor[] = [{ ...baseActors[0], runtime_mode: "structured" }];
    const props = await renderBar({ actors, activeMemberId: "dev", messagesActive: false });
    const back = host.querySelector<HTMLButtonElement>('[data-group-tui-toggle="tui"]')!;
    await act(async () => back.click());
    expect(props.onToggleTuiMode).toHaveBeenCalledOnce();
    await renderBar({ actors, terminal: { running: false } });
    expect(host.querySelector('[data-group-terminal-key="closed"]')).not.toBeNull();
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

  it("opens member settings from the explicit top-bar button, keeps right-click menu, and renders no tab underlines", async () => {
    const onEdit = vi.fn();
    const onToggleEnabled = vi.fn();
    const onRelaunch = vi.fn();
    const onRemove = vi.fn();
    const actors: Actor[] = [
      { id: "dev", title: "dev", runtime: "claude", running: true } as Actor,
      { id: "mac", title: "Mac Tauri", runtime: "antigravity", running: false } as Actor,
    ];

    // 停留在「消息」Tab 时不展示成员设置按钮，且全栏无下划线元素。
    await renderBar({
      actors,
      messagesActive: true,
      activeMemberId: null,
      actorActions: { onEdit, onToggleEnabled, onRelaunch, onRemove },
    });
    expect(host.querySelector("[data-tab-underline]")).toBeNull();
    expect(host.querySelector("[data-group-tab-member-settings]")).toBeNull();

    // 选中成员后顶栏露出清晰可见的成员设置按钮（不再藏在弱灰 ⋮ 里），点击一步直达右侧抽屉。
    await renderBar({
      actors,
      messagesActive: true,
      activeMemberId: "dev",
      actorActions: { onEdit, onToggleEnabled, onRelaunch, onRemove },
    });
    expect(host.querySelector("[data-tab-underline]")).toBeNull();
    expect(host.querySelector('[data-group-tab-member-menu="dev"]')).toBeNull();
    const settingsBtn = host.querySelector<HTMLButtonElement>(
      '[data-group-tab-member-settings="dev"]',
    )!;
    expect(settingsBtn).not.toBeNull();
    await act(async () => settingsBtn.click());
    expect(onEdit).toHaveBeenCalledWith(actors[0]);

    // 右键未选中的已停止成员 Tab，一步弹出快捷菜单并可直接编辑。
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

    // 右键当前选中成员 Tab 仍保留停止/重启/移除快捷菜单。
    const devTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="dev"]')!;
    await act(async () => {
      devTab.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    });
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

    // 只读模式隐藏成员设置按钮且右键不弹菜单。
    await renderBar({
      actors,
      readOnly: true,
      messagesActive: true,
      activeMemberId: "dev",
      actorActions: { onEdit, onToggleEnabled, onRelaunch, onRemove },
    });
    expect(host.querySelector('[data-group-tab-member-settings="dev"]')).toBeNull();
  });

  it("renders ChetHead plush avatar for group Chet members instead of fallback initials badge", async () => {
    const chetActors: Actor[] = [
      {
        id: "chet-1",
        title: "我的 Chet",
        runtime: "claude",
        running: true,
        effective_working_state: "idle",
        avatar_badge: { text: "我", color: "slate" },
        chet: { id: "", name: "Chet", waiting: false },
      } as Actor,
      {
        id: "nn",
        title: "nn",
        runtime: "codex",
        running: false,
        avatar_badge: { text: "N", color: "amber" },
        chet: { id: "nn", name: "nn", waiting: false },
      } as Actor,
    ];
    await renderBar({ actors: chetActors, messagesActive: false, activeMemberId: "chet-1" });

    const myChetTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="chet-1"]')!;
    expect(myChetTab.querySelector('[data-avatar-chet="default"]')).not.toBeNull();
    expect(myChetTab.querySelector('[data-chet-head="idle"]')).not.toBeNull();
    expect(myChetTab.querySelector("[data-avatar-badge]")).toBeNull();

    const nnTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="nn"]')!;
    expect(nnTab.querySelector('[data-avatar-chet="nn"]')).not.toBeNull();
    expect(nnTab.querySelector('[data-chet-state="sleep"]')).not.toBeNull();
    expect(nnTab.querySelector("[data-avatar-badge]")).toBeNull();
  });

  it("supports inline rename via double-click and context menu, with Enter/Escape and readOnly guard", async () => {
    const onRename = vi.fn().mockResolvedValue(true);
    const actors: Actor[] = [
      {
        id: "chet-1",
        title: "我的 Chet",
        runtime: "claude",
        running: true,
        effective_working_state: "idle",
        chet: { id: "", name: "Chet", waiting: false },
      } as Actor,
      {
        id: "dev",
        title: "waterbang",
        runtime: "codex",
        running: true,
        effective_working_state: "idle",
      } as Actor,
    ];
    await renderBar({
      actors,
      messagesActive: false,
      activeMemberId: "chet-1",
      actorActions: { onRename },
    });

    // 1. 双击成员 Tab 原地进入内联输入框（保留头像，Enter 提交新名字）。
    const myChetTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="chet-1"]')!;
    await act(async () => {
      myChetTab.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    const input = host.querySelector<HTMLInputElement>(
      '[data-group-tab-member-rename-input="chet-1"]',
    )!;
    expect(input).not.toBeNull();
    expect(input.value).toBe("我的 Chet");
    expect(host.querySelector('[data-group-tab-renaming="true"] [data-chet-head]')).not.toBeNull();

    // 中文输入法组合态按 Enter 不提前提交。
    await act(async () => {
      input.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(onRename).not.toHaveBeenCalled();

    // 结束组合输入并修改值后按 Enter 提交。
    await act(async () => {
      input.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input, "  调度助手  ");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(onRename).toHaveBeenCalledTimes(1);
    expect(onRename).toHaveBeenCalledWith(actors[0], "调度助手");
    expect(host.querySelector('[data-group-tab-member-rename-input="chet-1"]')).toBeNull();

    // 2. 通过右键菜单点击「重命名」弹出内联输入框，按 Escape 取消不触发保存。
    const chetTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="chet-1"]')!;
    await act(async () => {
      chetTab.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    });
    const renameItem = document.body.querySelector<HTMLButtonElement>(
      '[role="menuitem"][data-menu-action="rename-actor"]',
    )!;
    expect(renameItem).not.toBeNull();
    await act(async () => {
      renameItem.click();
      await new Promise((resolve) => window.requestAnimationFrame(() => resolve(undefined)));
    });
    const input2 = host.querySelector<HTMLInputElement>(
      '[data-group-tab-member-rename-input="chet-1"]',
    )!;
    expect(input2).not.toBeNull();
    await act(async () => {
      input2.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(onRename).toHaveBeenCalledTimes(1);
    expect(host.querySelector('[data-group-tab-member-rename-input="chet-1"]')).toBeNull();

    // 3. 只读模式双击不进入编辑态。
    await renderBar({
      actors,
      readOnly: true,
      messagesActive: false,
      activeMemberId: "chet-1",
      actorActions: { onRename },
    });
    const readonlyTab = host.querySelector<HTMLButtonElement>('[data-group-tab-member="chet-1"]')!;
    await act(async () => {
      readonlyTab.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    expect(host.querySelector('[data-group-tab-member-rename-input="chet-1"]')).toBeNull();
  });
});
