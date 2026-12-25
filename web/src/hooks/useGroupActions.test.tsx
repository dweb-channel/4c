// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import i18n, { i18nReady } from "../i18n";
import { useGroupActions } from "./useGroupActions";
import { useGroupStore, useUIStore } from "../stores";
import * as api from "../services/api";

vi.mock("../services/api", () => ({
  startGroup: vi.fn(),
  stopGroup: vi.fn(),
  setGroupState: vi.fn(),
  previewDeleteGroup: vi.fn(),
  deleteGroup: vi.fn(),
}));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const initialGroup = useGroupStore.getState();
const initialUI = useUIStore.getState();
let root: Root;
let host: HTMLDivElement;
let result: ReturnType<typeof useGroupActions>;
const refreshGroups = vi.fn(async () => {});
const refreshActors = vi.fn(async () => {});
const showError = vi.fn();
const showNotice = vi.fn();
function Probe() {
  result = useGroupActions();
  return null;
}
function success(groupId: string, running = true) {
  return { ok: true as const, result: { group: { group_id: groupId, running } } };
}
function plainPreview(groupId: string) {
  return {
    ok: true as const,
    result: {
      group_id: groupId,
      shared_member: false,
      is_owner: false,
      has_managed_workspace: false,
      safe_to_delete_workspace: false,
      owner_reachable: true,
      unsynced_total: 0,
    },
  };
}

describe("Group run actions", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    useGroupStore.setState({
      groups: [
        { group_id: "g1", title: "Current" },
        { group_id: "g2", title: "Background" },
      ],
      selectedGroupId: "g1",
      groupDoc: { group_id: "g1", state: "active" },
      refreshGroups,
      refreshActors,
    });
    useUIStore.setState({ busy: "", showError, showNotice });
    vi.mocked(api.startGroup).mockResolvedValue(success("g2"));
    vi.mocked(api.stopGroup).mockResolvedValue(success("g2", false));
    vi.mocked(api.setGroupState).mockResolvedValue(success("g2"));
    vi.mocked(api.previewDeleteGroup).mockImplementation(async (gid) => plainPreview(gid));
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    await act(async () => root.render(<Probe />));
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useGroupStore.setState(initialGroup, true);
    useUIStore.setState(initialUI, true);
  });

  it.each([true, false])(
    "resumes according to the target's authoritative runtime response: running=%s",
    async (running) => {
      vi.mocked(api.setGroupState).mockResolvedValue({
        ok: true,
        result: {
          group: {
            group_id: "g2",
            running: !running,
            runtime_status: {
              lifecycle_state: "active",
              runtime_running: running,
              running_actor_count: running ? 1 : 0,
              has_running_foreman: running,
            },
          },
        },
      });
      await act(async () => result.handleGroupControl("g2", "activate"));
      expect(api.setGroupState).toHaveBeenCalledExactlyOnceWith("g2", "active");
      expect(api.startGroup).toHaveBeenCalledTimes(running ? 0 : 1);
      if (!running) expect(api.startGroup).toHaveBeenCalledWith("g2");
    },
  );

  it("holds the target through navigation and prevents duplicate submissions from another control", async () => {
    let resolve!: (value: Awaited<ReturnType<typeof api.startGroup>>) => void;
    vi.mocked(api.startGroup).mockReturnValue(
      new Promise((r) => {
        resolve = r;
      }),
    );
    let task!: Promise<void>;
    await act(async () => {
      task = result.handleGroupControl("g2", "launch");
    });
    useGroupStore.setState({ selectedGroupId: "g3", groupDoc: { group_id: "g3" } });
    await act(async () => result.handleGroupControl("g1", "stop"));
    expect(api.stopGroup).not.toHaveBeenCalled();
    await act(async () => {
      resolve(success("g2"));
      await task;
    });
    expect(refreshActors).toHaveBeenCalledWith("g2");
    expect(useGroupStore.getState().groupDoc?.group_id).toBe("g3");
  });

  it.each(["pause", "delete"] as const)(
    "does not apply a late %s result to another Group",
    async (action) => {
      let resolve!: (value: Awaited<ReturnType<typeof api.setGroupState>>) => void;
      const pending = new Promise<Awaited<ReturnType<typeof api.setGroupState>>>((r) => {
        resolve = r;
      });
      vi.mocked(api.setGroupState).mockReturnValue(pending);
      vi.mocked(api.deleteGroup).mockReturnValue(pending as ReturnType<typeof api.deleteGroup>);
      let task!: Promise<void>;
      if (action === "pause") {
        await act(async () => {
          task = result.handleGroupControl("g1", "pause");
        });
      } else {
        await act(async () => result.handleDeleteGroup("g1"));
        await act(async () => {
          task = result.confirmDeleteDialog();
        });
      }
      await act(async () => {
        useGroupStore.setState({
          selectedGroupId: "g2",
          groupDoc: { group_id: "g2", state: "active" },
        });
      });
      await act(async () => {
        resolve(success("g1"));
        await task;
      });
      expect(useGroupStore.getState().selectedGroupId).toBe("g2");
      expect(useGroupStore.getState().groupDoc).toEqual({ group_id: "g2", state: "active" });
    },
  );

  it("reports the background target on failure, unlocks controls, and does not start after a rejected resume", async () => {
    vi.mocked(api.setGroupState).mockResolvedValue({
      ok: false,
      error: { code: "forbidden", message: "Access denied" },
    });
    await act(async () => result.handleGroupControl("g2", "activate"));
    expect(api.startGroup).not.toHaveBeenCalled();
    expect(showError).toHaveBeenCalledExactlyOnceWith("Background: forbidden: Access denied");
    vi.mocked(api.stopGroup).mockRejectedValueOnce(new Error("Network disconnected"));
    await act(async () => result.handleGroupControl("g2", "stop"));
    expect(showError).toHaveBeenCalledTimes(2);
    expect(useUIStore.getState().busy).toBe("");
    await act(async () => result.handleGroupControl("g2", "launch"));
    expect(api.startGroup).toHaveBeenCalledWith("g2");
  });

  it("formats mapped daemon errors with the Group title prefix across launch and delete", async () => {
    await i18nReady;
    await i18n.changeLanguage("zh");
    try {
      vi.mocked(api.startGroup).mockResolvedValueOnce({
        ok: false,
        error: { code: "invalid_project_root", message: "project root path does not exist: /gone" },
      });
      await act(async () => result.handleGroupControl("g2", "launch"));
      expect(showError).toHaveBeenCalledTimes(1);
      const launchMessage = showError.mock.calls[0]?.[0] as string;
      expect(launchMessage.startsWith("Background: ")).toBe(true);
      expect(launchMessage).not.toContain("project root path does not exist");
      expect(launchMessage).toContain("（invalid_project_root）");

      vi.mocked(api.deleteGroup).mockResolvedValueOnce({
        ok: false,
        error: { code: "actor_browser_busy", message: "delivering to browser" },
      });
      await act(async () => result.handleDeleteGroup("g2"));
      await act(async () => result.confirmDeleteDialog());
      expect(showError).toHaveBeenCalledTimes(2);
      const deleteMessage = showError.mock.calls[1]?.[0] as string;
      expect(deleteMessage.startsWith("Background: ")).toBe(true);
      expect(deleteMessage).not.toContain("delivering to browser");
      expect(deleteMessage).toContain("（actor_browser_busy）");
    } finally {
      await i18n.changeLanguage("en");
    }
  });

  it("closes the dialog that asked for a deletion only after the deletion is confirmed", async () => {
    const afterConfirm = vi.fn();
    vi.mocked(api.deleteGroup).mockResolvedValue(
      success("g2") as Awaited<ReturnType<typeof api.deleteGroup>>,
    );
    await act(async () => result.handleDeleteGroup("g2", afterConfirm));
    expect(result.deleteDialog?.phase).toBe("ready");
    expect(afterConfirm).not.toHaveBeenCalled();
    expect(api.deleteGroup).not.toHaveBeenCalled();

    await act(async () => result.cancelDeleteDialog());
    expect(result.deleteDialog).toBeNull();
    expect(afterConfirm).not.toHaveBeenCalled();

    await act(async () => result.handleDeleteGroup("g2", afterConfirm));
    await act(async () => result.confirmDeleteDialog());
    expect(afterConfirm).toHaveBeenCalledOnce();
    expect(api.deleteGroup).toHaveBeenCalledExactlyOnceWith("g2");
    expect(afterConfirm.mock.invocationCallOrder[0]).toBeLessThan(
      vi.mocked(api.deleteGroup).mock.invocationCallOrder[0]!,
    );
  });

  it("shows checking state immediately, blocks confirm until ready, and ignores late preview after cancel", async () => {
    let resolvePreview!: (value: ReturnType<typeof plainPreview>) => void;
    vi.mocked(api.previewDeleteGroup).mockReturnValueOnce(
      new Promise((r) => {
        resolvePreview = r;
      }),
    );
    let task!: Promise<void>;
    await act(async () => {
      task = result.handleDeleteGroup("g2");
    });
    expect(result.deleteDialog?.phase).toBe("checking");
    await act(async () => result.confirmDeleteDialog());
    expect(api.deleteGroup).not.toHaveBeenCalled();

    await act(async () => result.cancelDeleteDialog());
    expect(result.deleteDialog).toBeNull();
    await act(async () => {
      resolvePreview(plainPreview("g2"));
      await task;
    });
    expect(result.deleteDialog).toBeNull();
  });

  it("stays in the same modal with preview_failed when preview fails and defaults to keep", async () => {
    vi.mocked(api.previewDeleteGroup).mockRejectedValueOnce(new Error("timeout"));
    vi.mocked(api.deleteGroup).mockResolvedValueOnce({
      ok: true,
      result: { group_id: "g2", deleted: true, workspace: { status: "kept" } },
    });
    await act(async () => result.handleDeleteGroup("g2"));
    expect(result.deleteDialog?.phase).toBe("preview_failed");

    await act(async () => result.confirmDeleteDialog("keep"));
    expect(api.deleteGroup).toHaveBeenCalledExactlyOnceWith("g2", {
      workspaceAction: "keep",
      workspaceFingerprint: undefined,
    });
  });

  it("opens the managed-workspace confirmation dialog and notices when files changed before delete", async () => {
    vi.mocked(api.previewDeleteGroup).mockResolvedValueOnce({
      ok: true,
      result: {
        group_id: "g2",
        shared_member: true,
        is_owner: false,
        has_managed_workspace: true,
        safe_to_delete_workspace: false,
        owner_reachable: true,
        unsynced_total: 2,
        unsynced_items: [
          { path: "node_modules/", kind: "dir", reason: "ignored" },
          { path: ".env", kind: "file", reason: "ignored" },
        ],
        workspace_fingerprint: "fp-abc",
      },
    });
    vi.mocked(api.deleteGroup).mockResolvedValueOnce({
      ok: true,
      result: { group_id: "g2", deleted: true, workspace: { status: "kept_changed" } },
    });
    await act(async () => result.handleDeleteGroup("g2"));
    expect(result.deleteDialog?.groupId).toBe("g2");
    expect(result.deleteDialog?.phase).toBe("ready");
    expect(api.deleteGroup).not.toHaveBeenCalled();

    await act(async () => result.confirmDeleteDialog("delete"));
    expect(api.deleteGroup).toHaveBeenCalledExactlyOnceWith("g2", {
      workspaceAction: "delete",
      workspaceFingerprint: "fp-abc",
    });
    expect(showNotice).toHaveBeenCalledOnce();
  });
});
