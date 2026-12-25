// @vitest-environment happy-dom
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { GroupMeta } from "./types";
import type { ChatTab } from "./pages/chat";
import {
  useComposerStore,
  useFormStore,
  useGroupStore,
  useModalStore,
  useObservabilityStore,
  useUIStore,
} from "./stores";
import { groupViewCache } from "./stores/groupStoreCore";
import { useChetsStore } from "./stores/useChetsStore";
import { useWorkspaceNavigation } from "./stores/workspaceNavigation";
import { clearAuthToken } from "./services/api/base";
import i18n, { i18nReady } from "./i18n";

const noop = vi.hoisted(() => () => {});
const refreshWebAccessSession = vi.hoisted(() => async () => true);
const chetOpenHistory = vi.hoisted(() => [] as boolean[]);
const chetUnreadState = vi.hoisted(() => ({ unread: false }));

vi.mock("./features/chet/useChetSession", async () => {
  const { useEffect } = await import("react");
  const { chetConversationStub, chetSettingsFormStub } =
    await import("./features/chet/chetTestSupport");
  const { voiceController } = await import("./features/codexVoice/voiceControllerTestSupport");
  return {
    useChetSession: ({ open }: { enabled: boolean; open: boolean }) => {
      useEffect(() => {
        chetOpenHistory.push(open);
        if (open) chetUnreadState.unread = false;
      }, [open]);
      return {
        controller: voiceController(),
        analystSettings: chetSettingsFormStub(),
        setAnalystSettingsActive: noop,
        chet: chetConversationStub({ lifecycle: "running", unread: chetUnreadState.unread }),
        attachedGroupContext: null,
        dismissGroupContext: noop,
      };
    },
  };
});

vi.mock("./features/connect/ConnectRemotePanel", () => ({
  ConnectRemotePanel: (props: { voiceMenuKey?: ReactNode; voiceStatusBar?: ReactNode }) => (
    <section aria-label="Remote Group">
      {props.voiceMenuKey}
      {props.voiceStatusBar}
    </section>
  ),
}));
vi.mock("./features/connect/GroupConnectionsControl", () => ({
  GroupConnectionsControl: () => null,
}));
vi.mock("./hooks/useAppChrome", () => ({
  useAppChrome: () => ({
    canManageGroups: true,
    webModeKnown: true,
    ccccHome: "",
    fetchDirSuggestions: noop,
    refreshWebAccessSession,
  }),
}));
vi.mock("./hooks/useSSE", () => ({
  useSSE: () => ({ connectStream: noop, fetchContext: noop, cleanup: noop }),
}));
vi.mock("./hooks/useGlobalEvents", () => ({ useGlobalEvents: noop }));
vi.mock("./features/codexVoice/VoiceMenuKey", () => ({ VoiceMenuKey: () => null }));
vi.mock("./features/codexVoice/VoiceStatusBar", () => ({ VoiceStatusBar: () => null }));
vi.mock("./features/codexVoice/CodexVoiceShellSurfaces", () => ({
  CodexVoiceOverlays: () => null,
  CodexVoiceCallSurface: ({ children }: { children: ReactNode }) => <>{children}</>,
}));
vi.mock("./features/codexVoice/useVoiceViewedMessages", () => ({ useVoiceViewedMessages: noop }));
vi.mock("./features/chet/ChetWorkspace", () => ({
  ChetWorkspace: ({ isActive }: { isActive: boolean }) =>
    isActive ? <section data-chet-workspace="default" /> : null,
}));
vi.mock("./components/layout/AppHeader", () => ({ AppHeader: () => <header data-local-header /> }));
vi.mock("./pages/chat", () => ({
  ChatTab: ({ selectedGroupId }: ComponentProps<typeof ChatTab>) => (
    <section data-local-workspace={selectedGroupId} />
  ),
}));
vi.mock("@xterm/xterm", () => ({ Terminal: class {} }));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("./components/headless/HeadlessRuntimePanel", () => ({ HeadlessRuntimePanel: () => null }));
vi.mock("./components/headless/ActorAcpControls", () => ({ ActorAcpControls: () => null }));

import App from "./App";

const GROUP_A = "g_local_alpha";
let host: HTMLDivElement;
let root: Root;

function jsonResponse(result: unknown): Response {
  return new Response(JSON.stringify({ ok: true, result }), {
    headers: { "Content-Type": "application/json" },
  });
}

async function settle() {
  for (let round = 0; round < 6; round += 1) {
    await act(async () => new Promise((resolve) => window.setTimeout(resolve, 0)));
  }
}

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  await i18nReady;
  await i18n.changeLanguage("en");
  window.history.replaceState(null, "", "/ui/");
  localStorage.clear();
  clearAuthToken();
  groupViewCache.clear();
  chetOpenHistory.length = 0;
  chetUnreadState.unread = false;
  useGroupStore.setState(useGroupStore.getInitialState(), true);
  useUIStore.setState(useUIStore.getInitialState(), true);
  useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  useModalStore.setState(useModalStore.getInitialState(), true);
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  useFormStore.setState(useFormStore.getInitialState(), true);
  useObservabilityStore.setState({ loaded: true });
  useChetsStore.setState(useChetsStore.getInitialState(), true);
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  useGroupStore.setState({
    groups: [{ group_id: GROUP_A, title: "Alpha", state: "active", running: true } as GroupMeta],
    selectedGroupId: GROUP_A,
    loadGroup: vi.fn(async () => {}),
    closeChatWindow: vi.fn(),
  });

  const expiresAt = new Date(Date.now() + 60 * 60 * 1000).toISOString();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.includes("/api/v1/connect")) {
        return jsonResponse({
          account_label: "user@example.com",
          group_connections: null,
          connect: {
            account_origin: "https://connect.test",
            device_id: "dev-local",
            instance_id: "inst-local",
            directory: {
              account_id: "acc-1",
              expires_at: expiresAt,
              instances: [
                {
                  instance_id: "inst-local",
                  device_id: "dev-local",
                  display_name: "Local",
                  public_origin: "https://local.test",
                },
                {
                  instance_id: "inst-remote",
                  device_id: "dev-remote",
                  display_name: "Studio",
                  public_origin: "https://studio.test",
                },
              ],
            },
          },
        });
      }
      if (url.includes("/api/v1/chets")) return jsonResponse({ chets: [] });
      if (url.includes("/api/v1/chet/unattended")) {
        return jsonResponse({ enabled: false, since: null });
      }
      return jsonResponse({ groups: [] });
    }),
  );

  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  groupViewCache.clear();
  vi.unstubAllGlobals();
});

it("closes Chet when a remote Connect instance is selected, and reopens cleanly on return", async () => {
  await act(async () => root.render(<App />));
  await settle();

  const chetRowButton = () =>
    host.querySelector<HTMLButtonElement>('[data-sidebar-chet-id="default"] button[title]');
  const localGroupButton = () =>
    host.querySelector<HTMLButtonElement>('[data-sidebar-group-row] button[role="button"]');
  const connectToggle = () =>
    host.querySelector<HTMLButtonElement>("[data-connect-sidebar] button[aria-controls]");
  const remoteInstanceButton = () =>
    host.querySelector<HTMLButtonElement>("[data-connect-sidebar] button[title]");

  // 1. Open Chet from the sidebar.
  await act(async () => chetRowButton()!.click());
  await settle();
  expect(host.querySelector('[data-chet-workspace="default"]')).not.toBeNull();
  expect(chetRowButton()!.getAttribute("aria-current")).toBe("page");
  expect(useChetsStore.getState().active).toBe(true);
  expect(chetOpenHistory.at(-1)).toBe(true);

  // 2. Expand CCCC Connect and select the remote instance while Chet is open.
  await act(async () => connectToggle()!.click());
  await settle();
  await act(async () => remoteInstanceButton()!.click());
  await settle();

  expect(host.querySelector('[aria-label="Remote Group"]')).not.toBeNull();
  expect(remoteInstanceButton()!.getAttribute("aria-current")).toBe("page");
  // Chet must be closed: no double selection in the sidebar, and Chet session open=false.
  expect(chetRowButton()!.getAttribute("aria-current")).toBeNull();
  expect(host.querySelectorAll('aside [aria-current="page"]')).toHaveLength(1);
  expect(useChetsStore.getState().active).toBe(false);
  expect(chetOpenHistory.at(-1)).toBe(false);
  expect(window.location.search).not.toContain("chet=");

  // 3. Return to the local Group: Chet stays closed.
  await act(async () => localGroupButton()!.click());
  await settle();
  expect(host.querySelector('[aria-label="Remote Group"]')).toBeNull();
  expect(host.querySelector('[data-chet-workspace="default"]')).toBeNull();
  expect(localGroupButton()!.getAttribute("aria-current")).toBe("page");
  expect(chetRowButton()!.getAttribute("aria-current")).toBeNull();
  expect(useChetsStore.getState().active).toBe(false);

  // 4. Open Chet again from the local Group, then switch straight to remote and back to Chet.
  await act(async () => chetRowButton()!.click());
  await settle();
  expect(host.querySelector('[data-chet-workspace="default"]')).not.toBeNull();
  expect(chetRowButton()!.getAttribute("aria-current")).toBe("page");

  await act(async () => remoteInstanceButton()!.click());
  await settle();
  expect(host.querySelector('[aria-label="Remote Group"]')).not.toBeNull();
  expect(chetRowButton()!.getAttribute("aria-current")).toBeNull();

  await act(async () => chetRowButton()!.click());
  await settle();
  expect(host.querySelector('[aria-label="Remote Group"]')).toBeNull();
  expect(host.querySelector('[data-chet-workspace="default"]')).not.toBeNull();
  expect(chetRowButton()!.getAttribute("aria-current")).toBe("page");
  expect(host.querySelectorAll('aside [aria-current="page"]')).toHaveLength(1);
});
