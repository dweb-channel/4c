// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { Actor, GroupDoc } from "../types";

const t = vi.hoisted(() => (key: string) => key);
vi.mock("react-i18next", async (original) => ({
  ...(await original<typeof import("react-i18next")>()),
  useTranslation: () => ({ t }),
}));
vi.mock("../services/api", () => ({
  fetchGroupPrompts: async () => ({ ok: true, result: { help: { content: "" } } }),
  listActorProfiles: async () => ({ ok: true, result: { profiles: [] } }),
  fetchActorPrivateEnvKeys: async () => ({ ok: true, result: { keys: [] } }),
}));
// Only the controls supplied by AppModals are relevant here.
vi.mock("./modals/ActorConfigModal", () => ({
  ActorConfigModal: ({
    mode,
    isOpen,
    isRunning,
    onToggleEnabled,
    onRelaunch,
    onRemove,
    groupRole,
    onSetForeman,
    setForemanBlockedReason,
  }: {
    mode: string;
    isOpen: boolean;
    isRunning: boolean;
    onToggleEnabled?: () => void;
    onRelaunch?: () => void;
    onRemove?: () => void;
    groupRole?: string;
    onSetForeman?: () => Promise<void>;
    setForemanBlockedReason?: string;
  }) =>
    mode === "edit" && isOpen ? (
      <div
        data-editor
        data-running={String(isRunning)}
        data-actions={String(!!(onToggleEnabled || onRelaunch || onRemove))}
        data-role={groupRole}
        data-offered={onSetForeman ? "yes" : "no"}
        data-blocked={setForemanBlockedReason ?? ""}
      >
        {onToggleEnabled && (
          <button type="button" onClick={onToggleEnabled}>
            Toggle
          </button>
        )}
      </div>
    ) : null,
}));
vi.mock("./layout/MobileMenuSheet", () => ({ MobileMenuSheet: () => null }));
vi.mock("./modals/CreateGroupModal", () => ({ CreateGroupModal: () => null }));
vi.mock("./modals/GroupEditModal", () => ({ GroupEditModal: () => null }));
vi.mock("./modals/InboxModal", () => ({ InboxModal: () => null }));
vi.mock("./presentation/PresentationPinModal", () => ({ PresentationPinModal: () => null }));
vi.mock("./modals/RelayMessageModal", () => ({ RelayMessageModal: () => null }));
vi.mock("./modals/RecipientsModal", () => ({ RecipientsModal: () => null }));
import { AppModals } from "./AppModals";
import { useGroupStore, useModalStore, useUIStore } from "../stores";
import { useWorkspaceNavigation } from "../stores/workspaceNavigation";

const member = (id: string, role: string, running?: boolean, enabled = true): Actor => ({
  id,
  generation: `${id}-1`,
  role,
  runtime: "codex",
  enabled,
  ...(running === undefined ? {} : { running }),
});
const stoppedGroup = { group_id: "g_a", title: "Fixture", state: "stopped", running: false };

const toggle = vi.fn();
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useModalStore.setState({ editingActor: member("iron", "peer", false) });
  useUIStore.setState({ activeTab: "chat", chatSessions: {}, busy: "", isSmallScreen: true });
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  useGroupStore.setState({
    selectedGroupId: "g_a",
    groups: [],
    groupDoc: stoppedGroup as GroupDoc,
    actors: [member("lead", "foreman", false), member("iron", "peer", false)],
    refreshActors: vi.fn(async () => {}),
    runtimes: [],
    runtimeDetectionStatus: "ready",
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () =>
    root.render(
      <AppModals
        codexVoice={{} as React.ComponentProps<typeof AppModals>["codexVoice"]}
        isDark={false}
        theme="light"
        textScale={100}
        ccccHome="/fixture-only"
        composerRef={createRef()}
        onStartReply={vi.fn()}
        onNativeActorCreated={vi.fn()}
        onThemeChange={vi.fn()}
        onTextScaleChange={vi.fn()}
        onDeleteGroup={vi.fn()}
        fetchContext={vi.fn()}
        onToggleActorEnabled={toggle}
        onRelaunchActor={vi.fn()}
        onRemoveActor={vi.fn()}
        canManageGroups
      />,
    ),
  );
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const editor = () => host.querySelector<HTMLElement>("[data-editor]")!;
const roster = (actors: Actor[]) => act(async () => useGroupStore.setState({ actors }));

it("waits for a disabled member whose terminal still runs", async () => {
  await roster([
    member("lead", "foreman", false),
    member("iron", "peer", false),
    member("idle", "peer", true, false),
  ]);
  expect(editor().dataset.blocked).toBe("actors:setForemanStopFirst");
});

it("waits while a member's state is not known", async () => {
  await roster([member("lead", "foreman", false), member("iron", "peer")]);
  expect(editor().dataset.blocked).toBe("actors:setForemanStopFirst");
});

it("uses refreshed process state without discarding the editing session", async () => {
  for (const running of [true, false]) {
    const actor = member("iron", "peer", running);
    await roster([actor]);
    expect(editor().dataset.running).toBe(String(running));
    await act(async () => editor().querySelector("button")!.click());
    expect(toggle).toHaveBeenLastCalledWith(actor, running);
  }
});

it("withdraws lifecycle controls after removal or replacement under the same ID", async () => {
  expect(editor().dataset.actions).toBe("true");
  await roster([]);
  expect(editor().dataset.actions).toBe("false");
  await roster([{ ...member("iron", "peer", true), generation: "iron-2" }]);
  expect(editor().dataset.actions).toBe("false");
});
