// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { InlineLiveTurn } from "./InlineLiveTurn";
import { InlineLiveWaitingBar } from "./InlineLiveWaitingBar";
import {
  splitInlineLiveTurnModel,
  type InlineLiveActorTurn,
  type InlineLiveTurnModel,
} from "./inlineLiveTurnModel";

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

  it("splits pure waiting turns into the floating bar with grace hold and hands off to stream immediately", async () => {
    vi.useFakeTimers();
    try {
      const waitingTurn: InlineLiveActorTurn = {
        ...makePtyTurn("claude-2"),
        mode: "structured",
        phase: "thinking",
        statusKey: "thinking",
        needsTerminalFallback: false,
      };
      const streamTurn: InlineLiveActorTurn = {
        ...waitingTurn,
        narrativeBlocks: [{ id: "b1", text: "你好", live: true, streamPhase: "commentary" }],
      };
      const mixedModel: InlineLiveTurnModel = {
        turns: [waitingTurn, { ...streamTurn, actorId: "dev", actorLabel: "dev" }],
        delegations: [],
        activeCount: 2,
        headline: "claude-2",
        activeActorIds: new Set(["claude-2", "dev"]),
        settledActorIds: new Set(),
      };
      const split = splitInlineLiveTurnModel(mixedModel);
      expect(split.waitingTurns.map((t) => t.actorId)).toEqual(["claude-2"]);
      expect(split.streamModel.turns.map((t) => t.actorId)).toEqual(["dev"]);

      const onOpen = vi.fn();
      await act(async () => {
        root.render(
          <InlineLiveWaitingBar
            groupId="g1"
            turns={[waitingTurn]}
            streamActorIds={new Set()}
            isDark
            onOpenRuntimeActor={onOpen}
          />,
        );
      });
      expect(host.querySelector('[data-inline-live-waiting-actor="claude-2"]')).not.toBeNull();

      // 短暂空窗在 400ms 缓冲期内不闪灭，超过缓冲+淡出后才卸载
      await act(async () => {
        root.render(
          <InlineLiveWaitingBar
            groupId="g1"
            turns={[]}
            streamActorIds={new Set()}
            isDark
            onOpenRuntimeActor={onOpen}
          />,
        );
      });
      await act(async () => vi.advanceTimersByTime(200));
      expect(host.querySelector("[data-inline-live-waiting-pill]")).not.toBeNull();
      await act(async () => vi.advanceTimersByTime(450));
      expect(host.querySelector("[data-inline-live-waiting-pill]")).toBeNull();

      // 升级为流式正文时 0ms 立即让出，绝不双影
      await act(async () => {
        root.render(
          <InlineLiveWaitingBar
            groupId="g1"
            turns={[waitingTurn]}
            streamActorIds={new Set()}
            isDark
            onOpenRuntimeActor={onOpen}
          />,
        );
      });
      await act(async () => {
        root.render(
          <InlineLiveWaitingBar
            groupId="g1"
            turns={[]}
            streamActorIds={new Set(["claude-2"])}
            isDark
            onOpenRuntimeActor={onOpen}
          />,
        );
      });
      expect(host.querySelector("[data-inline-live-waiting-pill]")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("smoothly collapses live timeline into the header summary once final text starts streaming", async () => {
    const baseTurn: InlineLiveActorTurn = {
      ...makePtyTurn("dev"),
      mode: "structured",
      phase: "working",
      statusKey: "working",
      needsTerminalFallback: false,
      completedTools: [
        { id: "t1", kind: "read", summary: "Read file", detail: "", status: "completed" },
      ],
      activeTool: { id: "t2", kind: "command", summary: "Run test", detail: "", status: "running" },
      timelineSteps: [
        { id: "t1", kind: "read", summary: "Read file", detail: "", status: "completed" },
        { id: "t2", kind: "command", summary: "Run test", detail: "", status: "running" },
      ],
    };
    const renderTurn = async (turn: InlineLiveActorTurn) => {
      await act(async () => {
        root.render(
          <InlineLiveTurn
            groupId="g1"
            model={{
              turns: [turn],
              delegations: [],
              activeCount: 1,
              headline: "dev",
              activeActorIds: new Set(["dev"]),
              settledActorIds: new Set(),
            }}
            isDark
            onOpenRuntimeActor={vi.fn()}
          />,
        );
      });
    };

    // 工具运行中：实时时间线处于展开态且开启 live 单步生长标记，且尚未输出正文/计划时不渲染空气泡外壳
    await renderTurn(baseTurn);
    expect(
      host
        .querySelector("[data-inline-live-tools]")
        ?.closest("[data-smooth-disclosure]")
        ?.getAttribute("data-smooth-disclosure"),
    ).toBe("open");
    expect(host.querySelector('[data-work-timeline-list][data-live="true"]')).not.toBeNull();
    expect(host.querySelector(".lcd-row-content")).toBeNull();

    // 工具完成且开始输出最终正文：时间线自动平滑收折进顶部摘要行，此时才挂载气泡外壳，点击顶部行可重新展开
    await renderTurn({
      ...baseTurn,
      activeTool: null,
      timelineSteps: [
        { id: "t1", kind: "read", summary: "Read file", detail: "", status: "completed" },
        { id: "t2", kind: "command", summary: "Run test", detail: "", status: "completed" },
      ],
      narrativeBlocks: [
        { id: "n1", text: "已经修完并通过测试。", live: true, streamPhase: "final_answer" },
      ],
    });
    expect(host.querySelector(".lcd-row-content")).not.toBeNull();
    expect(
      host
        .querySelector("[data-inline-live-tools]")
        ?.closest("[data-smooth-disclosure]")
        ?.getAttribute("data-smooth-disclosure"),
    ).toBe("closed");

    const headerToggle = host.querySelector<HTMLButtonElement>("[data-inline-live-rhythm] button")!;
    expect(headerToggle.disabled).toBe(false);
    await act(async () => headerToggle.click());
    expect(
      host
        .querySelector("[data-inline-live-tools]")
        ?.closest("[data-smooth-disclosure]")
        ?.getAttribute("data-smooth-disclosure"),
    ).toBe("open");
  });

  it("hides streaming thinking steps and thought text during live output while keeping tool steps and Thinking status", async () => {
    const thinkingTurn: InlineLiveActorTurn = {
      ...makePtyTurn("design"),
      mode: "structured",
      phase: "thinking",
      statusKey: "thinking",
      thoughtText: "Selected variant requires implementing the lightweight matte card.",
      needsTerminalFallback: false,
      completedTools: [
        {
          id: "t1",
          kind: "read",
          summary: "Read MessageBubbleBody.tsx",
          detail: "",
          status: "completed",
        },
      ],
      activeTool: null,
      timelineSteps: [
        {
          id: "th1",
          kind: "thinking",
          summary: "Selected variant requires implementing...",
          detail: "Selected variant requires implementing the lightweight matte card.",
          status: "running",
        },
        {
          id: "t1",
          kind: "read",
          summary: "Read MessageBubbleBody.tsx",
          detail: "",
          status: "completed",
        },
      ],
    };

    await act(async () => {
      root.render(
        <InlineLiveTurn
          groupId="g1"
          model={{
            turns: [thinkingTurn],
            delegations: [],
            activeCount: 1,
            headline: "design",
            activeActorIds: new Set(["design"]),
            settledActorIds: new Set(),
          }}
          isDark
          onOpenRuntimeActor={vi.fn()}
        />,
      );
    });

    expect(host.querySelector('[data-work-step-kind="thinking"]')).toBeNull();
    expect(host.querySelector("[data-inline-live-thought]")).toBeNull();
    expect(host.textContent).not.toContain("Selected variant requires");
    expect(host.textContent).toContain("Thinking");
    expect(host.querySelector("[data-inline-live-tools]")?.textContent).toContain(
      "MessageBubbleBody.tsx",
    );
  });

  it("suppresses a transient failed step in the live timeline once a subsequent retry completes", async () => {
    const recoveredTurn: InlineLiveActorTurn = {
      ...makePtyTurn("claude-1"),
      mode: "structured",
      phase: "working",
      statusKey: "working",
      needsTerminalFallback: false,
      completedTools: [],
      activeTool: {
        id: "cmd-1",
        kind: "command",
        summary: "cargo test",
        command: "cargo test",
        detail: "",
        status: "running",
      },
      timelineSteps: [
        {
          id: "edit-failed",
          kind: "patch",
          summary: "Failed: Edit messaging.rs",
          rawSummary: "Failed: File messaging.rs",
          filePaths: ["src/messaging.rs"],
          detail: "",
          status: "failed",
        },
        {
          id: "edit-ok",
          kind: "patch",
          summary: "Edit messaging.rs",
          rawSummary: "File messaging.rs",
          filePaths: ["src/messaging.rs"],
          detail: "",
          status: "completed",
        },
        {
          id: "cmd-1",
          kind: "command",
          summary: "cargo test",
          command: "cargo test",
          detail: "",
          status: "running",
        },
      ],
    };

    await act(async () => {
      root.render(
        <InlineLiveTurn
          groupId="g1"
          model={{
            turns: [recoveredTurn],
            delegations: [],
            activeCount: 1,
            headline: "claude-1",
            activeActorIds: new Set(["claude-1"]),
            settledActorIds: new Set(),
          }}
          isDark
          onOpenRuntimeActor={vi.fn()}
        />,
      );
    });

    expect(host.querySelector('[data-work-step="edit-failed"]')).toBeNull();
    expect(host.querySelector('[data-work-step="edit-ok"]')).not.toBeNull();
    expect(host.querySelector('[data-work-step="cmd-1"]')).not.toBeNull();
  });

  it("shows an earlier still-running background command in the header and live preview instead of blaming the last completed step", async () => {
    const hungBackgroundCmd = {
      id: "bg-db-query",
      kind: "command",
      summary: "Tool call",
      rawSummary: "Tool call",
      toolName: "Tool call",
      command: "node -e 'client.connect()'",
      detail: "",
      status: "running",
    };
    const stuckTurn: InlineLiveActorTurn = {
      ...makePtyTurn("claude-1"),
      mode: "structured",
      phase: "working",
      statusKey: "working",
      needsTerminalFallback: false,
      completedTools: [
        {
          id: "step-2",
          kind: "read",
          summary: "Read config.json",
          filePaths: ["config.json"],
          detail: "",
          status: "completed",
        },
        {
          id: "step-3",
          kind: "tool",
          summary: "Send attachment",
          toolName: "Run mcp_cccc_cccc_file_send",
          detail: "",
          status: "completed",
        },
        {
          id: "step-4",
          kind: "tool",
          summary: "Update state",
          toolName: "Run mcp_cccc_cccc_agent_state",
          detail: "",
          status: "completed",
        },
      ],
      activeTool: hungBackgroundCmd,
      timelineSteps: [
        hungBackgroundCmd,
        {
          id: "step-2",
          kind: "read",
          summary: "Read config.json",
          filePaths: ["config.json"],
          detail: "",
          status: "completed",
        },
        {
          id: "step-3",
          kind: "tool",
          summary: "Send attachment",
          toolName: "Run mcp_cccc_cccc_file_send",
          detail: "",
          status: "completed",
        },
        {
          id: "step-4",
          kind: "tool",
          summary: "Update state",
          toolName: "Run mcp_cccc_cccc_agent_state",
          detail: "",
          status: "completed",
        },
      ],
    };

    const renderTurn = async (turn: InlineLiveActorTurn) => {
      await act(async () => {
        root.render(
          <InlineLiveTurn
            groupId="g1"
            model={{
              turns: [turn],
              delegations: [],
              activeCount: 1,
              headline: "claude-1",
              activeActorIds: new Set(["claude-1"]),
              settledActorIds: new Set(),
            }}
            isDark
            onOpenRuntimeActor={vi.fn()}
          />,
        );
      });
    };
    // The running command and both tail steps already fill the whole timeline.
    await renderTurn({
      ...stuckTurn,
      timelineSteps: stuckTurn.timelineSteps.filter((step) => step.id !== "step-2"),
    });
    expect(host.querySelectorAll("[data-work-timeline-list] [data-work-step]")).toHaveLength(3);
    expect(host.querySelector("[data-work-timeline-expand-all]")).toBeNull();
    await renderTurn(stuckTurn);
    expect(host.querySelector("[data-work-timeline-expand-all]")).not.toBeNull();
    // 顶部标题必须指向真正仍在 running 的后台命令，绝不能显示已完成的 Update state
    const headerText = host.querySelector("[data-inline-live-rhythm]")?.textContent ?? "";
    expect(headerText).toContain("Run node -e 'client.conne…");
    expect(headerText).not.toContain("Update state");

    // 实时折叠预览区必须直接露出那条仍在运行的早期后台命令，且 DOM 中严格不重复渲染
    const visibleIds = Array.from(
      host.querySelectorAll("[data-work-timeline-list] [data-work-step]"),
    ).map((el) => el.getAttribute("data-work-step"));
    expect(visibleIds).toEqual(["bg-db-query", "step-3", "step-4"]);
    expect(host.querySelectorAll('[data-work-step="bg-db-query"]')).toHaveLength(1);

    // 展开全部后恢复完整原始时间序，同样不重复
    const expandAll = host.querySelector<HTMLButtonElement>("[data-work-timeline-expand-all]")!;
    await act(async () => expandAll.click());
    const allIds = Array.from(host.querySelectorAll("[data-work-step]")).map((el) =>
      el.getAttribute("data-work-step"),
    );
    expect(allIds).toEqual(["bg-db-query", "step-2", "step-3", "step-4"]);
    expect(host.querySelectorAll('[data-work-step="bg-db-query"]')).toHaveLength(1);
  });

  it("keeps the running read step in the header when collapsed with an earlier read of the same file", async () => {
    const secondRead = {
      id: "read-2",
      kind: "read",
      summary: "Read app.ts",
      filePaths: ["src/app.ts"],
      detail: "",
      status: "running",
    };
    const collapsedReadTurn: InlineLiveActorTurn = {
      ...makePtyTurn("claude-1"),
      mode: "structured",
      phase: "working",
      statusKey: "working",
      needsTerminalFallback: false,
      completedTools: [
        {
          id: "read-1",
          kind: "read",
          summary: "Read app.ts",
          filePaths: ["src/app.ts"],
          detail: "",
          status: "completed",
        },
        {
          id: "state-1",
          kind: "tool",
          summary: "Update state",
          toolName: "Run mcp_cccc_cccc_agent_state",
          detail: "",
          status: "completed",
        },
      ],
      activeTool: secondRead,
      timelineSteps: [
        {
          id: "read-1",
          kind: "read",
          summary: "Read app.ts",
          filePaths: ["src/app.ts"],
          detail: "",
          status: "completed",
        },
        secondRead,
        {
          id: "state-1",
          kind: "tool",
          summary: "Update state",
          toolName: "Run mcp_cccc_cccc_agent_state",
          detail: "",
          status: "completed",
        },
      ],
    };

    await act(async () => {
      root.render(
        <InlineLiveTurn
          groupId="g1"
          model={{
            turns: [collapsedReadTurn],
            delegations: [],
            activeCount: 1,
            headline: "claude-1",
            activeActorIds: new Set(["claude-1"]),
            settledActorIds: new Set(),
          }}
          isDark
          onOpenRuntimeActor={vi.fn()}
        />,
      );
    });

    const headerText = host.querySelector("[data-inline-live-rhythm]")?.textContent ?? "";
    expect(headerText).toContain("Read app.ts");
    expect(headerText).not.toContain("Update state");
  });
});
