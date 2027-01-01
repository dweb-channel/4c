// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, it, expect, vi } from "vite-plus/test";
import { useGroupStore, useUIStore } from "../../stores";
import { prioritizeMessage, sendMessage } from "../../services/api/context";
import type { Actor, HeadlessStreamEvent, LedgerEvent } from "../../types";
import {
  formatElapsedSeconds,
  type InlineLiveActorTurn,
} from "../../pages/chat/inlineLiveTurnModel";
import { activeHandoff, latestProgress, relayPath, lastReportMarker } from "./liveActivity";
import { InternalChatterRow } from "../../components/virtualMessageList/InternalChatterRow";
import { collapseInternalAgentChatter } from "../../hooks/chat/chatInternalChatter";
import { LiveTurnScope, TurnClock } from "./TurnClock";
import { UnpublishedReport } from "./UnpublishedReport";
import { InterruptNext } from "./InterruptNext";
import { ACTIVE_TOOL_STUCK_MS, QUIET_MS } from "./threshold";

vi.mock("../../services/api/context", async (orig) => ({
  ...(await orig<typeof import("../../services/api/context")>()),
  prioritizeMessage: vi.fn(),
  sendMessage: vi.fn(),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const actor: Actor = {
  id: "worker",
  runtime: "antigravity",
  generation: "actor-1",
  enabled: true,
  running: true,
};
const turn: InlineLiveActorTurn = {
  groupId: "g",
  actorId: "worker",
  actorLabel: "Worker",
  mode: "structured",
  phase: "working",
  runtime: "antigravity",
  canCancel: true,
  cancelTarget: { generation: "gen", turnId: "1" },
  turnEventId: "m2",
  sourceEventId: "m2",
  startedAtMs: 1000,
  lastActivityAtMs: 2500,
  thoughtText: "",
  timelineSteps: [],
  completedTools: [],
  activeTool: null,
  planSteps: [],
  narrativeBlocks: [],
  statusLine: "",
  statusKey: "working",
  needsTerminalFallback: false,
};
const marker: HeadlessStreamEvent = {
  actor_id: "worker",
  group_id: "g",
  id: "mark",
  type: "headless.reply.unpublished",
  ts: new Date(5000).toISOString(),
  data: { actor_generation: "actor-1", event_id: "m2" },
};
function progress(
  at: number,
  stream = "gen:1",
  type = "headless.message.delta",
): HeadlessStreamEvent {
  return {
    group_id: "g",
    actor_id: "worker",
    type,
    id: String(at),
    ts: new Date(at).toISOString(),
    data: { stream_id: stream, turn_id: "1" },
  };
}
const events: LedgerEvent[] = [
  { id: "m1", group_id: "g", by: "lead", kind: "chat.message", data: { to: ["review"] } },
  { id: "m2", group_id: "g", by: "review", kind: "chat.message", data: { to: ["worker"] } },
];
const ui = useUIStore.getState(),
  group = useGroupStore.getState();
let root: Root, host: HTMLDivElement;
beforeEach(() => {
  vi.clearAllMocks();
  useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  useGroupStore.setState({ selectedGroupId: "g", actors: [actor], chatByGroup: {} });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
  useUIStore.setState(ui, true);
  useGroupStore.setState(group, true);
});
function append(event: HeadlessStreamEvent) {
  useGroupStore.getState().appendHeadlessEvent(event, "g");
}
it("uses only activity on the displayed stream, ignoring queued placeholders and later turns", () => {
  expect(
    latestProgress(turn, [
      progress(4000),
      progress(5000, "pending:m3:worker"),
      progress(6000, "older:1"),
    ]),
  ).toBe(4000);
  expect(latestProgress(turn, [progress(4500, "gen:1:thinking")])).toBe(4500);
  expect(latestProgress(turn, [progress(6000, "gen:1", "headless.turn.completed")])).toBeNull();
  expect(latestProgress(turn, [progress(7000, "gen:2", "headless.turn.started")])).toBeNull();
  expect(latestProgress({ ...turn, phase: "queued" }, [progress(5000)])).toBeNull();
});
it("shows the quiet warning at three minutes and clears it on fresh progress without cancelling", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(4000));
  append(progress(4000));
  await act(async () =>
    root.render(
      <TurnClock turn={turn} startedAtMs={turn.startedAtMs} format={formatElapsedSeconds} />,
    ),
  );
  const state = () =>
    host.querySelector("[data-turn-freshness]")?.getAttribute("data-turn-freshness");
  expect(state()).toBe("active");
  await act(async () => {
    vi.advanceTimersByTime(QUIET_MS - 1000);
  });
  expect(state()).toBe("active");
  await act(async () => {
    vi.advanceTimersByTime(1000);
  });
  expect(state()).toBe("quiet");
  await act(async () => append(progress(Date.now())));
  expect(state()).toBe("active");
  expect(prioritizeMessage).not.toHaveBeenCalled();
});
it("attaches the current executor only to the source it read and traces actual directed edges", () => {
  expect(activeHandoff(events, [turn], "g")).toBe(turn);
  expect(relayPath(events, turn)).toEqual(["lead", "review", "worker"]);
  expect(activeHandoff(events, [], "g")).toBeUndefined();
  expect(activeHandoff(events, [{ ...turn, groupId: "other" }], "g")).toBeUndefined();
  expect(
    activeHandoff([{ ...events[1], data: { to: ["worker", "someone"] } }], [turn], "g"),
  ).toBeUndefined();
  expect(activeHandoff(events, [{ ...turn, sourceEventId: "older" }], "g")).toBeUndefined();
  expect(activeHandoff(events, [turn], "other")).toBeUndefined();
  expect(
    activeHandoff(
      [{ ...events[1], data: { to: ["worker"], src_group_id: "outside" } }],
      [turn],
      "g",
    ),
  ).toBeUndefined();
});
it("shows a stuck relay only while a live turn belongs to the folded message", async () => {
  const [message] = collapseInternalAgentChatter(
    events.map((e, i) => ({
      ...e,
      ts: new Date(1000 + i).toISOString(),
      data: { ...e.data, text: "handoff", reply_to: i ? "m1" : undefined },
    })),
    { enabled: true },
  );
  const render = (sourceEventId: string, state: string) =>
    act(async () =>
      root.render(
        <LiveTurnScope groupId="g" turns={[{ ...turn, sourceEventId }]}>
          <InternalChatterRow
            message={message}
            actorById={new Map([[actor.id, { ...actor, effective_working_state: state }]])}
            displayNameMap={new Map()}
            groupId="g"
            groupLabelById={{}}
            isDark={false}
            taskById={new Map()}
            onToggle={vi.fn()}
          />
        </LiveTurnScope>,
      ),
    );
  await render("m2", "working");
  expect(host.textContent).toContain("turnActivity.running");
  await render("m2", "stuck");
  expect(host.textContent).toContain("turnActivity.stuck");
  await render("unrelated", "stuck");
  expect(host.querySelector("[data-live-relay]")).toBeNull();
  expect(host.textContent).toContain("review → worker");
});
it("lets the user request a fresh report once, without copying peer content", async () => {
  append({ ...marker, data: { ...marker.data, text: "private details" } });
  vi.mocked(sendMessage).mockResolvedValue({ ok: true, result: {} });
  await act(async () =>
    root.render(<UnpublishedReport actors={[actor]} messages={events} groupId="g" />),
  );
  expect(host.textContent).not.toContain("private details");
  const ask = host.querySelector("button")!;
  expect(sendMessage).not.toHaveBeenCalled();
  await act(async () => {
    ask.click();
    ask.click();
  });
  expect(sendMessage).toHaveBeenCalledExactlyOnceWith(
    "g",
    "turnActivity.requestText",
    ["worker"],
    undefined,
    "send",
    "report-request:mark",
  );
  expect(host.querySelector("[data-unpublished-report]")).toBeNull();
});
it.each(["cancelled_schedule_draft", "cancelled_command_draft"])(
  "only opens %s on request, never posting the fragment",
  async (field) => {
    const draft = "Unfinished <strong>text</strong>...";
    append({ ...marker, data: { ...marker.data, [field]: draft } });
    vi.mocked(sendMessage).mockResolvedValue({ ok: true, result: {} });
    await act(async () =>
      root.render(<UnpublishedReport actors={[actor]} messages={events} groupId="g" />),
    );
    expect(host.textContent).toContain("turnActivity.unsentDraft");
    expect(document.body.textContent).not.toContain(draft);
    const button = (key: string) =>
      [...host.querySelectorAll("button")].find((b) => b.textContent === key)!;
    await act(async () => button("turnActivity.viewDraft").click());
    expect(document.querySelector("[data-schedule-draft]")?.textContent).toBe(draft);
    expect(document.querySelector("[data-schedule-draft] strong")).toBeNull();
    expect(sendMessage).not.toHaveBeenCalled();
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="dialog"] button')!.click();
    });
    await act(async () => button("turnActivity.request").click());
    expect(sendMessage).toHaveBeenCalledExactlyOnceWith(
      "g",
      "turnActivity.resumeText",
      ["worker"],
      undefined,
      "send",
      "report-request:mark",
    );
    expect(host.querySelector("[data-unpublished-report]")).toBeNull();
  },
);

it("identifies a quiet schedule while the active tool is still waiting", async () => {
  append(progress(Date.now() - QUIET_MS - 1000));
  const activeTool = {
    id: "timer",
    kind: "tool",
    toolName: "Run schedule",
    summary: "Tool call",
    detail: "",
    status: "started",
  };
  await act(async () =>
    root.render(
      <TurnClock
        turn={{ ...turn, activeTool }}
        startedAtMs={turn.startedAtMs}
        format={formatElapsedSeconds}
      />,
    ),
  );
  expect(host.querySelector("[data-turn-freshness]")?.textContent).toContain(
    "turnActivity.timerWait",
  );
  expect(prioritizeMessage).not.toHaveBeenCalled();
});

it("uses a neutral wait label for long-running commands at 3m and escalates to stuck after 15m", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(4000));
  append(progress(4000));
  const activeTool = {
    id: "cmd-1",
    kind: "command",
    toolName: "Run cargo test",
    summary: "Run cargo test",
    command: "cargo test",
    detail: "",
    status: "started",
  };
  await act(async () =>
    root.render(
      <TurnClock
        turn={{ ...turn, activeTool }}
        startedAtMs={turn.startedAtMs}
        format={formatElapsedSeconds}
        showDot
      />,
    ),
  );

  // At 3m (QUIET_MS), active command uses neutral waiting-tool state, not amber "possibly stuck".
  await act(async () => {
    vi.advanceTimersByTime(QUIET_MS);
  });
  const freshness = () => host.querySelector("[data-turn-freshness]");
  expect(freshness()?.getAttribute("data-turn-freshness")).toBe("waiting-tool");
  expect(freshness()?.textContent).toContain("turnActivity.toolWait");
  expect(freshness()?.className).not.toContain("amber");
  expect(host.querySelector("[data-live-time-dot]")?.textContent).toBe("·");

  // Past 15m (ACTIVE_TOOL_STUCK_MS), escalate to amber quiet/possibly-stuck warning.
  await act(async () => {
    vi.advanceTimersByTime(ACTIVE_TOOL_STUCK_MS - QUIET_MS);
  });
  expect(freshness()?.getAttribute("data-turn-freshness")).toBe("quiet");
  expect(freshness()?.textContent).toContain("turnActivity.quiet");
  expect(freshness()?.className).toContain("amber");
});

it("rejects stale report markers, replacements and read-only access", async () => {
  expect(lastReportMarker([marker], { ...actor, generation: "new" })).toBeUndefined();
  expect(
    lastReportMarker([marker, progress(8000, "gen:2", "headless.turn.started")], actor),
  ).toBeUndefined();
  append(marker);
  useUIStore.setState({ webReadOnly: true });
  await act(async () =>
    root.render(<UnpublishedReport actors={[actor]} messages={[]} groupId="g" />),
  );
  expect(host.querySelector("button")).toBeNull();
});
it("removes the request if the actor was replaced while the message list is stale", async () => {
  append(marker);
  await act(async () =>
    root.render(<UnpublishedReport actors={[actor]} messages={[]} groupId="g" />),
  );
  expect(host.querySelector("[data-unpublished-report]")).not.toBeNull();
  await act(async () => {
    useGroupStore.setState({ actors: [{ ...actor, generation: "other" }] });
  });
  expect(host.querySelector("[data-unpublished-report]")).toBeNull();
  expect(sendMessage).not.toHaveBeenCalled();
});
it.each(["next", "steer", "changed", "resumed"])(
  "interrupts only a confirmed still-queued and quiet turn (%s)",
  async (outcome) => {
    const stop = { requestStop: vi.fn(), isStopping: () => false };
    append(progress(Date.now() - QUIET_MS - 1000));
    vi.mocked(prioritizeMessage).mockImplementation(async () => {
      if (outcome === "resumed") append(progress(Date.now()));
      return outcome === "changed"
        ? { ok: false, error: { code: "delivery_not_queued", message: "changed" } }
        : { ok: true, result: { priority: outcome === "steer" ? "steer" : "next" } };
    });
    await act(async () =>
      root.render(
        <LiveTurnScope groupId="g" turns={[turn]} stop={stop}>
          <InterruptNext groupId="g" actorId="worker" eventId="queued" />
        </LiveTurnScope>,
      ),
    );
    const prompt = host.querySelector<HTMLButtonElement>("[data-interrupt-next]")!;
    await act(async () => prompt.click());
    expect(stop.requestStop).not.toHaveBeenCalled();
    const confirm = [...document.querySelectorAll("button")].find(
      (b) => b.closest('[role="dialog"]') && b.textContent === "turnActivity.interrupt",
    )!;
    await act(async () => confirm.click());
    expect(prioritizeMessage).toHaveBeenCalledExactlyOnceWith("g", "queued", "worker");
    if (outcome === "next") expect(stop.requestStop).toHaveBeenCalledExactlyOnceWith(turn);
    else expect(stop.requestStop).not.toHaveBeenCalled();
    expect(sendMessage).not.toHaveBeenCalled();
  },
);

it.each(["timer", "command", "overlap"])(
  "offers early recovery only for a known wait (%s)",
  async (kind) => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(4000));
    const stop = { requestStop: vi.fn(), isStopping: () => false };
    append(progress(4000));
    const tool = {
      id: "one",
      kind: kind === "timer" ? "tool" : "command",
      toolName: kind === "timer" ? "Run schedule" : "Run tests",
      summary: "work",
      detail: "",
      status: "running",
    };
    const timelineSteps =
      kind === "overlap"
        ? [tool, { ...tool, id: "two", kind: "read", status: "completed" }]
        : [tool];
    const active = { ...turn, activeTool: tool, timelineSteps };
    await act(async () =>
      root.render(
        <LiveTurnScope groupId="g" turns={[active]} stop={stop}>
          <InterruptNext groupId="g" actorId="worker" eventId="queued" />
        </LiveTurnScope>,
      ),
    );
    const control = () => host.querySelector("[data-interrupt-next]");
    expect(control()).toBeNull();
    await act(async () => {
      vi.advanceTimersByTime(15000);
    });
    expect(!!control()).toBe(kind !== "command");
    if (kind !== "command") {
      expect(host.textContent).toContain(
        kind === "timer" ? "turnActivity.timerQueued" : "turnActivity.commandQueued",
      );
      await act(async () => {
        append(progress(Date.now()));
      });
      expect(control()).toBeNull();
    }
    expect(stop.requestStop).not.toHaveBeenCalled();
    expect(prioritizeMessage).not.toHaveBeenCalled();
  },
);

it("does not interrupt a replacement turn while priority is being confirmed", async () => {
  const stop = { requestStop: vi.fn(), isStopping: () => false };
  let unlock!: () => void;
  const gate = new Promise<void>((resolve) => {
    unlock = resolve;
  });
  vi.mocked(prioritizeMessage).mockImplementation(async () => {
    await gate;
    return { ok: true, result: { priority: "next" as const } };
  });
  append(progress(Date.now() - QUIET_MS - 1000));
  const render = (id: string) =>
    root.render(
      <LiveTurnScope
        groupId="g"
        turns={[{ ...turn, cancelTarget: { generation: "gen", turnId: id } }]}
        stop={stop}
      >
        <InterruptNext groupId="g" actorId="worker" eventId="queued" />
      </LiveTurnScope>,
    );
  await act(async () => render("1"));
  await act(async () => host.querySelector<HTMLButtonElement>("[data-interrupt-next]")!.click());
  await act(async () =>
    [...document.querySelectorAll("button")]
      .find((b) => b.closest('[role="dialog"]') && b.textContent === "turnActivity.interrupt")!
      .click(),
  );
  await act(async () => render("2"));
  await act(async () => {
    unlock();
  });
  expect(prioritizeMessage).toHaveBeenCalledTimes(1);
  expect(stop.requestStop).not.toHaveBeenCalled();
});
