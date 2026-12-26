// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { FurtherChet } from "../../services/api/chets";
import { DEFAULT_CHET_CONTROL_KEY, useChetsStore } from "../../stores/useChetsStore";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import { voiceController } from "../../features/codexVoice/voiceControllerTestSupport";
import { chetConversationStub } from "../../features/chet/chetTestSupport";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

import { ChetSidebarSection } from "./ChetSidebarSection";

const ops: FurtherChet = {
  id: "ops",
  name: "Ops",
  folder: "/home/chets/ops",
  runtime: "codex",
  created_at: "2026-01-01T00:00:00Z",
};

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  useChetsStore.setState({
    chets: [ops],
    loaded: true,
    active: false,
    summaries: {},
    controls: {},
  });
  useUnattendedStore.setState({
    unattended: { enabled: false, since: null },
    saving: false,
    error: "",
    refresh: vi.fn().mockResolvedValue(undefined),
  });
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

function makeVoice(overrides: Partial<CodexVoiceShellState> = {}): CodexVoiceShellState {
  return {
    controller: voiceController(),
    chet: chetConversationStub({ lifecycle: "running" }),
    canManageChets: true,
    furtherChets: [ops],
    chetPanelOpen: false,
    detailsOpen: false,
    openFurtherId: null,
    openChet: vi.fn(),
    openDetails: vi.fn(),
    closeDetails: vi.fn(),
    callPanelOpen: false,
    openCallPanel: vi.fn(),
    closeCallPanel: vi.fn(),
    ...overrides,
  } as unknown as CodexVoiceShellState;
}

describe("ChetSidebarSection", () => {
  it("renders default and added Chets with status states, create button, and row menu actions", async () => {
    const onSelect = vi.fn();
    const editOps = vi.fn();
    const startOps = vi.fn();
    useUnattendedStore.setState({ unattended: { enabled: true, since: null } });
    useChetsStore.setState({
      summaries: { ops: { working: false, attention: false, unread: true, dim: "stopped" } },
      controls: {
        ops: {
          lifecycle: "stopped",
          busy: false,
          starting: false,
          stopping: false,
          restarting: false,
          callEngaged: false,
          restartRequired: false,
          analystWorking: false,
          hasSession: false,
          hasAnalyst: false,
          start: startOps,
          stop: vi.fn(),
          restart: vi.fn(),
          newSession: vi.fn(),
          edit: editOps,
        },
      },
    });

    await act(async () =>
      root.render(
        <ChetSidebarSection
          voice={makeVoice({ chetPanelOpen: true, openFurtherId: "ops" })}
          isCollapsed={false}
          isDark={false}
          onSelectChet={onSelect}
        />,
      ),
    );

    expect(host.querySelector("[data-sidebar-chet-create]")).not.toBeNull();
    const defaultRow = host.querySelector('[data-sidebar-chet-id="default"]')!;
    expect(defaultRow.textContent).toContain("Chet");
    expect(defaultRow.textContent).toContain("modals:chet.unattendedOn");

    const opsRow = host.querySelector('[data-sidebar-chet-id="ops"]')!;
    expect(opsRow.querySelector('[aria-current="page"]')).not.toBeNull();
    expect(opsRow.textContent).toContain("actors:stopped");
    expect(opsRow.querySelector("[data-chet-unread]")).not.toBeNull();

    // Clicking a row switches to that Chet.
    await act(async () => defaultRow.querySelector("button")!.click());
    expect(onSelect).toHaveBeenCalledWith(null);

    // Open Ops row menu and trigger launch and edit actions.
    const menuTrigger = opsRow.querySelector<HTMLButtonElement>('button[aria-haspopup="menu"]')!;
    await act(async () => menuTrigger.click());
    const menuItems = Array.from(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
    expect(menuItems.map((b) => b.textContent)).toContain("actors:launch");
    expect(menuItems.map((b) => b.textContent)).toContain("modals:chet.edit.menu");
    await act(async () => menuItems.find((b) => b.textContent === "actors:launch")!.click());
    expect(startOps).toHaveBeenCalledOnce();

    await act(async () => menuTrigger.click());
    const editBtn = Array.from(
      document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
    ).find((b) => b.textContent === "modals:chet.edit.menu")!;
    await act(async () => editBtn.click());
    expect(editOps).toHaveBeenCalledOnce();
  });

  it("hides create button and extra Chets when user cannot manage multiple Chets", async () => {
    await act(async () =>
      root.render(
        <ChetSidebarSection
          voice={makeVoice({ canManageChets: false, furtherChets: [] })}
          isCollapsed={false}
          isDark={false}
          onSelectChet={vi.fn()}
        />,
      ),
    );

    expect(host.querySelector("[data-sidebar-chet-create]")).toBeNull();
    expect(host.querySelectorAll("[data-sidebar-chet-row]")).toHaveLength(1);
    expect(host.querySelector('[data-sidebar-chet-id="default"]')).not.toBeNull();
  });

  it("distinguishes default Chet avatar from added Chet initials with working and stopped states when collapsed", async () => {
    const weekly: FurtherChet = {
      id: "weekly",
      name: "周报整理",
      folder: "/home/chets/weekly",
      runtime: "codex",
      created_at: "2026-01-02T00:00:00Z",
    };
    useChetsStore.setState({
      chets: [ops, weekly],
      summaries: {
        ops: { working: true, attention: false, unread: true, dim: null },
        weekly: { working: false, attention: false, unread: false, dim: "stopped" },
      },
      controls: {
        [DEFAULT_CHET_CONTROL_KEY]: {
          lifecycle: "running",
          busy: false,
          starting: false,
          stopping: false,
          restarting: false,
          callEngaged: false,
          restartRequired: false,
          analystWorking: false,
          hasSession: true,
          hasAnalyst: true,
          start: vi.fn(),
          stop: vi.fn(),
          restart: vi.fn(),
          newSession: vi.fn(),
          edit: vi.fn(),
        },
      },
    });
    const onSelect = vi.fn();
    await act(async () =>
      root.render(
        <ChetSidebarSection
          voice={makeVoice({
            furtherChets: [ops, weekly],
            chetPanelOpen: true,
            openFurtherId: null,
          })}
          isCollapsed
          isDark
          onSelectChet={onSelect}
        />,
      ),
    );

    const collapsedRows = host.querySelectorAll<HTMLButtonElement>(
      '[data-sidebar-chet-row="collapsed"]',
    );
    expect(collapsedRows).toHaveLength(3);
    // Default Chet keeps its pixel avatar and active indicator.
    expect(collapsedRows[0].getAttribute("aria-current")).toBe("page");
    expect(collapsedRows[0].querySelector("[data-chet-head]")).not.toBeNull();
    expect(collapsedRows[0].querySelector("[data-sidebar-chet-initial]")).toBeNull();
    // Working added Chet renders its uppercase initial plus working pulse and unread dot.
    expect(collapsedRows[1].querySelector("[data-sidebar-chet-initial]")?.textContent).toBe("O");
    expect(collapsedRows[1].querySelector("[data-chet-working]")).not.toBeNull();
    expect(collapsedRows[1].querySelector("[data-chet-unread]")).not.toBeNull();
    // Stopped added Chet renders its CJK initial in dimmed style.
    const weeklyInitial = collapsedRows[2].querySelector("[data-sidebar-chet-initial]");
    expect(weeklyInitial?.textContent).toBe("周");
    expect(weeklyInitial?.className).toContain("opacity-[0.45]");
    expect(collapsedRows[2].querySelector("[data-chet-working]")).toBeNull();

    await act(async () => collapsedRows[1].click());
    expect(onSelect).toHaveBeenCalledWith("ops");
  });

  it("does not mark a running Chet as needing attention after settings automatically rolled back", async () => {
    const voice = makeVoice();
    voice.controller.analyst = {
      generation: "g-restored",
      phase: "ready",
      tui_ready: false,
      structured: true,
      last_result: "",
      warning: "analyst_configuration_rollback",
    } as never;
    await act(async () =>
      root.render(
        <ChetSidebarSection voice={voice} isCollapsed={false} isDark onSelectChet={vi.fn()} />,
      ),
    );
    const row = host.querySelector('[data-sidebar-chet-id="default"]')!;
    expect(row.textContent).not.toContain("layout:codexVoiceAttention");
    expect(row.querySelector("[data-chet-head]")).not.toBeNull();
  });

  it("still marks a stopped Chet as needing attention when restoration failed with a start problem", async () => {
    const voice = makeVoice();
    voice.chet = {
      ...voice.chet,
      lifecycle: "stopped",
      status: {
        generation: null,
        preparing: [],
        queued: [],
        working: [],
        history_write_failed: false,
        start_problem: { code: "start_failed" },
        owner_busy: false,
        manually_stopped: false,
        restart_required: false,
      },
    };
    await act(async () =>
      root.render(
        <ChetSidebarSection voice={voice} isCollapsed={false} isDark onSelectChet={vi.fn()} />,
      ),
    );
    const row = host.querySelector('[data-sidebar-chet-id="default"]')!;
    expect(row.textContent).toContain("layout:codexVoiceAttention");
    expect(row.querySelector("[data-chet-head]")).toBeNull();
  });

  it("shows working state via animated ChetHead without rendering a second status text line", async () => {
    useChetsStore.setState({
      summaries: { ops: { working: true, attention: false, unread: false, dim: null } },
    });
    await act(async () =>
      root.render(
        <ChetSidebarSection
          voice={makeVoice()}
          isCollapsed={false}
          isDark
          onSelectChet={vi.fn()}
        />,
      ),
    );
    const opsRow = host.querySelector('[data-sidebar-chet-id="ops"]')!;
    const head = opsRow.querySelector("[data-chet-head]");
    expect(head?.getAttribute("data-chet-head")).toBe("working");
    expect(head?.querySelector('[data-frame="blink"]')).not.toBeNull();
    expect(head?.querySelector('[data-frame="wink"]')).not.toBeNull();
    expect(opsRow.querySelector("[data-chet-status-line]")).toBeNull();
    expect(opsRow.querySelector("button")?.getAttribute("title")).toContain(
      "modals:chet.state.working",
    );
  });
});
