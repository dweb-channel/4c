// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useModalStore } from "../../stores/useModalStore";
import { ACTIVE_TOOL_STUCK_MS, QUIET_MS } from "../../features/turnActivity/threshold";
import type { InlineLiveActorTurn } from "./inlineLiveTurnModel";
import { InlineTurnReportButton } from "./InlineTurnReportButton";

const mockT = (key: string) => key;
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: mockT, i18n: { language: "en" } }),
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

function makeTurn(overrides: Partial<InlineLiveActorTurn> = {}): InlineLiveActorTurn {
  return {
    actorId: "private-actor-id",
    actorLabel: "Secret Actor Name",
    groupId: "g_private",
    turnEventId: "t1",
    mode: "structured",
    phase: "working",
    runtime: "antigravity",
    startedAtMs: Date.now() - 20 * 60_000,
    lastActivityAtMs: Date.now() - 10_000,
    cancelTarget: { generation: "gen1", turnId: "turn1" },
    activeTool: null,
    toolSteps: [],
    timelineSteps: [],
    planSteps: [],
    narrativeBlocks: [],
    delegations: [],
    needsTerminalFallback: false,
    ...overrides,
  } as InlineLiveActorTurn;
}

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useModalStore.setState({
    bugReportPrefill: null,
    modals: { ...useModalStore.getState().modals, bugReport: false },
  });
});

describe("InlineTurnReportButton", () => {
  it("stays hidden for healthy turns, scheduled timers, and active tools below the 15m stuck threshold", async () => {
    const now = Date.now();
    const cases: InlineLiveActorTurn[] = [
      makeTurn({ lastActivityAtMs: now - 30_000 }),
      makeTurn({
        lastActivityAtMs: now - ACTIVE_TOOL_STUCK_MS - 60_000,
        activeTool: {
          id: "s1",
          kind: "tool",
          status: "running",
          toolName: "schedule",
          summary: "Run schedule",
        } as InlineLiveActorTurn["activeTool"],
      }),
      makeTurn({
        lastActivityAtMs: now - QUIET_MS - 60_000,
        activeTool: {
          id: "c1",
          kind: "command",
          status: "running",
          toolName: "run_command",
          summary: "Run cargo test",
          command: "cargo test --secret-flag",
        } as InlineLiveActorTurn["activeTool"],
      }),
    ];

    for (const turn of cases) {
      await act(async () => root.render(<InlineTurnReportButton turn={turn} />));
      expect(host.querySelector("[data-inline-live-report-bug]")).toBeNull();
    }
  });

  it("appears for stuck background tools and error turns, opening BugReportModal with redacted prefill", async () => {
    const now = Date.now();
    const stuckTurn = makeTurn({
      lastActivityAtMs: now - ACTIVE_TOOL_STUCK_MS - 120_000,
      activeTool: {
        id: "c1",
        kind: "command",
        status: "running",
        toolName: "run_command",
        summary: "Run psql postgres://secret",
        command: "psql postgres://user:pass@10.0.0.1/prod",
      } as InlineLiveActorTurn["activeTool"],
    });

    await act(async () => root.render(<InlineTurnReportButton turn={stuckTurn} />));
    const btn = host.querySelector<HTMLButtonElement>("[data-inline-live-report-bug]")!;
    expect(btn).not.toBeNull();

    await act(async () => btn.click());
    const state = useModalStore.getState();
    expect(state.modals.bugReport).toBe(true);
    expect(state.bugReportPrefill?.title).toBe(
      "Agent turn appears stuck waiting on background tool (antigravity)",
    );
    const desc = state.bugReportPrefill?.description || "";
    expect(desc).toContain("Runtime: antigravity (structured)");
    expect(desc).toContain("Active wait: background tool (command)");
    // Never leaks actor name, raw command, or private credentials
    expect(desc).not.toContain("Secret Actor Name");
    expect(desc).not.toContain("psql");
    expect(desc).not.toContain("10.0.0.1");

    // Read-only views never render the report shortcut even on error turns
    await act(async () =>
      root.render(<InlineTurnReportButton turn={makeTurn({ phase: "error" })} readOnly />),
    );
    expect(host.querySelector("[data-inline-live-report-bug]")).toBeNull();
  });
});

it.each([false, true])(
  "tracks the quiet warning without polling and cancels on progress (tool=%s)",
  async (tool) => {
    vi.useFakeTimers();
    try {
      const limit = tool ? ACTIVE_TOOL_STUCK_MS : QUIET_MS;
      const turn = makeTurn({
        lastActivityAtMs: Date.now() - limit + 1000,
        activeTool: tool
          ? ({
              id: "cmd",
              kind: "command",
              status: "running",
              toolName: "run",
              summary: "Run tests",
            } as InlineLiveActorTurn["activeTool"])
          : null,
      });
      const button = () => host.querySelector<HTMLButtonElement>("[data-inline-live-report-bug]");
      await act(async () => root.render(<InlineTurnReportButton turn={turn} />));
      expect(button()).toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      expect(button()).not.toBeNull();
      await act(async () => {
        vi.advanceTimersByTime(60000);
        button()!.click();
      });
      expect(useModalStore.getState().bugReportPrefill?.description).toContain(
        "~" + (limit / 60000 + 1) + " min",
      );
      await act(async () =>
        root.render(<InlineTurnReportButton turn={{ ...turn, lastActivityAtMs: Date.now() }} />),
      );
      expect(button()).toBeNull();
      await act(async () => root.render(<InlineTurnReportButton turn={turn} readOnly />));
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  },
);
