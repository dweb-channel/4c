import { describe, expect, it } from "vite-plus/test";

import {
  filterTerminalWorkingBannerChunk,
  getActorDisplayWorkingState,
  getTerminalSignalFromChunk,
  stripInactiveTerminalWorkingBanners,
} from "./terminalWorkingState";

describe("terminal working state", () => {
  it("uses the current terminal report for member display ahead of output heuristics", () => {
    const actor = {
      running: true,
      runner: "pty",
      effective_working_state: "waiting",
      effective_working_reason: "pty_running_state_unknown",
      terminal_program_status: {
        session_started_at: "2026-09-26T10:00:00.000001Z",
        revision: 1,
        state: "idle" as const,
        waiting_for: null,
      },
    };
    const now = Date.now();
    const output = { kind: "working_output" as const, updatedAt: now };
    expect(getActorDisplayWorkingState(actor, output, now)).toBe("idle");
    expect(
      getActorDisplayWorkingState({ ...actor, terminal_program_status: undefined }, output, now),
    ).toBe("working");
    expect(
      getActorDisplayWorkingState(
        { ...actor, running: false, effective_working_state: "stopped" },
        output,
        now,
      ),
    ).toBe("stopped");
  });

  it("keeps an agent the daemon could not observe unobservable, whatever its terminal showed", () => {
    const actor = {
      enabled: true,
      runner: "pty",
      effective_working_state: "unknown",
      effective_working_reason: "runtime_owner_unavailable",
    };
    const now = Date.now();
    expect(getActorDisplayWorkingState(actor, { kind: "idle_prompt", updatedAt: now }, now)).toBe(
      "unobservable",
    );
    expect(
      getActorDisplayWorkingState(actor, { kind: "working_output", updatedAt: now }, now),
    ).toBe("unobservable");
    // The daemon's "unknown" turn state of a running agent stays as it was.
    const running = {
      running: true,
      runner: "headless",
      effective_working_state: "unknown",
      effective_working_reason: "headless_running_state_unknown",
    };
    expect(getActorDisplayWorkingState(running, null, now)).toBe("unknown");
    expect(
      getActorDisplayWorkingState(
        { running: true, runner: "pty", effective_working_state: "waiting" },
        { kind: "working_output", updatedAt: now },
        now,
      ),
    ).toBe("working");
    // Authoritative Antigravity lifecycle hooks are not overridden by PTY heuristics.
    expect(
      getActorDisplayWorkingState(
        {
          running: true,
          runner: "pty",
          runtime_state_source: "terminal",
          effective_working_state: "idle",
          effective_working_reason: "antigravity_hook",
        },
        { kind: "working_output", updatedAt: now },
        now,
      ),
    ).toBe("idle");
    expect(
      getActorDisplayWorkingState(
        {
          running: true,
          runner: "pty",
          runtime_state_source: "terminal",
          effective_working_state: "working",
          effective_working_reason: "antigravity_hook",
        },
        { kind: "idle_prompt", updatedAt: now },
        now,
      ),
    ).toBe("working");
  });

  it("does not trim non-banner output while filtering", () => {
    expect(stripInactiveTerminalWorkingBanners("\nhello\n", "idle")).toBe("\nhello\n");
  });

  it("hides working banners split across live terminal chunks", () => {
    const first = filterTerminalWorkingBannerChunk("", "• ");
    expect(first.visible).toBe("");
    expect(first.nextTail).toBe("• ");

    const second = filterTerminalWorkingBannerChunk(
      first.nextTail,
      "Working  (14h 17m 43s • esc to interrupt)\n> /",
    );
    expect(second.visible).toBe("> /");
    expect(second.nextTail).toBe("");
  });

  it("treats Claude Code background subagent screen as working instead of idle_prompt", () => {
    const chunk = [
      "* Waiting for 2 background agents to finish",
      ">",
      ">> bypass permissions on · ← 11 agents · 21 background tasks · esc to interrupt · ↓ to manage",
      "○ ⚙️ local_agent (opus 5.5) - worker · running · 13m40s",
    ].join("\n");
    const result = getTerminalSignalFromChunk("", chunk, "claude");
    expect(result.signalKind).toBe("working_output");
  });
});
