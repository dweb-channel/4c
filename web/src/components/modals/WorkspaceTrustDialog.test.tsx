// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useUIStore } from "../../stores";
import type { Actor, GroupDoc } from "../../types";
import { WorkspaceTrustDialog } from "./WorkspaceTrustDialog";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts?.name ? `${key}:${String(opts.name)}` : key,
  }),
}));

vi.mock("../../features/voice/NativeSessionTerminal", () => ({
  NativeSessionTerminal: ({
    generation,
    scopeId,
    buildWebSocketUrl,
  }: {
    generation: string;
    scopeId: string;
    buildWebSocketUrl: (query: string) => string;
  }) => (
    <div
      data-mock-trust-terminal={generation}
      data-scope={scopeId}
      data-ws={buildWebSocketUrl("mode=control")}
    />
  ),
}));

const baseActor = (overrides: Partial<Actor> = {}): Actor =>
  ({
    id: "claude-1",
    title: "Claude",
    runtime: "claude",
    running: true,
    enabled: true,
    runtime_confirmation_required: true,
    ...overrides,
  }) as Actor;

const baseGroupDoc = {
  group_id: "g_demo",
  title: "Demo",
  active_scope_key: "main",
  scopes: [{ scope_key: "main", url: "/Users/dev/work/demo-repo", label: "demo-repo" }],
} as GroupDoc;

describe("WorkspaceTrustDialog", () => {
  const host = document.createElement("div");
  let root: Root;
  const previousUI = useUIStore.getState();

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    root = createRoot(host);
    useUIStore.setState({
      ...previousUI,
      activeTab: "chat",
      chatSessions: {
        g_demo: {
          ...(previousUI.chatSessions.g_demo ?? {}),
          workView: "messages",
        } as (typeof previousUI.chatSessions)[string],
      },
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    useUIStore.setState(previousUI, true);
  });

  it("opens in place with workspace path and auto-closes once confirmation finishes", async () => {
    await act(async () =>
      root.render(
        <WorkspaceTrustDialog
          groupId="g_demo"
          groupDoc={baseGroupDoc}
          actors={[baseActor()]}
          isDark
        />,
      ),
    );

    expect(document.body.querySelector("[data-workspace-trust-path]")?.textContent).toBe(
      "/Users/dev/work/demo-repo",
    );
    const term = document.body.querySelector("[data-mock-trust-terminal='claude-1']");
    expect(term?.getAttribute("data-ws")).toContain("/api/v1/groups/g_demo/actors/claude-1/term");

    // 确认完成后后端将 runtime_confirmation_required 置为 false，弹窗自动关闭。
    await act(async () =>
      root.render(
        <WorkspaceTrustDialog
          groupId="g_demo"
          groupDoc={baseGroupDoc}
          actors={[baseActor({ runtime_confirmation_required: false })]}
          isDark
        />,
      ),
    );

    expect(document.body.querySelector("[data-workspace-trust-terminal]")).toBeNull();
  });

  it("defers when user is already viewing the terminal surface or in read-only mode", async () => {
    useUIStore.setState((state) => ({
      chatSessions: {
        ...state.chatSessions,
        g_demo: {
          ...(state.chatSessions.g_demo ?? {}),
          workView: "terminals",
        } as (typeof state.chatSessions)[string],
      },
    }));

    await act(async () =>
      root.render(
        <WorkspaceTrustDialog
          groupId="g_demo"
          groupDoc={baseGroupDoc}
          actors={[baseActor()]}
          isDark={false}
        />,
      ),
    );
    expect(document.body.querySelector("[data-workspace-trust-terminal]")).toBeNull();

    await act(async () => {
      useUIStore.setState((state) => ({
        chatSessions: {
          ...state.chatSessions,
          g_demo: {
            ...(state.chatSessions.g_demo ?? {}),
            workView: "messages",
          } as (typeof state.chatSessions)[string],
        },
      }));
    });

    await act(async () =>
      root.render(
        <WorkspaceTrustDialog
          groupId="g_demo"
          groupDoc={baseGroupDoc}
          actors={[baseActor()]}
          isDark={false}
          readOnly
        />,
      ),
    );
    expect(document.body.querySelector("[data-workspace-trust-terminal]")).toBeNull();
  });

  it("stays dismissed for the same pending round when user chooses Later", async () => {
    await act(async () =>
      root.render(
        <WorkspaceTrustDialog
          groupId="g_demo"
          groupDoc={baseGroupDoc}
          actors={[baseActor()]}
          isDark
        />,
      ),
    );

    const laterBtn = [...document.body.querySelectorAll("button")].find((btn) =>
      btn.textContent?.includes("modals:workspaceTrust.later"),
    );
    expect(laterBtn).toBeTruthy();

    await act(async () => {
      laterBtn?.click();
    });
    expect(document.body.querySelector("[data-workspace-trust-terminal]")).toBeNull();
  });
});
