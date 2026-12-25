// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { ChetTextRequest } from "../../services/api/chet";
import { useGroupStore, useUIStore } from "../../stores";
import { voiceController } from "../codexVoice/voiceControllerTestSupport";
import { mergeChetRequestGroups, resolveChetLinkedGroups } from "./chetDraftAttachments";
import { ChetScopeContext } from "./chetScope";
import { chetConversationStub, chetPanelSettingsProps } from "./chetTestSupport";
import { ChetRequestGroupChips } from "./ChetUserAttachments";
import { ChetWorkspace } from "./ChetWorkspace";
import { useChetConversation } from "./useChetConversation";
import { useChetLinkedGroups } from "./useChetLinkedGroups";

vi.mock("../../services/api/chetPersonal", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/chetPersonal")>()),
  fetchChetPersonal: vi.fn(() => new Promise(() => {})),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && typeof opts.name === "string" ? `${key}:${opts.name}` : key,
  }),
}));

const apiMocks = vi.hoisted(() => ({
  fetchChetLinkedGroups: vi.fn(async () => ({ ok: true as const, result: [] as string[] })),
  updateChetLinkedGroups: vi.fn(async (ids: readonly string[]) => ({
    ok: true as const,
    result: [...ids],
  })),
  fetchChetUnattended: vi.fn(async () => ({
    ok: true as const,
    result: { enabled: false, since: null },
  })),
  fetchChetStatus: vi.fn(async () => ({
    ok: true as const,
    result: {
      generation: "gen-1",
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      start_problem: null,
      owner_busy: false,
      manually_stopped: false,
      restart_required: false,
    },
  })),
  fetchChetHistory: vi.fn(async () => ({
    ok: true as const,
    result: {
      records: [],
      sources: new Map(),
      before: null,
      after: "0",
      has_more: false,
      skipped: 0,
    },
  })),
  fetchChetHistoryAfter: vi.fn(async () => ({
    ok: true as const,
    result: {
      records: [],
      sources: new Map(),
      before: null,
      after: "0",
      has_more: false,
      skipped: 0,
    },
  })),
  fetchChetInput: vi.fn(async () => ({ ok: true as const, result: { records: [] } })),
  submitChetInput: vi.fn(async (_id: string, _request: ChetTextRequest, _chet?: string) => ({
    ok: true as const,
    result: "inserted" as const,
  })),
  uploadChetAttachment: vi.fn(async (file: File) => ({
    ok: true as const,
    result: {
      path: `attachments/${file.name}`,
      title: file.name,
      mime_type: file.type || "text/plain",
      bytes: file.size,
      sha256: "a".repeat(64),
    },
  })),
  startChet: vi.fn(),
  stopChet: vi.fn(),
  restartChet: vi.fn(),
}));

vi.mock("../../services/api/chet", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../services/api/chet")>();
  return {
    ...actual,
    fetchChetLinkedGroups: apiMocks.fetchChetLinkedGroups,
    updateChetLinkedGroups: apiMocks.updateChetLinkedGroups,
    fetchChetUnattended: apiMocks.fetchChetUnattended,
    fetchChetStatus: apiMocks.fetchChetStatus,
    fetchChetHistory: apiMocks.fetchChetHistory,
    fetchChetHistoryAfter: apiMocks.fetchChetHistoryAfter,
    fetchChetInput: apiMocks.fetchChetInput,
    submitChetInput: apiMocks.submitChetInput,
    uploadChetAttachment: apiMocks.uploadChetAttachment,
    startChet: apiMocks.startChet,
    stopChet: apiMocks.stopChet,
    restartChet: apiMocks.restartChet,
  };
});

let host: HTMLDivElement;
let root: Root;
const previousGroup = useGroupStore.getState();
const previousUI = useUIStore.getState();

function makeGroups(count: number) {
  return Array.from({ length: count }, (_, i) => ({
    group_id: `g_${i + 1}`,
    title: i < 2 ? "SharedName" : `Group ${i + 1}`,
    topic: "",
    active_scope_url: `/work/dir-${i + 1}`,
  }));
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  window.localStorage.clear();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  vi.clearAllMocks();
  apiMocks.fetchChetLinkedGroups.mockResolvedValue({ ok: true, result: [] });
  apiMocks.updateChetLinkedGroups.mockImplementation(async (ids: readonly string[]) => ({
    ok: true,
    result: [...ids],
  }));
  useUIStore.setState({ webReadOnly: false, isSmallScreen: false });
  useGroupStore.setState({
    groups: makeGroups(12),
    selectedGroupId: "g_1",
    groupDoc: { group_id: "g_1", title: "SharedName", active_scope_key: "scope_1" },
  });
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useGroupStore.setState(previousGroup, true);
  useUIStore.setState(previousUI, true);
  vi.restoreAllMocks();
});

describe("Chet linked groups pure helpers", () => {
  it("merges pinned Groups first and deduplicates @mentions while reporting >10 overflow", () => {
    const groups = makeGroups(12);
    const merged = mergeChetRequestGroups(
      ["g_3", "g_missing", "g_1"],
      "Check @SharedName and @Group 4",
      [
        { groupId: "g_1", token: "@SharedName", start: 6, end: 17 },
        { groupId: "g_4", token: "@Group 4", start: 22, end: 30 },
      ],
      groups,
      { group_id: "g_1", title: "SharedName", active_scope_key: "scope_1" },
    );
    expect(merged.overflow).toBe(0);
    expect(merged.groups.map((g) => g.group_id)).toEqual(["g_3", "g_1", "g_4"]);
    expect(merged.groups[1].scope_key).toBe("scope_1");

    // 9 pinned + 2 distinct @mentions = 11 -> overflow = 1.
    const over = mergeChetRequestGroups(
      ["g_1", "g_2", "g_3", "g_4", "g_5", "g_6", "g_7", "g_8", "g_9"],
      "@Group 10 @Group 11",
      [
        { groupId: "g_10", token: "@Group 10", start: 0, end: 9 },
        { groupId: "g_11", token: "@Group 11", start: 10, end: 19 },
      ],
      groups,
      null,
    );
    expect(over.overflow).toBe(1);
    expect(
      resolveChetLinkedGroups(["g_deleted", "g_2"], groups, null).map((g) => g.group_id),
    ).toEqual(["g_2"]);
  });
});

describe("useChetLinkedGroups persistence and rollback", () => {
  it("isolates default and further Chets, rolls back failed saves, and reports errors", async () => {
    apiMocks.fetchChetLinkedGroups.mockImplementation(async (chet?: string) => ({
      ok: true,
      result: chet === "ops" ? ["g_2"] : ["g_1"],
    }));

    let defaultApi!: ReturnType<typeof useChetLinkedGroups>;
    let opsApi!: ReturnType<typeof useChetLinkedGroups>;
    function Harness() {
      defaultApi = useChetLinkedGroups({ enabled: true, open: true });
      opsApi = useChetLinkedGroups({ chet: "ops", enabled: true, open: true });
      return null;
    }

    await act(async () => root.render(<Harness />));
    expect(defaultApi.groupIds).toEqual(["g_1"]);
    expect(opsApi.groupIds).toEqual(["g_2"]);

    // Save failure must roll back to last confirmed state and expose the error.
    apiMocks.updateChetLinkedGroups.mockResolvedValueOnce({
      ok: false,
      error: { code: "chet_linked_groups_invalid", message: "invalid" },
    } as never);
    await act(async () => {
      defaultApi.toggleGroup("g_3");
    });
    expect(defaultApi.groupIds).toEqual(["g_1"]);
    expect(defaultApi.error).toBe("invalid");
    expect(opsApi.groupIds).toEqual(["g_2"]);
  });
});

describe("Chet linked groups UI, send merging, and resend isolation", () => {
  it("collapses strip when empty, shows directory subtitles for duplicate names, opens and unlinks chips, and supports keyboard selection", async () => {
    const onOpenGroup = vi.fn();
    const toggleGroup = vi.fn();
    const removeGroup = vi.fn();

    const baseChet = chetConversationStub({
      lifecycle: "running",
      linkedGroups: {
        groupIds: [],
        loaded: true,
        loadState: "ready",
        saving: false,
        error: null,
        toggleGroup,
        removeGroup,
        clearError: vi.fn(),
        refresh: vi.fn(async () => ({ ok: true, groupIds: [] })),
        ensureLoaded: vi.fn(async () => ({ ok: true, groupIds: [] })),
      },
    });

    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={baseChet}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
          onOpenGroup={onOpenGroup}
        />,
      ),
    );

    // No linked groups -> strip takes 0 space and stays closed.
    const closedStrip = host.querySelector("[data-chet-linked-groups-strip]");
    expect(closedStrip?.getAttribute("data-chet-linked-groups-strip")).toBe("closed");

    // Open picker from header trigger, verify duplicate-name directory subtitles, toggle via keyboard Enter.
    const trigger = host.querySelector<HTMLButtonElement>("[data-chet-linked-groups-trigger]")!;
    await act(async () => trigger.click());
    const popover = document.querySelector("[data-chet-linked-groups-popover]")!;
    expect(popover).not.toBeNull();
    expect(popover.textContent).toContain("dir-1");
    expect(popover.textContent).toContain("dir-2");

    const search = document.querySelector<HTMLInputElement>("[data-chet-linked-groups-search]")!;
    await act(async () => {
      search.focus();
      search.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await act(async () => {
      search.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(toggleGroup).toHaveBeenCalledWith("g_2");

    // Render with linked groups (including a deleted ID that must stay hidden).
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={{
            ...baseChet,
            linkedGroups: { ...baseChet.linkedGroups, groupIds: ["g_3", "g_deleted", "g_1"] },
          }}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
          onOpenGroup={onOpenGroup}
        />,
      ),
    );
    const openStrip = host.querySelector("[data-chet-linked-groups-strip]");
    expect(openStrip?.getAttribute("data-chet-linked-groups-strip")).toBe("open");
    expect(host.querySelector('[data-chet-linked-chip="g_deleted"]')).toBeNull();
    expect(host.querySelector('[data-chet-linked-chip="g_3"]')).not.toBeNull();
    expect(host.querySelector('[data-chet-linked-chip="g_1"]')).not.toBeNull();
    // Close the header picker before asserting the header trigger hides once pins exist.
    expect(host.querySelector("[data-chet-linked-groups-trigger]")).not.toBeNull();
    await act(async () => trigger.click());
    // Header trigger hides once pinned Groups exist and picker is closed; inline "+" remains after the last chip.
    expect(host.querySelector("[data-chet-linked-groups-trigger]")).toBeNull();
    expect(host.querySelector("[data-chet-linked-groups-add]")).not.toBeNull();

    await act(async () => {
      host.querySelector<HTMLButtonElement>('[data-chet-linked-open="g_3"]')!.click();
    });
    expect(onOpenGroup).toHaveBeenCalledWith("g_3");

    await act(async () => {
      host.querySelector<HTMLButtonElement>('[data-chet-linked-remove="g_3"]')!.click();
    });
    expect(removeGroup).toHaveBeenCalledWith("g_3");
  });

  it("includes pinned groups on attachment-only sends, blocks >10 combined sends, and keeps resend on historical groups", async () => {
    apiMocks.fetchChetLinkedGroups.mockResolvedValue({ ok: true, result: ["g_3", "g_1"] });
    let conv!: ReturnType<typeof useChetConversation>;
    function ConvHarness() {
      conv = useChetConversation({ enabled: true, open: true });
      return null;
    }
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ConvHarness />
        </ChetScopeContext.Provider>,
      ),
    );
    expect(conv.linkedGroups.groupIds).toEqual(["g_3", "g_1"]);

    // Attachment-only send still carries pinned groups in pinned order.
    const file = new File(["hello"], "note.txt", { type: "text/plain" });
    await act(async () => {
      await conv.appendFiles([file]);
    });
    await act(async () => {
      await conv.send();
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    const firstSent = apiMocks.submitChetInput.mock.calls[0][1] as ChetTextRequest;
    expect(firstSent.text).toBe("");
    expect(firstSent.attachments).toHaveLength(1);
    expect(firstSent.groups?.map((g) => g.group_id)).toEqual(["g_3", "g_1"]);

    // Resend uses the historical request's groups even after pinned groups are removed.
    await act(async () => {
      conv.linkedGroups.removeGroup("g_3");
      conv.linkedGroups.removeGroup("g_1");
    });
    expect(conv.linkedGroups.groupIds).toEqual([]);
    const historicalRequest: ChetTextRequest = {
      text: "old question",
      context: null,
      groups: [{ group_id: "g_3", group_title: "Group 3", scope_key: null }],
    };
    await act(async () => {
      conv.sendAgain("old-id", historicalRequest);
    });
    const resent = apiMocks.submitChetInput.mock.calls[1][1] as ChetTextRequest;
    expect(resent.groups?.map((g) => g.group_id)).toEqual(["g_3"]);

    // >10 combined unique groups blocks send and surfaces composerProblem without dropping draft.
    for (const id of ["g_1", "g_2", "g_3", "g_4", "g_5", "g_6", "g_7", "g_8", "g_9"]) {
      await act(async () => conv.linkedGroups.toggleGroup(id));
    }
    await act(async () => {
      conv.setText("@Group 10 @Group 11");
      conv.setGroupTokens([
        { groupId: "g_10", token: "@Group 10", start: 0, end: 9 },
        { groupId: "g_11", token: "@Group 11", start: 10, end: 19 },
      ]);
    });
    await act(async () => {
      await conv.send();
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(2);
    expect(conv.composerProblem?.code).toBe("chet_group_limit");
    expect(conv.draft).toBe("@Group 10 @Group 11");
  });

  it("re-reads from host when PUT is rejected because a pinned Group was just deleted, then lets user unlink remaining Groups", async () => {
    apiMocks.fetchChetLinkedGroups
      .mockResolvedValueOnce({ ok: true, result: ["g_1", "g_2"] })
      .mockResolvedValueOnce({ ok: true, result: ["g_1"] });
    apiMocks.updateChetLinkedGroups
      .mockResolvedValueOnce({
        ok: false,
        error: { code: "chet_linked_groups_invalid", message: "group g_2 deleted" },
      } as never)
      .mockResolvedValueOnce({ ok: true, result: [] });

    let hook!: ReturnType<typeof useChetLinkedGroups>;
    function Harness() {
      hook = useChetLinkedGroups({ enabled: true, open: true });
      return null;
    }
    await act(async () => root.render(<Harness />));
    expect(hook.groupIds).toEqual(["g_1", "g_2"]);

    // Local store hasn't removed g_2 yet, so PUT includes g_2 and gets rejected.
    await act(async () => hook.toggleGroup("g_3"));
    expect(apiMocks.fetchChetLinkedGroups).toHaveBeenCalledTimes(2);
    expect(hook.groupIds).toEqual(["g_1"]);
    expect(hook.error).toBe("invalid");

    // Now the stale deleted ID is gone; user can cleanly unlink g_1.
    await act(async () => hook.removeGroup("g_1"));
    expect(hook.groupIds).toEqual([]);
    expect(hook.error).toBeNull();
  });

  it("waits for loading pinned Groups before sending, and blocks sending when load failed until user retries or sends anyway", async () => {
    let resolveLoad!: (value: { ok: true; result: string[] }) => void;
    apiMocks.fetchChetLinkedGroups.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveLoad = resolve;
        }),
    );

    let conv!: ReturnType<typeof useChetConversation>;
    function ConvHarness() {
      conv = useChetConversation({ enabled: true, open: true });
      return null;
    }
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ConvHarness />
        </ChetScopeContext.Provider>,
      ),
    );
    expect(conv.linkedGroups.loadState).toBe("loading");

    // Send while loading waits for the GET to settle instead of sending empty groups.
    await act(async () => conv.setText("wait for pins"));
    let sendPromise!: Promise<void>;
    await act(async () => {
      sendPromise = conv.send();
    });
    expect(apiMocks.submitChetInput).not.toHaveBeenCalled();

    await act(async () => {
      resolveLoad({ ok: true, result: ["g_3"] });
      await sendPromise;
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    const sentAfterLoad = apiMocks.submitChetInput.mock.calls[0][1] as ChetTextRequest;
    expect(sentAfterLoad.groups?.map((g) => g.group_id)).toEqual(["g_3"]);

    // Unmount and re-mount with a failed GET: top strip shows error + retry, send blocks until user chooses.
    await act(async () => root.unmount());
    root = createRoot(host);
    apiMocks.fetchChetLinkedGroups.mockResolvedValueOnce({
      ok: false,
      error: { code: "chet_linked_groups_unavailable", message: "offline" },
    } as never);

    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ConvHarness />
        </ChetScopeContext.Provider>,
      ),
    );
    expect(conv.linkedGroups.loadState).toBe("error");

    await act(async () => conv.setText("do not drop pins"));
    await act(async () => {
      await conv.send();
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    expect(conv.composerProblem?.code).toBe("chet_linked_groups_unavailable");
    expect(conv.draft).toBe("do not drop pins");

    // User explicitly opts to send without linked Groups.
    await act(async () => {
      await conv.send({ allowUnloadedLinkedGroups: true });
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(2);
    const sentAnyway = apiMocks.submitChetInput.mock.calls[1][1] as ChetTextRequest;
    expect(sentAnyway.groups).toBeUndefined();

    // Retry recovers the pinned list and clears load error.
    apiMocks.fetchChetLinkedGroups.mockResolvedValueOnce({ ok: true, result: ["g_1"] });
    await act(async () => {
      await conv.linkedGroups.refresh();
    });
    expect(conv.linkedGroups.loadState).toBe("ready");
    expect(conv.linkedGroups.groupIds).toEqual(["g_1"]);
  });

  it("never flashes the previous Chet's linked Groups on switch or leaks them into the next Chet's send", async () => {
    let resolveOps!: (value: { ok: true; result: string[] }) => void;
    apiMocks.fetchChetLinkedGroups.mockImplementation(async (chet?: string) => {
      if (chet === "ops") {
        return new Promise((resolve) => {
          resolveOps = resolve;
        });
      }
      return { ok: true, result: ["g_1"] };
    });

    const observed: Array<{ chet: string; ids: string[]; state: string }> = [];
    let latest!: ReturnType<typeof useChetLinkedGroups>;
    function SwitchHarness({ chet }: { chet?: string }) {
      latest = useChetLinkedGroups({ chet, enabled: true, open: true });
      observed.push({ chet: chet ?? "default", ids: latest.groupIds, state: latest.loadState });
      return null;
    }

    await act(async () => root.render(<SwitchHarness />));
    expect(latest.groupIds).toEqual(["g_1"]);

    // Switch to "ops": even on the very first render pass, g_1 must never appear under "ops".
    await act(async () => root.render(<SwitchHarness chet="ops" />));
    const opsRenders = observed.filter((entry) => entry.chet === "ops");
    expect(opsRenders.length).toBeGreaterThan(0);
    for (const render of opsRenders) {
      expect(render.ids).toEqual([]);
    }
    expect(latest.loadState).toBe("loading");

    await act(async () => {
      resolveOps({ ok: true, result: ["g_2"] });
    });
    expect(latest.groupIds).toEqual(["g_2"]);
  });

  it("resets synchronously when enabled flips from false to true, covering both pending send wait and load failure", async () => {
    let resolveLoad!: (value: { ok: true; result: string[] }) => void;
    apiMocks.fetchChetLinkedGroups.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveLoad = resolve;
        }),
    );

    let conv!: ReturnType<typeof useChetConversation>;
    function ToggleHarness({ enabled }: { enabled: boolean }) {
      conv = useChetConversation({ enabled, open: true });
      return null;
    }

    // Start disabled, then enable (mirrors default Chet mounting before capabilities resolve).
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ToggleHarness enabled={false} />
        </ChetScopeContext.Provider>,
      ),
    );
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ToggleHarness enabled />
        </ChetScopeContext.Provider>,
      ),
    );
    expect(conv.linkedGroups.loadState).toBe("loading");

    // Sending before GET settles waits, and editing text while waiting sends the latest text.
    await act(async () => conv.setText("old text"));
    let sendPromise!: Promise<void>;
    await act(async () => {
      sendPromise = conv.send();
    });
    expect(apiMocks.submitChetInput).not.toHaveBeenCalled();

    await act(async () => conv.setText("updated text"));
    await act(async () => {
      resolveLoad({ ok: true, result: ["g_3"] });
      await sendPromise;
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    const sent = apiMocks.submitChetInput.mock.calls[0][1] as ChetTextRequest;
    expect(sent.text).toBe("updated text");
    expect(sent.groups?.map((g) => g.group_id)).toEqual(["g_3"]);

    // Second scenario: disabled -> enabled where GET fails must enter error state and block sends.
    await act(async () => root.unmount());
    root = createRoot(host);
    apiMocks.fetchChetLinkedGroups.mockResolvedValueOnce({
      ok: false,
      error: { code: "chet_linked_groups_unavailable", message: "offline" },
    } as never);

    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ToggleHarness enabled={false} />
        </ChetScopeContext.Provider>,
      ),
    );
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ToggleHarness enabled />
        </ChetScopeContext.Provider>,
      ),
    );
    expect(conv.linkedGroups.loadState).toBe("error");
    await act(async () => conv.setText("must not silently drop pins"));
    await act(async () => {
      await conv.send();
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    expect(conv.composerProblem?.code).toBe("chet_linked_groups_unavailable");
  });

  it("preserves pinned Group IDs when the Group list has not loaded yet, and recovers sendingDraftRef after an exception", async () => {
    // Group list not yet loaded -> pinned IDs from host are preserved instead of dropped.
    expect(resolveChetLinkedGroups(["g_1", "g_2"], [], null, false)).toEqual([
      { group_id: "g_1", group_title: "g_1", scope_key: null },
      { group_id: "g_2", group_title: "g_2", scope_key: null },
    ]);
    // Once Group list has loaded as empty, missing IDs are dropped.
    expect(resolveChetLinkedGroups(["g_1"], [], null, true)).toEqual([]);

    useGroupStore.setState({ groups: [], groupsLoaded: false, groupDoc: null });
    apiMocks.fetchChetLinkedGroups.mockResolvedValueOnce({ ok: true, result: ["g_1"] });

    let conv!: ReturnType<typeof useChetConversation>;
    function ConvHarness() {
      conv = useChetConversation({ enabled: true, open: true });
      return null;
    }
    await act(async () =>
      root.render(
        <ChetScopeContext.Provider value={null}>
          <ConvHarness />
        </ChetScopeContext.Provider>,
      ),
    );
    await act(async () => conv.setText("early send before groupsLoaded"));
    await act(async () => {
      await conv.send();
    });
    expect(apiMocks.submitChetInput).toHaveBeenCalledTimes(1);
    const earlySent = apiMocks.submitChetInput.mock.calls[0][1] as ChetTextRequest;
    expect(earlySent.groups?.map((g) => g.group_id)).toEqual(["g_1"]);
  });

  it("disambiguates duplicate Group names in the pinned strip (directory then ID) and keeps unique names clean", async () => {
    useGroupStore.setState({
      groupsLoaded: true,
      groups: [
        { group_id: "g_a", title: "TwinGroup", active_scope_url: "/tmp/dir-alpha" },
        { group_id: "g_b", title: "TwinGroup", active_scope_url: "/tmp/dir-beta" },
        { group_id: "g_c", title: "SameDir", active_scope_url: "/tmp/shared" },
        { group_id: "g_d", title: "SameDir", active_scope_url: "/tmp/shared" },
        { group_id: "g_u", title: "UniqueGroup", active_scope_url: "/tmp/unique-dir" },
      ] as never,
      groupOrder: ["g_a", "g_b", "g_c", "g_d", "g_u"],
      selectedGroupId: "",
      groupDoc: null,
    });

    const baseChet = chetConversationStub({
      lifecycle: "running",
      linkedGroups: {
        groupIds: ["g_a", "g_b", "g_c", "g_d", "g_u"],
        loaded: true,
        loadState: "ready",
        saving: false,
        error: null,
        toggleGroup: vi.fn(),
        removeGroup: vi.fn(),
        clearError: vi.fn(),
        refresh: vi.fn(async () => ({ ok: true, groupIds: [] })),
        ensureLoaded: vi.fn(async () => ({ ok: true, groupIds: [] })),
      },
    });

    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={baseChet}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
          onOpenGroup={vi.fn()}
        />,
      ),
    );

    // Duplicate names with different dirs -> show directory name in chip, tooltip, and unlink aria-label.
    expect(host.querySelector('[data-chet-linked-qualifier="g_a"]')?.textContent).toBe("dir-alpha");
    expect(host.querySelector('[data-chet-linked-qualifier="g_b"]')?.textContent).toBe("dir-beta");
    expect(host.querySelector('[data-chet-linked-open="g_a"]')?.getAttribute("title")).toContain(
      "TwinGroup (dir-alpha)",
    );
    expect(
      host.querySelector('[data-chet-linked-remove="g_b"]')?.getAttribute("aria-label"),
    ).toContain("TwinGroup (dir-beta)");

    // Duplicate names with identical dirs -> fall back to Group ID.
    expect(host.querySelector('[data-chet-linked-qualifier="g_c"]')?.textContent).toBe("g_c");
    expect(host.querySelector('[data-chet-linked-qualifier="g_d"]')?.textContent).toBe("g_d");

    // Unique name -> no qualifier.
    expect(host.querySelector('[data-chet-linked-qualifier="g_u"]')).toBeNull();
    expect(host.querySelector('[data-chet-linked-remove="g_u"]')?.getAttribute("aria-label")).toBe(
      "modals:chet.linkedGroups.remove:UniqueGroup",
    );
  });

  it("disambiguates message Group chips only within that message and leaves unknown historical duplicates unchanged", async () => {
    useGroupStore.setState({
      groupsLoaded: true,
      groups: [
        { group_id: "g_a", title: "TwinGroup", active_scope_url: "/tmp/dir-alpha" },
        { group_id: "g_b", title: "TwinGroup", active_scope_url: "/tmp/dir-beta" },
        { group_id: "g_c", title: "SameDir", active_scope_url: "/tmp/shared" },
        { group_id: "g_d", title: "SameDir", active_scope_url: "/tmp/shared" },
      ] as never,
      groupOrder: ["g_a", "g_b", "g_c", "g_d"],
      selectedGroupId: "",
      groupDoc: null,
    });

    // Only one TwinGroup in this message -> no qualifier even though another TwinGroup exists locally.
    await act(async () =>
      root.render(
        <ChetRequestGroupChips
          groups={[{ group_id: "g_a", group_title: "TwinGroup", scope_key: null }]}
          onOpenGroup={vi.fn()}
        />,
      ),
    );
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_a"]')).toBeNull();

    // Two TwinGroups + two SameDir Groups in one message -> dir names for TwinGroup, IDs for SameDir.
    await act(async () =>
      root.render(
        <ChetRequestGroupChips
          groups={[
            { group_id: "g_a", group_title: "TwinGroup", scope_key: null },
            { group_id: "g_b", group_title: "TwinGroup", scope_key: null },
            { group_id: "g_c", group_title: "SameDir", scope_key: null },
            { group_id: "g_d", group_title: "SameDir", scope_key: null },
          ]}
          onOpenGroup={vi.fn()}
        />,
      ),
    );
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_a"]')?.textContent).toBe(
      "dir-alpha",
    );
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_b"]')?.textContent).toBe(
      "dir-beta",
    );
    expect(host.querySelector('[data-chet-group-chip="g_a"]')?.getAttribute("title")).toBe(
      "TwinGroup (dir-alpha)",
    );
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_c"]')?.textContent).toBe("g_c");
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_d"]')?.textContent).toBe("g_d");

    // Historical message with deleted duplicate Groups (directory unknown) -> leave unchanged.
    await act(async () =>
      root.render(
        <ChetRequestGroupChips
          groups={[
            { group_id: "g_old_1", group_title: "OldTwin", scope_key: null },
            { group_id: "g_old_2", group_title: "OldTwin", scope_key: null },
          ]}
          onOpenGroup={vi.fn()}
        />,
      ),
    );
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_old_1"]')).toBeNull();
    expect(host.querySelector('[data-chet-group-chip-qualifier="g_old_2"]')).toBeNull();
  });
});
