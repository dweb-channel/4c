// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "./context";
import { PendingInbox } from "./PendingInbox";
import { createPendingReplyStore, PendingReplyStoreContext, replyKey } from "./store";
import type { Summary } from "./usePendingSummary";
import { useAttachmentPreviewStore } from "../../stores/useAttachmentPreviewStore";
import { useGroupStore } from "../../stores";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta, LedgerEvent } from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { group?: string }) =>
      options?.group ? `${key}:${options.group}` : key,
    i18n: { language: "en" },
  }),
}));
const mocks = vi.hoisted(() => ({ page: vi.fn(), statuses: vi.fn(), cancel: vi.fn() }));
vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  fetchPendingReplies: mocks.page,
}));
vi.mock("../../services/api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api")>()),
  fetchLedgerStatuses: mocks.statuses,
}));
vi.mock("../../services/api/context", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/context")>()),
  cancelReplyRequest: mocks.cancel,
}));

type RowState = "open" | "answered" | "withdrawn" | "unknown";

const request = (id: string, group: string): LedgerEvent => ({
  id,
  group_id: group,
  kind: "chat.message",
  by: "peer",
  ts: "2026-12-03T10:00:00Z",
  data: { to: ["user"], message_mode: "request_reply", text: `Question ${id}` },
});
const obligation = (replied: boolean, cancelled: boolean) => ({
  reply_requested: true,
  replied,
  cancelled,
  delivery_state: "",
});
const status = (state: RowState) => ({
  obligation_status: { user: obligation(state === "answered", state === "withdrawn") },
  ...(state === "unknown" ? {} : { user_request: { question: "none", requester: "available" } }),
});
const page = (rows: [string, RowState][], group: string, before: string | null = null) => ({
  ok: true,
  result: {
    events: rows.map(([id]) => request(id, group)),
    statuses: Object.fromEntries(rows.map(([id, state]) => [id, status(state)])),
    has_more: !!before,
    before,
    total: rows.length,
  },
});
const groups = (...ids: [string, string][]) =>
  ids.map(([group_id, title]) => ({ group_id, title }) as GroupMeta);

let host: HTMLDivElement;
let root: Root;
let pages: Record<string, unknown>;
const opened: [string, string][] = [];
const openedGroups: string[] = [];

async function render(
  orderedGroups: GroupMeta[],
  summaries: Record<string, Summary>,
  options: {
    archived?: string[];
    store?: ReturnType<typeof createPendingReplyStore>;
    refresh?: () => void;
  } = {},
) {
  await act(async () =>
    root.render(
      <PendingReplyStoreContext.Provider value={options.store ?? null}>
        <PendingSummaryContext.Provider
          value={{ summaries, refresh: options.refresh ?? (() => {}) }}
        >
          <PendingInbox
            orderedGroups={orderedGroups}
            archivedGroupIds={options.archived ?? []}
            isDark={false}
            groupLabelById={{}}
            onOpenSidebar={() => {}}
            onOpenGroup={(groupId) => openedGroups.push(groupId)}
            onOpenMessage={(groupId, eventId) => opened.push([groupId, eventId])}
          />
        </PendingSummaryContext.Provider>
      </PendingReplyStoreContext.Provider>,
    ),
  );
}

const cards = (group?: string) =>
  [
    ...host.querySelectorAll(
      group
        ? `[data-pending-inbox-group-item="${group}"][data-pending-inbox-card]`
        : "[data-pending-inbox-card]",
    ),
  ].map((node) => node.getAttribute("data-pending-inbox-card"));
const button = (scope: ParentNode, text: string) =>
  [...scope.querySelectorAll("button")].find((node) => node.textContent === text);

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.page.mockReset();
  mocks.statuses.mockReset();
  mocks.cancel.mockReset();
  pages = {};
  mocks.page.mockImplementation(async (groupId: string) => pages[groupId]);
  opened.length = 0;
  openedGroups.length = 0;
  useUIStore.setState({ showPendingPrompts: true, notice: null });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("lists open requests in one unified stream, working Groups first, and reads only Groups with a count", async () => {
  pages = {
    g_alpha: page(
      [
        ["a1", "open"],
        ["a2", "answered"],
        ["a3", "unknown"],
        ["a4", "withdrawn"],
      ],
      "g_alpha",
    ),
    g_delta: page([["d1", "open"]], "g_delta"),
    g_eps: page([["e1", "open"]], "g_eps"),
  };
  await render(
    groups(
      ["g_delta", "Delta"],
      ["g_alpha", "Alpha"],
      ["g_beta", "Beta"],
      ["g_gamma", "Gamma"],
      ["g_eps", "Epsilon"],
    ),
    {
      g_delta: { state: "fresh", pending: 1, revision: "d" },
      g_alpha: { state: "fresh", pending: 2, revision: "a" },
      g_beta: { state: "fresh", pending: 0, revision: "b" },
      g_gamma: { state: "unknown", pending: null },
      g_eps: { state: "stale", pending: 1, revision: "e" },
    },
    { archived: ["g_delta"], store: createPendingReplyStore() },
  );

  // 工作组待办按运行中在前、归档在后平铺到同一细线列表，已答复/撤回过滤掉。
  expect(cards()).toEqual(["a1", "a3", "e1", "d1"]);
  expect(cards("g_alpha")).toEqual(["a1", "a3"]);
  expect(mocks.page.mock.calls.map(([groupId]) => groupId).sort()).toEqual([
    "g_alpha",
    "g_delta",
    "g_eps",
  ]);
  const unknown = [...host.querySelectorAll("[data-pending-inbox-unknown]")];
  expect(unknown.map((node) => node.getAttribute("data-pending-inbox-unknown"))).toEqual([
    "g_gamma",
  ]);
  expect(unknown[0].textContent).toContain("pendingInboxGroupUnavailable");
  expect(host.textContent).not.toContain("Beta");

  // 默认收起，点击「回复」才展开行内回复与「在群聊中查看」。
  const card = host.querySelector('[data-pending-inbox-card="a1"]')!;
  expect(card.textContent).toContain("Question a1");
  expect(card.getAttribute("data-inbox-expanded")).toBe("false");

  const replyToggle = card.querySelector<HTMLButtonElement>('[data-needs-you-reply-toggle="a1"]')!;
  await act(async () => replyToggle.click());
  expect(card.getAttribute("data-inbox-expanded")).toBe("true");

  const openChatBtn = card.querySelector<HTMLButtonElement>('[data-needs-you-open-chat="a1"]')!;
  await act(async () => openChatBtn.click());
  expect(opened).toEqual([["g_alpha", "a1"]]);

  await act(async () => button(card, "Alpha")!.click());
  expect(openedGroups).toEqual(["g_alpha"]);
});

it("keeps a row expanded when it holds an unsent draft", async () => {
  const store = createPendingReplyStore();
  const key = replyKey("g_alpha", "a1");
  store.getState().setDraft(key, { selection: null, text: "Working on it" });
  pages = {
    g_alpha: page(
      [
        ["a1", "open"],
        ["a2", "open"],
      ],
      "g_alpha",
    ),
  };
  await render(
    groups(["g_alpha", "Alpha"]),
    { g_alpha: { state: "fresh", pending: 2, revision: "r1" } },
    { store },
  );

  expect(
    host.querySelector('[data-pending-inbox-card="a1"]')?.getAttribute("data-inbox-expanded"),
  ).toBe("true");
  expect(
    host.querySelector('[data-pending-inbox-card="a2"]')?.getAttribute("data-inbox-expanded"),
  ).toBe("false");
});

it("says once when an answer is confirmed, and hands focus on when the row leaves", async () => {
  const store = createPendingReplyStore();
  const list = groups(["g_alpha", "Alpha"]);
  pages = {
    g_alpha: page(
      [
        ["a1", "open"],
        ["a2", "open"],
      ],
      "g_alpha",
    ),
  };
  await render(list, { g_alpha: { state: "fresh", pending: 2, revision: "r1" } }, { store });
  const first = host.querySelector<HTMLElement>('[data-pending-inbox-card="a1"]')!;
  first.querySelector<HTMLButtonElement>("button")!.focus();
  expect(first.contains(document.activeElement)).toBe(true);

  const key = replyKey("g_alpha", "a1");
  await act(async () => {
    const attempt = store.getState().begin(key, { v: 1, text: "Yes" }, [], () => "client-1");
    store.getState().complete(key, attempt!.clientId);
  });
  expect(useUIStore.getState().notice?.message).toBe("pendingInboxAnswered:Alpha");

  pages = {
    g_alpha: page(
      [
        ["a1", "answered"],
        ["a2", "open"],
      ],
      "g_alpha",
    ),
  };
  await render(list, { g_alpha: { state: "fresh", pending: 1, revision: "r2" } }, { store });
  expect(cards()).toEqual(["a2"]);
  expect(document.activeElement).toBe(host.querySelector('[data-pending-inbox-card="a2"]'));

  await render(list, { g_alpha: { state: "fresh", pending: 0, revision: "r3" } }, { store });
  expect(cards()).toEqual([]);
  expect(document.activeElement).toBe(host.querySelector("h1"));
  expect(host.textContent).toContain("pendingInboxEmpty");
});

it("hands focus to the row after the one that left, also after rows above it left", async () => {
  const list = groups(["g_alpha", "Alpha"]);
  const rows = (closed: string[]): [string, RowState][] =>
    ["a1", "a2", "a3", "a4", "a5"].map((id) => [id, closed.includes(id) ? "answered" : "open"]);
  pages = { g_alpha: page(rows([]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 5, revision: "r1" } });
  const third = host.querySelector<HTMLElement>('[data-pending-inbox-card="a3"]')!;
  await act(async () => third.querySelector<HTMLButtonElement>("button")!.focus());

  pages = { g_alpha: page(rows(["a1"]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 4, revision: "r2" } });
  expect(third.contains(document.activeElement)).toBe(true);
  pages = { g_alpha: page(rows(["a1", "a3"]), "g_alpha") };
  await render(list, { g_alpha: { state: "fresh", pending: 3, revision: "r3" } });
  expect(cards()).toEqual(["a2", "a4", "a5"]);
  expect(document.activeElement).toBe(host.querySelector('[data-pending-inbox-card="a4"]'));
});

it("shows a failed read as read-only until a retry succeeds, and drops a refused Group's rows", async () => {
  const list = groups(["g_alpha", "Alpha"]);
  const summaries = (revision: string): Record<string, Summary> => ({
    g_alpha: { state: "fresh", pending: 1, revision },
  });
  pages = { g_alpha: page([["a1", "open"]], "g_alpha") };
  const store = createPendingReplyStore();
  await render(list, summaries("r1"), { store });
  const answerable = () =>
    !!host.querySelector('[data-pending-inbox-card="a1"] [data-pending-reply]');
  expect(answerable()).toBe(true);
  const key = replyKey("g_alpha", "a1");
  await act(async () => {
    const attempt = store.getState().begin(key, { v: 1, text: "Yes" }, [], () => "client-1");
    store.getState().fail(key, attempt!.clientId, "sendUncertain", true);
  });
  expect(answerable()).toBe(true);

  pages = { g_alpha: { ok: false, error: { code: "network_error" } } };
  await render(list, summaries("r2"), { store });
  expect(cards()).toEqual(["a1"]);
  expect(answerable()).toBe(false);
  expect(host.textContent).toContain("chat:pendingReply.loadFailed");

  let finish!: (value: unknown) => void;
  mocks.page.mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  await act(async () => button(host, "common:retry")!.click());
  expect(answerable()).toBe(false);
  await act(async () => finish(page([["a1", "open"]], "g_alpha")));
  expect(answerable()).toBe(true);

  pages = { g_alpha: { ok: false, error: { code: "permission_denied" } } };
  await render(list, summaries("r3"), { store });
  expect(cards()).toEqual([]);
  expect(host.textContent).toContain("pendingInboxGroupUnavailable");
  expect(button(host, "common:retry")).toBeUndefined();
});

it("shows one line when no Group's count is known, or when the daemon lacks the operation", async () => {
  const list = groups(["g_alpha", "Alpha"], ["g_beta", "Beta"]);
  await render(list, {
    g_alpha: { state: "fresh", pending: 0, revision: "a" },
    g_beta: { state: "stale", pending: 0, revision: "b" },
  });
  expect(
    [...host.querySelectorAll("[data-pending-inbox-unknown]")].map((node) =>
      node.getAttribute("data-pending-inbox-unknown"),
    ),
  ).toEqual(["g_beta"]);
  expect(host.textContent).not.toContain("pendingInboxEmpty");
  await render(list, {
    g_alpha: { state: "fresh", pending: 0, revision: "a" },
    g_beta: { state: "fresh", pending: 0, revision: "b" },
  });
  expect(host.querySelector("[data-pending-inbox-unknown]")).toBeNull();
  expect(host.textContent).toContain("pendingInboxEmpty");

  await render(list, {
    g_alpha: { state: "unknown", pending: null },
    g_beta: { state: "unknown", pending: null },
  });
  expect(host.textContent).toContain("pendingInboxUnavailable");
  expect(host.querySelector("[data-pending-inbox-unknown]")).toBeNull();
  await render(list, {
    g_alpha: { state: "unknown", pending: null, daemonUnsupported: true },
    g_beta: { state: "unknown", pending: null, daemonUnsupported: true },
  });
  expect(host.textContent).toContain("chat:pendingReply.daemonUnsupported");
  expect(mocks.page).not.toHaveBeenCalled();
});

it("opens a pasted picture from any Group's row in the list's own viewer", async () => {
  const original = { create: URL.createObjectURL, revoke: URL.revokeObjectURL };
  Object.assign(URL, {
    createObjectURL: (item: Blob) => `blob:${(item as File).name}`,
    revokeObjectURL: () => {},
  });
  const selected = useGroupStore.getState().selectedGroupId;
  useGroupStore.setState({ selectedGroupId: "g_alpha" });
  try {
    pages = { g_beta: page([["b1", "open"]], "g_beta") };
    await render(
      groups(["g_alpha", "Alpha"], ["g_beta", "Beta"]),
      {
        g_alpha: { state: "fresh", pending: 0, revision: "a" },
        g_beta: { state: "fresh", pending: 1, revision: "b" },
      },
      { store: createPendingReplyStore() },
    );
    await act(async () =>
      host.querySelector<HTMLButtonElement>('[data-needs-you-reply-toggle="b1"]')!.click(),
    );
    const box = host.querySelector('[data-pending-inbox-card="b1"] textarea')!;
    const shot = new File(["png"], "shot.png", { type: "image/png" });
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(paste, "clipboardData", {
      value: { items: [{ kind: "file", getAsFile: () => shot }], files: [] },
    });
    await act(async () => {
      box.dispatchEvent(paste);
    });
    await act(async () =>
      host
        .querySelector<HTMLButtonElement>(
          '[data-pending-inbox-card="b1"] button[aria-label="shot.png"]',
        )!
        .click(),
    );
    expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({ panelGroupId: "g_beta" });
    const dialog = document.body.querySelector('[role="dialog"]');
    expect(dialog?.getAttribute("aria-label")).toBe("documentPreviewDialog");
    expect(dialog?.querySelector('img[src="blob:shot.png"]')).not.toBeNull();
  } finally {
    Object.assign(URL, { createObjectURL: original.create, revokeObjectURL: original.revoke });
    useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
    useGroupStore.setState({ selectedGroupId: selected });
  }
});

it("supports one-click dismiss from a collapsed inbox row with loading lock, error recovery, and refresh", async () => {
  const store = createPendingReplyStore();
  const refresh = vi.fn();
  pages = { g_alpha: page([["a1", "open"]], "g_alpha") };
  await render(
    groups(["g_alpha", "Alpha"]),
    { g_alpha: { state: "fresh", pending: 1, revision: "r1" } },
    { store, refresh },
  );

  // 1. 失败回退：恢复可点击并显示错误提示
  mocks.cancel.mockResolvedValueOnce({
    ok: false,
    error: { code: "daemon_error", message: "try again later" },
  });
  const dismissBtn = () => host.querySelector<HTMLButtonElement>('[data-needs-you-dismiss="a1"]');
  expect(dismissBtn()).not.toBeNull();
  await act(async () => dismissBtn()!.click());
  expect(mocks.cancel).toHaveBeenCalledWith("g_alpha", "a1");
  expect(host.querySelector('[data-needs-you-dismiss-error="a1"]')?.textContent).toContain(
    "try again later",
  );
  expect(dismissBtn()?.disabled).toBe(false);
  expect(refresh).not.toHaveBeenCalled();

  // 2. 重试成功：进行中防连点，完成后标为 withdrawn 并触发刷新
  let resolveCancel!: (value: unknown) => void;
  mocks.cancel.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveCancel = resolve;
      }),
  );
  await act(async () => dismissBtn()!.click());
  expect(dismissBtn()?.disabled).toBe(true);
  await act(async () => dismissBtn()!.click());
  expect(mocks.cancel).toHaveBeenCalledTimes(2);

  pages = { g_alpha: page([["a1", "withdrawn"]], "g_alpha") };
  await act(async () => {
    resolveCancel({ ok: true, result: {} });
  });
  expect(store.getState().entries[replyKey("g_alpha", "a1")]?.closed).toBe("withdrawn");
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(cards()).toEqual([]);
});
