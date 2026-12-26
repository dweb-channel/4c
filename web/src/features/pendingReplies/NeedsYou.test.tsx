// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { GroupMeta } from "../../types";
import { PendingSummaryContext } from "./context";
import { aggregatePendingIndicator, pendingIndicator } from "./indicator";
import { PendingInbox } from "./PendingInbox";
import { usePendingSummary } from "./usePendingSummary";
import { useUIStore } from "../../stores/useUIStore";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));

const mocks = vi.hoisted(() => ({
  replySummary: vi.fn(),
  needsYou: vi.fn(),
  sendControl: vi.fn(),
  fetchControlState: vi.fn(),
}));

vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  fetchPendingReplySummary: mocks.replySummary,
}));
vi.mock("../../services/api/companion", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/companion")>()),
  fetchNeedsYouSummary: mocks.needsYou,
}));
vi.mock("../../services/api/headlessControl", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/headlessControl")>()),
  sendHeadlessControl: mocks.sendControl,
  fetchHeadlessControlState: mocks.fetchControlState,
}));

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.replySummary.mockReset();
  mocks.needsYou.mockReset();
  mocks.sendControl.mockReset();
  mocks.fetchControlState.mockReset();
  useUIStore.setState({ showPendingPrompts: true, notice: null });
});

afterEach(() => vi.useRealTimers());

it("counts approvals and errors in badges without counting done_unread, and falls back on 404", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  let latest: ReturnType<typeof usePendingSummary> | undefined;
  function Harness() {
    latest = usePendingSummary(true, ["g1", "g2"]);
    return null;
  }

  mocks.replySummary.mockResolvedValueOnce({
    ok: true,
    result: {
      groups: [
        { group_id: "g1", state: "fresh", pending: 1, revision: "r1" },
        { group_id: "g2", state: "fresh", pending: 0, revision: "r2" },
      ],
    },
  });
  mocks.needsYou.mockResolvedValueOnce({
    ok: true,
    result: {
      host_id: "h1",
      generated_at: "2026-12-25T10:00:00Z",
      total_count: 3,
      items: [
        {
          host_id: "h1",
          group_id: "g1",
          actor_id: "claude-1",
          kind: "waiting_approval",
          since: "2026-12-25T09:59:00Z",
          summary: "Run cargo test",
          action_payload: { generation: "gen-1", request_id: "req-1" },
        },
        {
          host_id: "h1",
          group_id: "g2",
          actor_id: "codex-1",
          kind: "done_unread",
          since: "2026-12-25T09:58:00Z",
          summary: "Task done",
          action_payload: { event_id: "e-done", unread_count: 2 },
          resolution_event_id: "e-done",
        },
      ],
      groups: [],
    },
  });

  try {
    await act(async () => root.render(<Harness />));
    // g1: 1 waiting_reply + 1 waiting_approval = 2；g2: 仅 done_unread，角标为 null。
    expect(pendingIndicator(latest!.summaries.g1)?.count).toBe(2);
    expect(pendingIndicator(latest!.summaries.g2)).toBeNull();
    expect(aggregatePendingIndicator(latest!.summaries, ["g1", "g2"])?.count).toBe(2);

    // /api/v1/needs-you 单次网络抖动失败时保留 stale 列表，不把 urgentExtra 清零。
    mocks.replySummary.mockResolvedValueOnce({
      ok: true,
      result: {
        groups: [
          { group_id: "g1", state: "fresh", pending: 1, revision: "r2" },
          { group_id: "g2", state: "fresh", pending: 0, revision: "r2" },
        ],
      },
    });
    mocks.needsYou.mockResolvedValueOnce({
      ok: false,
      error: { code: "internal_error", message: "boom", httpStatus: 500 },
    });
    await act(async () => latest!.refresh());
    expect(latest!.needsYou.status).toBe("stale");
    expect(pendingIndicator(latest!.summaries.g1)?.count).toBe(2);

    // 旧 daemon 返回 404 时优雅回退并停止后续重复请求 /api/v1/needs-you。
    mocks.replySummary.mockResolvedValue({
      ok: true,
      result: {
        groups: [
          { group_id: "g1", state: "fresh", pending: 1, revision: "r3" },
          { group_id: "g2", state: "fresh", pending: 0, revision: "r4" },
        ],
      },
    });
    mocks.needsYou.mockResolvedValueOnce({
      ok: false,
      error: { code: "not_found", message: "not found", httpStatus: 404 },
    });
    await act(async () => latest!.refresh());
    expect(latest!.needsYou.status).toBe("unsupported");
    expect(pendingIndicator(latest!.summaries.g1)?.count).toBe(1);

    await act(async () => latest!.refresh());
    expect(mocks.needsYou).toHaveBeenCalledTimes(3);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("approves inline with idempotency_key, navigates on member error, and keeps done_unread collapsed", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const openedActors: [string, string][] = [];
  const openedMessages: [string, string][] = [];
  const refresh = vi.fn();
  mocks.sendControl.mockResolvedValueOnce({ ok: true, result: { responded: true } });

  const orderedGroups = [{ group_id: "g1", title: "Alpha" }] as GroupMeta[];
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider
          value={{
            summaries: { g1: { state: "fresh", pending: 0, urgentExtra: 2, revision: "r1" } },
            needsYou: {
              status: "fresh",
              items: [
                {
                  host_id: "h1",
                  group_id: "g1",
                  actor_id: "claude-1",
                  kind: "waiting_approval",
                  since: "2026-12-25T10:00:00Z",
                  summary: "Edit Cargo.toml",
                  action_payload: { generation: "gen-9", request_id: "perm-42" },
                },
                {
                  host_id: "h1",
                  group_id: "g1",
                  actor_id: "dev",
                  kind: "member_error",
                  since: "2026-12-25T09:55:00Z",
                  summary: "Process exited unexpectedly",
                  action_payload: { state: "error" },
                },
                {
                  host_id: "h1",
                  group_id: "g1",
                  actor_id: "design",
                  kind: "done_unread",
                  since: "2026-12-25T09:50:00Z",
                  summary: "UI polish finished",
                  action_payload: { event_id: "ev-done", unread_count: 1 },
                  resolution_event_id: "ev-done",
                },
              ],
            },
            refresh,
          }}
        >
          <PendingInbox
            orderedGroups={orderedGroups}
            archivedGroupIds={[]}
            isDark={false}
            groupLabelById={{ g1: "Alpha" }}
            onOpenSidebar={() => {}}
            onOpenGroup={() => {}}
            onOpenActor={(groupId, actorId) => openedActors.push([groupId, actorId])}
            onOpenMessage={(groupId, eventId) => openedMessages.push([groupId, eventId])}
          />
        </PendingSummaryContext.Provider>,
      ),
    );

    // 一键允许审批并携带幂等键，同时页头总数立刻同步扣除（2 -> 1）。
    expect(host.querySelector("h1")?.parentElement?.textContent).toContain("2");
    const allowBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "needsYou.allow",
    )!;
    await act(async () => allowBtn.click());
    expect(mocks.sendControl).toHaveBeenCalledWith(
      "g1",
      "claude-1",
      "gen-9",
      { action: "permission", request_id: "perm-42", allow: true },
      { idempotencyKey: "needs-you:g1:claude-1:perm-42:allow" },
    );
    expect(host.querySelector("h1")?.parentElement?.textContent).toContain("1");
    expect(refresh).toHaveBeenCalledTimes(1);

    // 点击成员异常行直接跳转到对应成员。
    const errorBtn = host.querySelector<HTMLButtonElement>("[data-needs-you-error] button")!;
    await act(async () => errorBtn.click());
    expect(openedActors).toEqual([["g1", "dev"]]);

    // done_unread 默认折叠，展开后点击跳到消息。
    const doneToggle = host.querySelector<HTMLButtonElement>(
      '[data-needs-you-section="done-unread"] button[aria-expanded]',
    )!;
    expect(doneToggle.getAttribute("aria-expanded")).toBe("false");
    await act(async () => doneToggle.click());
    expect(doneToggle.getAttribute("aria-expanded")).toBe("true");
    const doneRowBtn = host.querySelector<HTMLButtonElement>("[data-needs-you-done-item] button")!;
    await act(async () => doneRowBtn.click());
    expect(openedMessages).toEqual([["g1", "ev-done"]]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
