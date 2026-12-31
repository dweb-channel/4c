// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import {
  createPendingReplyStore,
  PendingReplyStoreContext,
} from "../../features/pendingReplies/store";
import {
  getDisplayedTaskView,
  useEndTaskViewOnGroupChange,
  useTaskViewStore,
} from "../../features/taskView/taskViewStore";
import { useGroupStore, useUIStore } from "../../stores";
import type { LedgerEvent } from "../../types";
import { GroupTasksSidePanel } from "./GroupTasksSidePanel";

const mockEntries = vi.hoisted(() => ({
  current: [] as Array<{
    id: string;
    title: string;
    status: string;
    assignee?: string;
    assigneeInherited?: boolean;
    waitingOn?: string;
  }>,
}));

const mockPendingEvents = vi.hoisted(() => ({ current: [] as LedgerEvent[] }));

const api = vi.hoisted(() => ({
  fetchTaskById: vi.fn(),
  moveCoordinationTask: vi.fn(),
  updateCoordinationTask: vi.fn(),
  sendMessage: vi.fn(),
}));
vi.mock("../../services/api/tasks", () => ({ fetchTaskById: api.fetchTaskById }));
vi.mock("../../services/api/context", () => ({
  moveCoordinationTask: api.moveCoordinationTask,
  updateCoordinationTask: api.updateCoordinationTask,
  sendMessage: api.sendMessage,
  cancelReplyRequest: vi.fn(),
}));
vi.mock("../../features/pendingReplies/usePendingPages", () => ({
  usePendingPages: (_groupId: string, enabled: boolean) => ({
    events: enabled ? mockPendingEvents.current : [],
    loaded: enabled,
    loading: false,
    error: false,
    hasMore: false,
    active: enabled,
    loadMore: vi.fn(),
    refresh: vi.fn(),
  }),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key}:${JSON.stringify(options)}` : key,
  }),
}));

vi.mock("../../hooks/chat/useGroupTaskIndex", () => ({
  useGroupTaskIndex: () => ({
    ready: true,
    entries: mockEntries.current,
    byId: new Map(mockEntries.current.map((e) => [e.id, e])),
  }),
}));

vi.mock("../../features/timers/useGroupTimers", () => ({
  useGroupTimers: () => ({ byGroup: {}, saveFailed: false, refresh: vi.fn(), setEnabled: vi.fn() }),
}));

describe("GroupTasksSidePanel", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    useGroupStore.setState({ selectedGroupId: "g1", actors: [{ id: "dev" } as never] });
    useUIStore.setState({
      webReadOnly: false,
      isSmallScreen: false,
      notice: null,
      chatSessions: {},
      activeTab: "chat",
    });
    api.fetchTaskById.mockReset().mockResolvedValue({
      ok: true,
      result: {
        task: {
          id: "T1",
          rev: 7,
          checklist: [
            { id: "a", text: "Built", status: "done" },
            { id: "b", text: "Restart and check", status: "pending" },
          ],
        },
      },
    });
    api.moveCoordinationTask.mockReset().mockResolvedValue({ ok: true, result: {} });
    api.updateCoordinationTask.mockReset().mockResolvedValue({ ok: true, result: {} });
    api.sendMessage.mockReset().mockResolvedValue({ ok: true, result: {} });
    useTaskViewStore.getState().close();
    mockEntries.current = [];
    mockPendingEvents.current = [];
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useTaskViewStore.getState().close();
  });

  it("lists active tasks only, opens task conversation on click, and returns to all messages on a second click", async () => {
    mockEntries.current = [
      { id: "T1", title: "Alpha task", status: "active" },
      { id: "T2", title: "Beta task", status: "active" },
      { id: "T3", title: "Done task", status: "done" },
    ];
    await act(async () =>
      root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} onOpenBoard={vi.fn()} />),
    );
    expect(host.querySelectorAll("[data-tasks-panel-item]").length).toBe(2);

    const t1 = host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T1"]')!;
    await act(async () => t1.click());
    expect(useTaskViewStore.getState().view).toEqual({
      groupId: "g1",
      taskId: "T1",
      title: "Alpha task",
    });
    expect(t1.getAttribute("aria-current")).toBe("page");

    // 再点一次选中的任务退回全部消息
    await act(async () => t1.click());
    expect(useTaskViewStore.getState().view).toBeNull();
    expect(t1.getAttribute("aria-current")).toBeNull();
  });

  it("keeps the task thread on the exact assignee tab and falls back to Messages for a removed actor", async () => {
    mockEntries.current = [
      { id: "T1", title: "Active", status: "active", assignee: "dev" },
      { id: "T2", title: "Past work", status: "active", assignee: "retired" },
      {
        id: "T3",
        title: "Transferred",
        status: "active",
        assignee: "dev",
        assigneeInherited: true,
      },
    ];
    // A display name that matches a former actor must not redirect the task.
    useGroupStore.setState({ actors: [{ id: "dev", title: "retired" } as never] });
    function Panel() {
      useEndTaskViewOnGroupChange("g1");
      return <GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />;
    }
    await act(async () => root.render(<Panel />));
    const open = async (id: string) =>
      act(async () =>
        host.querySelector<HTMLButtonElement>(`[data-tasks-panel-item="${id}"]`)!.click(),
      );
    await open("T1");
    expect(useUIStore.getState().chatSessions.g1.activeMemberId).toBe("dev");
    expect(getDisplayedTaskView("g1")?.taskId).toBe("T1");
    await open("T2");
    expect(useUIStore.getState().chatSessions.g1.activeMemberId).toBeNull();
    expect(getDisplayedTaskView("g1")?.taskId).toBe("T2");
    await open("T3");
    expect(useUIStore.getState().chatSessions.g1.activeMemberId).toBeNull();
    expect(getDisplayedTaskView("g1")?.taskId).toBe("T3");
    await act(async () => useUIStore.getState().selectGroupMemberChat("g1", "dev"));
    expect(useTaskViewStore.getState().view).toBeNull();
  });

  it("shows a local filter input when there are many active tasks", async () => {
    mockEntries.current = Array.from({ length: 8 }, (_, idx) => ({
      id: `T${idx + 1}`,
      title: idx === 5 ? "Special Search Target" : `Active item ${idx + 1}`,
      status: "active",
    }));
    await act(async () => root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />));
    const filter = host.querySelector<HTMLInputElement>("[data-tasks-panel-filter]");
    expect(filter).not.toBeNull();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(
        filter,
        "special",
      );
      filter!.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(host.querySelectorAll("[data-tasks-panel-item]").length).toBe(1);
    expect(host.querySelector('[data-tasks-panel-item="T6"]')).not.toBeNull();
  });

  it("shows what is left of the open task, and lets it be finished and undone in place", async () => {
    mockEntries.current = [{ id: "T1", title: "Alpha task", status: "active" }];
    await act(async () => root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />));
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T1"]')!.click(),
    );
    const actions = host.querySelector('[data-task-quick-actions="T1"]')!;
    expect(actions.textContent).toContain("Restart and check");
    expect(actions.textContent).not.toContain("Built");

    const done = [...actions.querySelectorAll("button")].find(
      (button) => button.textContent === "tasksPanel.markDone",
    )!;
    await act(async () => done.click());
    expect(api.moveCoordinationTask).toHaveBeenLastCalledWith("g1", "T1", "done", 7);
    await act(async () => useUIStore.getState().notice!.onAction!());
    expect(api.moveCoordinationTask).toHaveBeenLastCalledWith("g1", "T1", "active", 7);
  });

  it("opens a task in place on a phone, and its conversation only on reply", async () => {
    useUIStore.setState({ isSmallScreen: true });
    mockEntries.current = [{ id: "T1", title: "Alpha task", status: "active", assignee: "dev" }];
    const onReplyTask = vi.fn();
    await act(async () =>
      root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} onReplyTask={onReplyTask} />),
    );
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T1"]')!.click(),
    );
    expect(useTaskViewStore.getState().view).toBeNull();
    const reply = [...host.querySelectorAll("button")].find(
      (button) => button.textContent === "tasksPanel.reply",
    )!;
    await act(async () => reply.click());
    expect(useTaskViewStore.getState().view?.taskId).toBe("T1");
    expect(onReplyTask).toHaveBeenCalledWith("dev");
    expect(useUIStore.getState().chatSessions.g1.activeMemberId).toBe("dev");
  });

  it("clears waiting_on when dropping a waiting-for-user task and restores it on undo", async () => {
    mockEntries.current = [
      { id: "T1", title: "Wait task", status: "active", assignee: "dev", waitingOn: "user" },
    ];
    api.fetchTaskById.mockResolvedValue({
      ok: true,
      result: { task: { id: "T1", rev: 9, waiting_on: "user", checklist: [] } },
    });
    await act(async () => root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />));
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T1"]')!.click(),
    );
    const drop = [...host.querySelectorAll("button")].find(
      (button) => button.textContent === "tasksPanel.dropTask",
    )!;
    await act(async () => drop.click());
    expect(api.updateCoordinationTask).toHaveBeenLastCalledWith(
      "g1",
      "T1",
      { status: "archived", waiting_on: "none" },
      9,
    );
    await act(async () => useUIStore.getState().notice!.onAction!());
    expect(api.updateCoordinationTask).toHaveBeenLastCalledWith(
      "g1",
      "T1",
      { status: "active", waiting_on: "user" },
      9,
    );
  });

  it("lets the user approve a waiting-for-user task inline and clears waiting_on after sending", async () => {
    mockEntries.current = [
      { id: "T1", title: "Wait task", status: "active", assignee: "dev", waitingOn: "user" },
    ];
    api.fetchTaskById.mockResolvedValue({
      ok: true,
      result: { task: { id: "T1", rev: 11, waiting_on: "user", checklist: [] } },
    });
    await act(async () => root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />));
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T1"]')!.click(),
    );
    const approve = [...host.querySelectorAll("button")].find(
      (button) => button.textContent === "tasksPanel.approve",
    )!;
    await act(async () => approve.click());
    const input = host.querySelector<HTMLInputElement>('[data-task-quick-approve="T1"] input')!;
    expect(input.value).toBe("tasksPanel.approveDefault");
    await act(async () => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(api.sendMessage).toHaveBeenCalledWith(
      "g1",
      "tasksPanel.approveDefault",
      ["dev"],
      undefined,
      "send",
      expect.any(String),
      [{ kind: "task_ref", task_id: "T1" }],
    );
    expect(api.updateCoordinationTask).toHaveBeenLastCalledWith(
      "g1",
      "T1",
      { waiting_on: "none" },
      11,
    );
  });

  it("embeds the linked open pending-reply question inside the expanded task", async () => {
    const store = createPendingReplyStore();
    mockEntries.current = [
      { id: "T9", title: "Choice task", status: "active", assignee: "dev", waitingOn: "user" },
    ];
    mockPendingEvents.current = [
      {
        id: "ev-q9",
        kind: "chat.message",
        by: "dev",
        ts: "2026-12-26T17:00:00Z",
        group_id: "g1",
        data: {
          text: "Pick an option",
          to: ["user"],
          message_mode: "request_reply",
          refs: [{ kind: "task_ref", task_id: "T9" }],
          question: {
            v: 1,
            prompt: "Ship option A or B?",
            options: [
              { id: "A", label: "Option A" },
              { id: "B", label: "Option B" },
            ],
          },
        },
        _user_request: { requester: "available", question: "valid" },
        _obligation_status: { user: { reply_requested: true, replied: false, cancelled: false } },
      } as unknown as LedgerEvent,
    ];
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingSummaryContext.Provider
            value={{ summaries: { g1: { state: "fresh", pending: 1 } }, refresh: vi.fn() }}
          >
            <GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />
          </PendingSummaryContext.Provider>
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-tasks-panel-item="T9"]')!.click(),
    );
    const linked = host.querySelector('[data-task-linked-pending="ev-q9"]');
    expect(linked).not.toBeNull();
    expect(linked!.textContent).toContain("Ship option A or B?");
    expect(linked!.textContent).toContain("Option A");
    expect(linked!.textContent).toContain("Option B");
  });

  it("shows completed and archived tasks in a collapsible history section and opens conversation or details", async () => {
    mockEntries.current = [
      { id: "T1", title: "Active task", status: "active", assignee: "dev" },
      { id: "T2", title: "Finished quota task", status: "done", assignee: "dev" },
      { id: "T3", title: "Archived old task", status: "archived" },
    ];
    const onOpenTask = vi.fn();
    await act(async () =>
      root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} onOpenTask={onOpenTask} />),
    );

    // 默认折叠，不挤占活跃任务区域
    const toggle = host.querySelector<HTMLButtonElement>("[data-tasks-panel-history-toggle]")!;
    expect(toggle).not.toBeNull();
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelectorAll("[data-tasks-panel-history-item]").length).toBe(0);

    // 展开后展示已完成与已归档的历史任务
    await act(async () => toggle.click());
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(host.querySelectorAll("[data-tasks-panel-history-item]").length).toBe(2);

    const t2 = host.querySelector<HTMLButtonElement>('[data-tasks-panel-history-item="T2"]')!;
    await act(async () => t2.click());
    expect(useTaskViewStore.getState().view).toEqual({
      groupId: "g1",
      memberId: "dev",
      taskId: "T2",
      title: "Finished quota task",
    });

    // 再次点击退出任务对话
    await act(async () => t2.click());
    expect(useTaskViewStore.getState().view).toBeNull();

    // 点击详情打开任务板对应任务
    const detailsBtn = host.querySelector<HTMLButtonElement>(
      '[data-tasks-panel-history-details="T2"]',
    )!;
    await act(async () => detailsBtn.click());
    expect(onOpenTask).toHaveBeenCalledWith("T2");
  });

  it("shows planned tasks alongside active tasks with explicit status badges and supports starting a planned task", async () => {
    mockEntries.current = [
      { id: "T1", title: "Planned work", status: "planned", assignee: "dev" },
      { id: "T2", title: "Running work", status: "active", assignee: "dev" },
      { id: "T3", title: "Waiting planned work", status: "planned", waitingOn: "user" },
    ];
    api.fetchTaskById.mockResolvedValue({
      ok: true,
      result: { task: { id: "T1", rev: 4, status: "planned", checklist: [] } },
    });
    await act(async () => root.render(<GroupTasksSidePanel groupId="g1" onClose={vi.fn()} />));

    const items = [...host.querySelectorAll<HTMLButtonElement>("[data-tasks-panel-item]")];
    // 排序：待用户处理 -> 进行中 -> 计划中
    expect(items.map((el) => el.dataset.tasksPanelItem)).toEqual(["T3", "T2", "T1"]);
    expect(items[0].querySelector('[data-task-status="planned"]')?.textContent).toBe(
      "tasksPanel.statusPlanned",
    );
    expect(items[1].querySelector('[data-task-status="active"]')?.textContent).toBe(
      "tasksPanel.statusActive",
    );
    expect(items[2].querySelector('[data-task-status="planned"]')?.textContent).toBe(
      "tasksPanel.statusPlanned",
    );

    // 展开 planned 任务时提供「开始」操作，撤销时恢复为 planned
    await act(async () => items[2].click());
    const actions = host.querySelector('[data-task-quick-actions="T1"]')!;
    const startBtn = [...actions.querySelectorAll("button")].find(
      (button) => button.textContent === "tasksPanel.startTask",
    )!;
    expect(startBtn).toBeDefined();
    expect(
      [...actions.querySelectorAll("button")].find(
        (button) => button.textContent === "tasksPanel.setAside",
      ),
    ).toBeUndefined();

    await act(async () => startBtn.click());
    expect(api.moveCoordinationTask).toHaveBeenLastCalledWith("g1", "T1", "active", 4);
    await act(async () => useUIStore.getState().notice!.onAction!());
    expect(api.moveCoordinationTask).toHaveBeenLastCalledWith("g1", "T1", "planned", 4);
  });
});
