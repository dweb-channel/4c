// @vitest-environment happy-dom

import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { useChetConversation } from "./useChetConversation";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { fetchChetUnattended } from "../../services/api/chet";
import { useModalStore } from "../../stores";
import { ChetWorkspace } from "./ChetWorkspace";
import {
  chetConversationStub,
  chetPanelSettingsProps,
  chetSettingsFormStub,
} from "./chetTestSupport";

vi.mock("../../services/api/chet", async (original) => ({
  ...(await original<typeof import("../../services/api/chet")>()),
  fetchChetUnattended: vi.fn(async () => ({ ok: true, result: { enabled: false, since: null } })),
}));
vi.mock("react-i18next", () => {
  const t = (key: string) => key;
  return { useTranslation: () => ({ t }) };
});
vi.mock("../../services/api/codexVoice", () => ({
  fetchVoicePreferences: vi.fn(async () => ({
    ok: true,
    result: {
      preferences: {
        revision: 0,
        groups: {},
        suppress_viewed: true,
        verbosity: "standard",
        style: "natural",
      },
    },
  })),
  fetchVoiceNotifications: vi.fn(async () => ({
    ok: true,
    result: { messages: [], pending_count: 0, unconfirmed_count: 0 },
  })),
}));
const interrupt = vi.hoisted(() => vi.fn());
vi.mock("../codexVoice/useAnalystSnapshotPolling", () => ({ useAnalystSnapshotPolling: vi.fn() }));
vi.mock("../voice/NativeSessionTerminal", async () => {
  const { useLayoutEffect } = await import("react");
  return {
    NativeSessionTerminal: ({
      isVisible,
      generation,
      onInterruptChange,
    }: import("react").ComponentProps<
      typeof import("../voice/NativeSessionTerminal").NativeSessionTerminal
    >) => {
      useLayoutEffect(() => {
        if (!isVisible || !onInterruptChange) return;
        onInterruptChange({ generation, sendInterrupt: interrupt });
        return () => onInterruptChange(null);
      }, [generation, isVisible, onInterruptChange]);
      return <div data-visible={String(isVisible)}>embedded-analyst-terminal</div>;
    },
  };
});
vi.mock("../codexVoice/CodexVoiceAnalystSettings", () => ({
  CodexVoiceAnalystSettingsFields: () => <div>analyst-settings</div>,
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

afterEach(() => {
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function controller(): CodexVoiceSessionController {
  return {
    audioDeviceSnapshot: null,
    audioRef: createRef<HTMLAudioElement>(),
    phase: "listening",
    call: null,
    analyst: {
      generation: "analyst-1",
      tui_ready: true,
      phase: "ready",
      last_result: "",
      warning: "",
    },
    owned: true,
    checking: false,
    conversation: [],
    notificationPaused: false,
    microphoneMuted: false,
    playbackBlocked: false,
    outputStatus: { queued: 0, blocked: null },
    error: "",
    endNotice: "",
    analystError: "",
    recoveryOwners: [],
    refreshError: "",
    isStarting: false,
    isEngaged: true,
    externalCall: false,
    analystWorking: false,
    startingNewAnalyst: false,
    analystWarning: "",
    preferences: { voice: "cove", inputDeviceId: "", outputDeviceId: "" },
    supportedVoices: ["cove"],
    readiness: {
      analyst_runtime: "codex",
      analyst_runtime_available: true,
      supported_modes: ["assistant", "persona"],
      realtime_credentials_available: true,
    },
    updatePreferences: vi.fn(),
    updateAnalystSnapshot: vi.fn(),
    refresh: vi.fn(async () => undefined),
    start: vi.fn(async () => undefined),
    disconnect: vi.fn(async () => undefined),
    cancelInvestigation: vi.fn(async () => true),
    toggleMicrophone: vi.fn(),
    resumeAudio: vi.fn(async () => undefined),
    startNewAnalyst: vi.fn(async () => true),
    target: { kind: "chet", name: "Chet" },
    idleTarget: { kind: "chet", name: "Chet" },
    switching: null,
    canChooseTarget: true,
    syncUnboundAnalyst: vi.fn(async () => undefined),
    switchTarget: vi.fn(),
    callLog: [],
    launchCount: 0,
    providers: [],
    clearError: vi.fn(),
    clearAnalystError: vi.fn(),
  };
}

function buttonByLabel(host: HTMLElement, label: string): HTMLButtonElement {
  const button = host.querySelector(`button[aria-label="${label}"]`);
  if (!(button instanceof HTMLButtonElement)) throw new Error(`button not found: ${label}`);
  return button;
}

describe("ChetWorkspace settings navigation", () => {
  it.each([true, false])(
    "opens Claude confirmation in Activity even when Chet is stopped (desktop %s)",
    async (desktop) => {
      vi.stubGlobal("matchMedia", () => ({
        matches: desktop,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }));
      const host = document.createElement("div");
      document.body.append(host);
      const root = createRoot(host);
      const voice = { ...controller(), analyst: null };
      const render = async (generation: string | null) => {
        const chet = chetConversationStub({
          lifecycle: "stopped",
          settledLifecycle: "stopped",
          status: {
            generation: null,
            preparing: [],
            queued: [],
            working: [],
            history_write_failed: false,
            owner_busy: false,
            manually_stopped: true,
            start_problem: generation
              ? { code: "claude_workspace_untrusted", workspace: "/tmp/chet" }
              : null,
            confirmation_terminal: !!generation,
            confirmation_generation: generation,
          },
        });
        await act(async () =>
          root.render(
            <ChetWorkspace
              {...chetPanelSettingsProps()}
              isActive
              isDark={false}
              isSmallScreen={!desktop}
              controller={voice}
              chet={chet}
              onOpenSidebar={vi.fn()}
              onLeave={vi.fn()}
            />,
          ),
        );
      };
      await render(null);
      await render("chet-confirm-1");
      const terminal = () =>
        host.querySelector(
          "#codex-voice-analyst-pane [data-chet-confirmation-terminal] [data-visible]",
        );
      expect(terminal()?.getAttribute("data-visible")).toBe("true");
      expect(host.textContent).not.toContain("chet.lifecycle.stoppedTitle");
      expect(host.querySelector("#codex-voice-analyst-pane")?.textContent).toContain(
        "actors:launch",
      );
      expect(host.textContent).not.toContain("chet.startUntrusted");
      expect(
        [...host.querySelectorAll("button")].filter(
          (button) => button.textContent === "actors:launch",
        ),
      ).toHaveLength(1);
      const close = host.querySelector<HTMLButtonElement>(
        desktop
          ? 'button[aria-controls="codex-voice-analyst-pane"]'
          : 'button[aria-controls="codex-voice-conversation-pane"]',
      );
      expect(close).toBeTruthy();
      await act(async () => close!.click());
      await render("chet-confirm-1");
      expect(terminal()?.getAttribute("data-visible")).toBe("false");
      await render("chet-confirm-2");
      expect(terminal()?.getAttribute("data-visible")).toBe("true");
      await render(null);
      expect(terminal()).toBeNull();
      await act(async () => root.unmount());
    },
  );

  it("hides the PTY activity tab and desktop toggle when Chet has no pending confirmation or approval", async () => {
    let desktop = false;
    let changed = () => {};
    vi.stubGlobal("matchMedia", () => ({
      get matches() {
        return desktop;
      },
      addEventListener: (_: string, listener: () => void) => {
        changed = listener;
      },
      removeEventListener: vi.fn(),
    }));
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={controller()}
          chet={chetConversationStub({ lifecycle: "running" })}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
        />,
      ),
    );
    const terminal = host.querySelector("[data-visible]");
    expect(terminal?.getAttribute("data-visible")).toBe("false");
    expect(
      [...host.querySelectorAll('[role="tab"]')].some((tab) => tab.textContent === "chet.activity"),
    ).toBe(false);
    await act(async () => {
      desktop = true;
      changed();
    });
    expect(
      host.querySelector('header button[aria-controls="codex-voice-analyst-pane"]'),
    ).toBeNull();
    expect(host.querySelector("header button[data-group-run-controls]")).not.toBeNull();
    expect(terminal?.getAttribute("data-visible")).toBe("false");
    await act(async () => root.unmount());
  });

  it.each([false, true])(
    "only shows and sends Ctrl+C inside the Activity pane when an approval opens it (structured %s)",
    async (structured) => {
      vi.stubGlobal("matchMedia", () => ({
        matches: true,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }));
      interrupt.mockClear();
      const host = document.createElement("div");
      document.body.append(host);
      const root = createRoot(host);
      const voice = controller();
      voice.analyst = {
        ...voice.analyst!,
        structured,
        permissions: [{ request_id: "perm-1", title: "Approve action", kind: "tool", details: {} }],
      };
      const render = async (generation: string, restart = false, analystWorking = false) => {
        voice.analystWorking = analystWorking;
        const chet = chetConversationStub({
          lifecycle: "running",
          status: {
            generation,
            preparing: [],
            queued: [],
            working: [],
            history_write_failed: false,
            start_problem: null,
            owner_busy: false,
            manually_stopped: false,
            restart_required: restart,
          },
        });
        await act(async () =>
          root.render(
            <ChetWorkspace
              {...chetPanelSettingsProps()}
              isActive
              isDark={false}
              isSmallScreen={false}
              controller={voice}
              chet={chet}
              onOpenSidebar={vi.fn()}
              onLeave={vi.fn()}
            />,
          ),
        );
      };
      await render("analyst-1", false, true);
      const toggle = buttonByLabel(host, "codexVoiceShowAnalyst");
      // While Activity is closed, no disabled Ctrl+C clutters the chat pane, and the composer stop button stays available.
      expect(host.querySelector("[data-chet-interrupt]")).toBeNull();
      expect(host.querySelector("[data-chet-working]")).toBeNull();
      expect(host.querySelector("[data-chet-stop-work]")).not.toBeNull();

      await act(async () => toggle.click());
      const signal = host.querySelector<HTMLButtonElement>(
        "#codex-voice-analyst-pane [data-chet-interrupt]",
      )!;
      expect(signal).not.toBeNull();
      expect(signal.disabled).toBe(false);
      await act(async () => signal.click());
      expect(interrupt).toHaveBeenCalledOnce();

      await render("another-generation");
      expect(host.querySelector("[data-chet-interrupt]")).toBeNull();
      await render("analyst-1", true);
      expect(host.querySelector("[data-chet-interrupt]")).toBeNull();
      await render("analyst-1");
      expect(
        host.querySelector<HTMLButtonElement>("#codex-voice-analyst-pane [data-chet-interrupt]")
          ?.disabled,
      ).toBe(false);
      await act(async () => toggle.click());
      expect(host.querySelector("[data-chet-interrupt]")).toBeNull();
      expect(voice.cancelInvestigation).not.toHaveBeenCalled();
      await act(async () => root.unmount());
    },
  );

  // The layout selects the close gesture. Both lifecycles use the same editor.
  it.each([
    ["running", true],
    ["stopped", false],
  ] as const)(
    "edits a %s Chet directly and drops an unsaved draft on close (desktop %s)",
    async (lifecycle, desktop) => {
      vi.stubGlobal("matchMedia", () => ({
        matches: desktop,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }));
      const host = document.createElement("div");
      document.body.append(host);
      const root = createRoot(host);
      const voice = controller();
      const onLeave = vi.fn();
      const onSettingsActiveChange = vi.fn();
      const form = chetSettingsFormStub({ hasChanges: true });
      await act(async () =>
        root.render(
          <ChetWorkspace
            settingsForm={form}
            onSettingsActiveChange={onSettingsActiveChange}
            isActive
            isDark={false}
            isSmallScreen={false}
            controller={voice}
            chet={chetConversationStub({ lifecycle })}
            onOpenSidebar={vi.fn()}
            onLeave={onLeave}
          />,
        ),
      );
      const edit = host.querySelector<HTMLButtonElement>(
        "[data-chet-analyst-footer] [data-chet-edit-key]",
      )!;
      expect(edit).not.toBeNull();
      expect(edit.textContent).toContain("common:edit");
      expect(document.querySelector("[data-lcd-menu]:not([hidden])")).toBeNull();
      const nextFrame = () =>
        new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
      await nextFrame();
      edit.focus();
      await act(async () => edit.click());
      await nextFrame();
      expect(document.querySelector("[data-chet-edit]")).not.toBeNull();
      expect(onSettingsActiveChange).toHaveBeenLastCalledWith(true);
      // No global settings page opens any more.
      expect(useModalStore.getState().modals.settings).toBeFalsy();

      const close = document.querySelector<HTMLButtonElement>(
        '[role="dialog"] button[aria-label="common:close"]',
      );
      if (!close) throw new Error("dialog close missing");
      await act(async () => {
        if (desktop)
          document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        else close.click();
      });
      await nextFrame();
      expect(document.activeElement).toBe(edit);
      expect(form.discard).toHaveBeenCalledOnce();
      expect(document.querySelector("[data-chet-edit]")).toBeNull();
      expect(onSettingsActiveChange).toHaveBeenLastCalledWith(false);
      expect(voice.start).not.toHaveBeenCalled();
      expect(voice.disconnect).not.toHaveBeenCalled();
      expect(onLeave).not.toHaveBeenCalled();
      await act(async () => root.unmount());
    },
  );
});

it("shows a saved unattended copy again after turning the mode off and reopening history", async () => {
  const createdAt = "2026-11-01T10:00:00Z";
  const copyText = "Please check the release notes.";
  const history = {
    records: [
      {
        kind: "group_input",
        id: "copy-1",
        created_at: createdAt,
        input: {
          group_id: "g1",
          group_generation: "generation",
          event_id: "source-1",
          sender: { kind: "actor", actor_id: "peer" },
        },
      },
    ],
    after: "1",
    sources: {
      "copy-1": {
        status: "available",
        group_title: "Release",
        sender_title: "Peer",
        text: copyText,
        sent_at: createdAt,
        has_attachments: false,
        truncated: false,
        reply_event_id: null,
        copy: true,
      },
    },
  };
  vi.mocked(fetchChetUnattended)
    .mockResolvedValueOnce({ ok: true, result: { enabled: true, since: "2026-11-01T09:00:00Z" } })
    .mockResolvedValueOnce({ ok: true, result: { enabled: false, since: null } });
  const reads: boolean[] = [];
  let unattendedEnabled = true;
  const respond = (result: unknown) => new Response(JSON.stringify({ ok: true, result }));
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const path = new URL(String(input), "http://localhost").pathname;
    if (path === "/api/v1/chet/status") {
      return respond({
        generation: null,
        preparing: [],
        queued: [],
        working: [],
        history_write_failed: false,
        start_problem: null,
      });
    }
    if (path === "/api/v1/chet/history") {
      reads.push(unattendedEnabled);
      return respond(history);
    }
    if (path === "/api/v1/chet/unattended" && init?.method === "PUT") {
      expect(init.body).toBe(JSON.stringify({ enabled: false }));
      unattendedEnabled = false;
      return respond({ unattended: { enabled: false } });
    }
    throw new Error(`Unexpected request: ${path}`);
  });

  const voice = controller();
  function Panel() {
    const chet = useChetConversation({ enabled: true, open: true });
    return (
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voice}
        chet={chet}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />
    );
  }

  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const openHistory = async () => {
    await act(async () => root.render(<Panel />));
    await act(async () => vi.advanceTimersByTimeAsync(0));
    const quote = host.querySelector('[data-chet-group-message="available"]');
    expect(quote?.textContent).toContain(copyText);
    expect(quote?.textContent).toContain("chet.groupMessageCopy");
    return host.querySelector<HTMLInputElement>(
      '[role="switch"][aria-label="modals:chet.unattended"]',
    )!;
  };

  vi.useFakeTimers();
  try {
    const toggle = await openHistory();
    expect(toggle.checked).toBe(true);
    await act(async () => toggle.click());
    expect(toggle.checked).toBe(false);
    expect(unattendedEnabled).toBe(false);
    // Remount so the second view depends on a fresh history response.
    await act(async () => root.render(null));
    expect((await openHistory()).checked).toBe(false);
    expect(reads).toEqual([true, false]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.useRealTimers();
  }
});

it("opens GOALS/SOUL/MEMORY in the right side panel and keeps it mutually exclusive with timers", async () => {
  vi.stubGlobal("matchMedia", () => ({
    matches: true,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const chet = chetConversationStub({
    lifecycle: "running",
    personal: {
      data: {
        files: [
          { file: "goals", text: "- [ ] Ship side panel\n", revision: "r1", has_secret: false },
          { file: "soul", text: "Direct and concise.\n", revision: "r2", has_secret: false },
          { file: "memory", text: "Prefers right panel.\n", revision: "r3", has_secret: false },
        ],
        goals: [{ text: "Ship side panel", done: false, line: 0, notes: [] }],
        changes: [],
        proactive: { enabled: false, interval_minutes: 60, max_nudges: 1 },
        checked_at: null,
      },
      failed: false,
      busy: false,
      following: false,
      refresh: vi.fn(async () => {}),
      saveFile: vi.fn(async () => ""),
      editFile: vi.fn(async () => ""),
      setProactive: vi.fn(async () => ""),
      restore: vi.fn(async () => ""),
    } as unknown as ReturnType<typeof chetConversationStub>["personal"],
  });

  try {
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={controller()}
          chet={chet}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
        />,
      ),
    );
    expect(host.querySelector("[data-chet-focus-bar]")).toBeNull();
    expect(host.querySelector("[data-chet-personal-panel]")).toBeNull();

    const personalBtn = host.querySelector<HTMLButtonElement>("[data-chet-personal-toggle]")!;
    const timersBtn = host.querySelector<HTMLButtonElement>("[data-chet-timers-toggle]")!;
    expect(personalBtn).not.toBeNull();

    await act(async () => personalBtn.click());
    expect(host.querySelector("[data-chet-personal-panel]")).not.toBeNull();
    expect(host.querySelector('[data-chet-personal="goals"]')).not.toBeNull();
    expect(host.querySelector("[data-chet-timers]")).toBeNull();

    const openMemory = () =>
      act(async () => host.querySelectorAll<HTMLElement>('[role="tab"]')[2].click());
    const memory = () => host.querySelector<HTMLTextAreaElement>('[data-chet-file="memory"]')!;
    await openMemory();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        memory(),
        "Typed, not saved",
      );
      memory().dispatchEvent(new Event("input", { bubbles: true }));
    });

    await act(async () => timersBtn.click());
    expect(host.querySelector("[data-chet-personal-panel]")).toBeNull();
    expect(host.querySelector("[data-chet-timers]")).not.toBeNull();

    // Follow-up settings open in place, also while following up is off.
    const settings = () =>
      host.querySelector("[data-chet-follow-up]")?.closest("[data-smooth-disclosure]");
    expect(settings()?.getAttribute("data-smooth-disclosure")).toBe("closed");
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-chet-timers] [data-timer] button")!.click(),
    );
    expect(settings()?.getAttribute("data-smooth-disclosure")).toBe("open");

    // Text typed before leaving the panel is still there.
    await act(async () => personalBtn.click());
    await openMemory();
    expect(memory().value).toBe("Typed, not saved");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
