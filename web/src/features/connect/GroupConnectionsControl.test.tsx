// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { GroupConnectionsControl } from "./GroupConnectionsControl";
import { sharedAction } from "../sharedGroups/sharedGroupApi";
import zhLayout from "../../i18n/locales/zh/layout.json";
import { useComposerStore } from "../../stores/useComposerStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { useModalStore } from "../../stores/useModalStore";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta } from "../../types";

const mocks = vi.hoisted(() => ({
  request: vi.fn(),
  invalidate: vi.fn(),
  t: vi.fn((key: string) => key),
  existing: vi.fn(),
}));
vi.mock("../../services/api/base", () => ({
  apiJson: mocks.request,
  invalidateGroupsRead: mocks.invalidate,
}));
vi.mock("../../utils/copy", () => ({ copyTextToClipboard: vi.fn(async () => true) }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: mocks.t, i18n: { language: "ja", resolvedLanguage: "ja" } }),
}));
const groups = [
  { group_id: "a", title: "Local A" },
  { group_id: "b", title: "Local B" },
] as GroupMeta[];
const status = {
  status: "ready",
  error_code: null,
  error_message: null,
  checked_at: new Date().toISOString(),
  links: [],
  expires_at: new Date(Date.now() + 120000).toISOString(),
  account_id: "member",
  account_origin: "https://account.test",
};
let root: ReturnType<typeof createRoot>, host: HTMLDivElement;
const buttons = () => [...document.querySelectorAll("button")];
const button = (key: string) =>
  buttons().find((b) => b.textContent === key || b.getAttribute("aria-label") === key)!;
const openConnections = (groupId = "a") =>
  act(async () => useModalStore.getState().setGroupConnections(groupId));
const groupSelect = () => document.querySelector<HTMLButtonElement>("[data-connect-group-select]")!;
/** The Group list is the shared dropdown now: open the menu, then pick the option. */
async function chooseGroup(groupId: string) {
  await act(async () => groupSelect().click());
  await act(async () =>
    document.querySelector<HTMLElement>(`[role="option"][data-value="${groupId}"]`)!.click(),
  );
}
async function render(enabled = true, groupId = "a") {
  await act(async () =>
    root.render(
      <GroupConnectionsControl
        enabled={enabled}
        groupId={groupId}
        groups={groups}
        onOpenAccount={() => {}}
        onOpenExistingSessions={mocks.existing}
      />,
    ),
  );
}
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  window.history.replaceState(null, "", "/");
  useModalStore.setState({ groupConnectionsId: null });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  mocks.request.mockReset().mockResolvedValue({ ok: true, result: status });
  mocks.invalidate.mockReset();
  mocks.t.mockReset();
  mocks.existing.mockReset();
  vi.spyOn(window, "open").mockReturnValue(null);
  vi.stubGlobal(
    "confirm",
    vi.fn(() => true),
  );
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("offers a single-use one-day invitation and explains shared history", async () => {
  await render();
  await openConnections();
  mocks.request.mockImplementation(async (path: string) => ({
    ok: true,
    result: path.includes("?")
      ? { groups: [{ group_id: "a", shared: true, owner: true }] }
      : { keys: [] },
  }));
  await act(async () => button("shared.tab").click());
  expect(document.body.textContent).toContain("shared.inviteHint");
  await act(async () => button("shared.createKey").click());
  const sent = mocks.request.mock.calls.flatMap(([, options]) =>
    options?.body ? [JSON.parse(options.body)] : [],
  );
  expect(sent).toContainEqual({
    action: "invite",
    group_id: "a",
    expires_in_seconds: 86400,
    max_uses: 1,
  });
});

it("uses legacy unlimited only after an explicit rejection of zero", async () => {
  const body = { group_id: "a", expires_in_seconds: 0, max_uses: 0 };
  const success = { ok: true, result: { key_id: "test" } };
  const invalid = {
    ok: false,
    error: { code: "invalid_args", message: "max_uses must be a positive integer" },
  };
  mocks.request.mockResolvedValueOnce(invalid).mockResolvedValueOnce(success);
  expect(await sharedAction("invite", body)).toEqual(success);
  expect(mocks.request.mock.calls.map(([, init]) => JSON.parse(init.body))).toEqual([
    { action: "invite", ...body },
    { action: "invite", ...body, max_uses: null },
  ]);
  mocks.request.mockClear();
  const timeout = { ok: false, error: { code: "network_error", message: "timeout" } };
  for (const response of [
    success,
    timeout,
    { ...invalid, error: { ...invalid.error, message: "bad expiry" } },
  ]) {
    mocks.request.mockResolvedValueOnce(response);
    expect(await sharedAction("invite", body)).toEqual(response);
    expect(mocks.request).toHaveBeenCalledTimes(1);
    mocks.request.mockClear();
  }
  mocks.request.mockResolvedValueOnce(invalid);
  expect(await sharedAction("invite", { ...body, max_uses: 5 })).toEqual(invalid);
  expect(mocks.request).toHaveBeenCalledTimes(1);
});

it.each(["a", "b"])(
  "applies a read-only status only to the matching open Group (%s)",
  async (groupId) => {
    const previous = useGroupStore.getState().groupDoc;
    const shared = { handle: "bob", read_only: false, people: [] };
    useGroupStore.getState().setGroupDoc({ group_id: groupId, shared_group: shared });
    try {
      await render();
      await openConnections();
      mocks.request.mockResolvedValue({
        ok: true,
        result: {
          groups: [
            { group_id: "a", shared: true, handle: "bob", read_only: true, dissolved: true },
          ],
        },
      });
      await act(async () => button("shared.tab").click());
      expect(document.body.textContent).toContain("shared.dissolved");
      expect(button("shared.stopSharing")).toBeUndefined();
      expect(button("shared.leave")).toBeUndefined();
      expect(useGroupStore.getState().groupDoc?.shared_group?.read_only).toBe(groupId === "a");
    } finally {
      useGroupStore.getState().setGroupDoc(previous);
    }
  },
);

const ownerStatus = {
  group_id: "a",
  shared: true,
  owner: true,
  handle: "alice",
  members: [{ handle: "bob", name: "Bob", owner: false, removed: false }],
};

async function openShared(owner = true) {
  await render();
  await openConnections();
  mocks.request.mockImplementation(async (path: string) => ({
    ok: true,
    result: path.includes("?") ? { groups: [{ ...ownerStatus, owner }] } : { keys: [] },
  }));
  await act(async () => button("shared.tab").click());
  mocks.request.mockClear();
}

it("confirms stopping in Chinese, keeps the local Group and never restores stale invitations", async () => {
  const previous = useGroupStore.getState();
  const composer = useComposerStore.getState();
  const refreshGroups = vi.fn(async () => {});
  const loadGroup = vi.fn(async () => {});
  const local = { group_id: "a", title: "Local A", active_scope_key: "project" };
  useGroupStore.setState({
    selectedGroupId: "a",
    groupDoc: {
      ...local,
      shared_group: { handle: "alice", read_only: false, people: ownerStatus.members },
    },
    refreshGroups,
    loadGroup,
  });
  useComposerStore.setState({ activeGroupId: "a", destGroupId: "a", toText: "user:bob" });
  const confirm = vi.mocked(window.confirm).mockReturnValueOnce(false);
  mocks.t.mockImplementation((key) => {
    if (key === "shared.stopSharing") return zhLayout.shared.stopSharing;
    if (key === "shared.stopSharingConfirm") return zhLayout.shared.stopSharingConfirm;
    return key;
  });
  try {
    await openShared();
    mocks.request.mockResolvedValueOnce({ ok: true, result: { key: "old-invite" } });
    await act(async () => button("shared.createKey").click());
    expect(document.querySelector<HTMLTextAreaElement>("textarea[readonly]")?.value).toBe(
      "old-invite",
    );
    mocks.request.mockClear();
    await act(async () => button("停止共享").click());
    expect(confirm).toHaveBeenCalledWith(zhLayout.shared.stopSharingConfirm);
    expect(zhLayout.shared.stopSharingConfirm).toContain("旧邀请密钥全部失效");
    expect(mocks.request).not.toHaveBeenCalled();
    mocks.request.mockResolvedValueOnce({ ok: true, result: { group_id: "a", shared: false } });
    await act(async () => button("停止共享").click());
    expect(mocks.request).toHaveBeenCalledOnce();
    expect(JSON.parse(mocks.request.mock.calls[0][1].body)).toEqual({
      action: "stop_sharing",
      group_id: "a",
    });
    expect(mocks.invalidate).toHaveBeenCalledOnce();
    expect(refreshGroups).toHaveBeenCalledOnce();
    expect(loadGroup).toHaveBeenCalledWith("a");
    expect(useGroupStore.getState().groupDoc).toEqual(local);
    expect(useComposerStore.getState().toText).toBe("");
    expect(document.body.textContent).not.toContain("user:bob");
    expect(document.querySelector<HTMLTextAreaElement>("textarea[readonly]")).toBeNull();
    await act(async () => button("shared.share").click());
    expect(button("shared.createKey")).toBeDefined();
    expect(document.querySelector<HTMLTextAreaElement>("textarea[readonly]")).toBeNull();
    expect(document.body.textContent).not.toContain("shared.copied");
  } finally {
    useGroupStore.setState(previous, true);
    useComposerStore.setState(composer, true);
  }
});

it.each([
  [
    { ok: false, error: { code: "forbidden", message: "Unknown shared Group action" } },
    "shared.stopUnsupported",
  ],
  [
    { ok: false, error: { code: "unknown_op", message: "unknown operation" } },
    "shared.stopUnsupported",
  ],
  [{ ok: true, result: { group_id: "b", shared: false } }, "shared.stopUnconfirmed"],
  [{ ok: false, error: { code: "NETWORK_ERROR", message: "timeout" } }, "timeout"],
] as const)(
  "never falls back to dissolve after an unsuccessful stop (%o)",
  async (response, error) => {
    await openShared();
    mocks.request.mockResolvedValueOnce(response);
    await act(async () => button("shared.stopSharing").click());
    expect(mocks.request).toHaveBeenCalledOnce();
    expect(JSON.parse(mocks.request.mock.calls[0][1].body).action).toBe("stop_sharing");
    expect(document.querySelector('[role="alert"]')?.textContent).toBe(error);
    expect(button("shared.stopSharing").disabled).toBe(false);
    expect(button("shared.share")).toBeUndefined();
    expect(mocks.invalidate).not.toHaveBeenCalled();
  },
);

it("only offers leave to non-owners", async () => {
  await openShared(false);
  expect(button("shared.stopSharing")).toBeUndefined();
  const confirm = window.confirm;
  await act(async () => button("shared.leave").click());
  expect(confirm).toHaveBeenCalledWith("shared.leaveConfirm");
  expect(JSON.parse(mocks.request.mock.calls[0][1].body)).toEqual({
    action: "leave",
    group_id: "a",
  });
});

it("ignores an earlier poll after stopping and leaves a different open Group alone", async () => {
  const previous = useGroupStore.getState();
  const loadGroup = vi.fn(async () => {});
  const other = { group_id: "b", shared_group: { handle: "bob", read_only: false, people: [] } };
  useGroupStore.setState({
    selectedGroupId: "b",
    groupDoc: other,
    refreshGroups: vi.fn(async () => {}),
    loadGroup,
  });
  vi.useFakeTimers();
  try {
    await openShared();
    let finishPoll!: (result: unknown) => void;
    mocks.request.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finishPoll = resolve;
        }),
    );
    await act(async () => vi.advanceTimersByTimeAsync(5000));
    mocks.request.mockResolvedValueOnce({ ok: true, result: { group_id: "a", shared: false } });
    await act(async () => button("shared.stopSharing").click());
    await act(async () => finishPoll({ ok: true, result: { groups: [ownerStatus] } }));
    expect(button("shared.share")).toBeDefined();
    expect(button("shared.stopSharing")).toBeUndefined();
    expect(document.body.textContent).not.toContain("user:bob");
    expect(useGroupStore.getState().groupDoc).toBe(other);
    expect(loadGroup).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
    useGroupStore.setState(previous, true);
  }
});

it("does not silently redirect an unsent draft to the local default audience", async () => {
  const previous = useGroupStore.getState();
  const composer = useComposerStore.getState();
  useGroupStore.setState({ refreshGroups: vi.fn(async () => {}) });
  useComposerStore.setState({
    activeGroupId: "a",
    destGroupId: "a",
    toText: "user:bob",
    composerText: "private draft",
  });
  try {
    await openShared();
    mocks.request.mockResolvedValueOnce({ ok: true, result: { group_id: "a", shared: false } });
    await act(async () => button("shared.stopSharing").click());
    expect(useComposerStore.getState()).toMatchObject({
      composerText: "private draft",
      toText: "user:bob",
    });
  } finally {
    useGroupStore.setState(previous, true);
    useComposerStore.setState(composer, true);
  }
});

it("uses the explicitly selected Group for an incoming invitation and leaves approval to the account website", async () => {
  const invitation = "11111111-1111-4111-8111-111111111111";
  window.history.replaceState(null, "", `/?connect_invite=${invitation}`);
  await render();
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
  await chooseGroup("b");
  const url = "https://account.test/connect/select?ticket=fixture";
  mocks.request.mockResolvedValueOnce({ ok: true, result: { url } });
  await act(async () => button("groupConnections.accept").click());
  const call = mocks.request.mock.calls.find(([, options]) => options.method === "POST")!;
  expect(JSON.parse(call[1].body)).toEqual({ group_id: "b", invitation });
  expect([...document.querySelectorAll("a")].some((a) => a.href === `${url}&lang=ja`)).toBe(true);
  expect(mocks.request.mock.calls.filter(([, options]) => options.method === "POST")).toHaveLength(
    1,
  );
  await act(async () => button("Close").click());
  expect(window.location.search).not.toContain("connect_invite");
  mocks.request.mockResolvedValue({ ok: true, result: status });
  await openConnections();
  expect(groupSelect()).toBeNull();
  expect(document.querySelector("h2")?.textContent).toContain("Local A");
  expect(button("groupConnections.invite")).toBeDefined();
});

it("discards a late Group response and stops accepting selection results after permission loss", async () => {
  let resolve: (value: unknown) => void = () => {};
  mocks.request.mockImplementationOnce(
    () =>
      new Promise((r) => {
        resolve = r;
      }),
  );
  await render();
  await openConnections();
  await openConnections("b");
  await act(async () =>
    resolve({ ok: true, result: { ...status, account_origin: "https://wrong.test" } }),
  );
  expect(
    [...document.querySelectorAll("a")].some((a) => a.href.startsWith("https://wrong.test")),
  ).toBe(false);
  await render(false);
  expect(document.querySelector('[role="dialog"]')).toBeNull();
});

it("clears sharing errors only after a successful fresh confirmation", async () => {
  mocks.request.mockResolvedValue({
    ok: true,
    result: {
      ...status,
      status: "unavailable",
      error_code: "connect_groups_unsupported",
      error_message: "Account needs an update",
    },
  });
  await render();
  await openConnections();
  expect(document.body.textContent).toContain("groupConnections.unsupported");
  expect(document.body.textContent).not.toContain("groupConnections.empty");
  mocks.request.mockResolvedValue({ ok: true, result: status });
  await act(async () => button("groupConnections.refresh").click());
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(document.body.textContent).toContain("groupConnections.empty");
  expect(button("groupConnections.invite").disabled).toBe(false);
});
it("expires a displayed confirmation even while the next GET is waiting", async () => {
  vi.useFakeTimers();
  try {
    mocks.request
      .mockResolvedValueOnce({
        ok: true,
        result: { ...status, expires_at: new Date(Date.now() + 100).toISOString() },
      })
      .mockImplementation(() => new Promise(() => {}));
    await render();
    await openConnections();
    expect(document.body.textContent).toContain("groupConnections.empty");
    await act(async () => vi.advanceTimersByTimeAsync(101));
    expect(document.body.textContent).not.toContain("groupConnections.empty");
    expect(document.body.textContent).toContain("groupConnections.syncFailed");
    expect(button("groupConnections.invite").disabled).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

it("links the menu's Group to its existing-session page, but not from an invitation review", async () => {
  // Only an administrator can add members, so others do not see a sentence that ends in the link.
  useUIStore.setState({ isWebAdmin: false, webReadOnly: false });
  await render(true, "a");
  await openConnections("b");
  expect(document.body.textContent).not.toContain("groupConnections.membersStaySeparate");
  await act(async () => useUIStore.setState({ isWebAdmin: true }));
  expect(document.body.textContent).toContain("groupConnections.membersStaySeparate");
  await act(async () => button("groupConnections.useExistingSessions").click());
  expect(mocks.existing).toHaveBeenCalledOnce();
  const [target, closeConnections] = mocks.existing.mock.calls[0];
  // The menu's Group wins over the selected chat; the dialog stays until navigation is allowed.
  expect(target).toBe("b");
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
  await act(async () => closeConnections());
  expect(document.querySelector('[role="dialog"]')).toBeNull();
  expect(useModalStore.getState().groupConnectionsId).toBeNull();

  const invitation = "11111111-1111-4111-8111-111111111111";
  window.history.replaceState(null, "", `/?connect_invite=${invitation}`);
  await act(async () => root.unmount());
  root = createRoot(host);
  await render();
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
  expect(button("groupConnections.useExistingSessions")).toBeUndefined();
  expect(window.location.search).toContain("connect_invite");
});

it("retains an invitation until administrator access and the Group list are available", async () => {
  const invitation = "11111111-1111-4111-8111-111111111111";
  window.history.replaceState(null, "", `/?connect_invite=${invitation}`);
  await render(false, "");
  expect(document.querySelector('[role="dialog"]')).toBeNull();
  expect(mocks.request).not.toHaveBeenCalled();
  await render(true, "");
  expect(groupSelect().dataset.value).toBe("a");
  expect(button("groupConnections.accept")).toBeDefined();
});
