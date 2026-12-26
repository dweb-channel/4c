// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { InlineLiveTurn } from "./InlineLiveTurn";
import type { InlineLiveActorTurn, InlineLiveTurnModel } from "./inlineLiveTurnModel";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      typeof opts?.defaultValue === "string" ? opts.defaultValue : key,
  }),
}));

vi.mock("../../components/headless/ActorAcpControls", () => ({ ActorAcpControls: () => null }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

function makePtyTurn(id: string): InlineLiveActorTurn {
  return {
    actorId: id,
    actorLabel: id,
    runtime: "claude",
    turnEventId: "u-1",
    mode: "pty",
    phase: "working",
    startedAtMs: Date.now() - 6000,
    thoughtText: "",
    planSteps: [],
    narrativeBlocks: [],
    completedTools: [],
    activeTool: null,
    timelineSteps: [],
    statusLine: "",
    statusKey: "ptyWorking",
    canCancel: false,
    needsTerminalFallback: true,
  };
}

describe("InlineLiveTurn multi-actor compact row & live timeline", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("collapses multiple simple working turns into a single expandable row and keeps direct terminal action", async () => {
    const onOpen = vi.fn();
    const turns = [makePtyTurn("design"), makePtyTurn("dev"), makePtyTurn("iOS")];
    const model: InlineLiveTurnModel = {
      turns,
      delegations: [],
      activeCount: turns.length,
      headline: "design",
      activeActorIds: new Set(turns.map((t) => t.actorId)),
      settledActorIds: new Set(),
    };

    await act(async () => {
      root.render(<InlineLiveTurn groupId="g1" model={model} isDark onOpenRuntimeActor={onOpen} />);
    });

    const compactGroup = host.querySelector("[data-inline-live-compact-group]");
    expect(compactGroup).not.toBeNull();
    expect(compactGroup?.textContent).toContain("design");
    expect(compactGroup?.textContent).toContain("dev");
    expect(compactGroup?.textContent).toContain("+1");

    const toggle = host.querySelector<HTMLButtonElement>("[data-inline-live-compact-toggle]")!;
    await act(async () => {
      toggle.click();
    });

    const devTermBtn = host.querySelector<HTMLButtonElement>(
      '[data-inline-live-actor="dev"] [data-inline-live-terminal-btn]',
    )!;
    await act(async () => {
      devTermBtn.click();
    });
    expect(onOpen).toHaveBeenCalledWith("dev");
  });
});
