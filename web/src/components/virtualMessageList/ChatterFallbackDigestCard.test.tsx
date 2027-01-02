// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import { collapseInternalAgentChatter } from "../../hooks/chat/chatInternalChatter";
import { LiveTurnScope } from "../../features/turnActivity/TurnClock";
import type { InlineLiveActorTurn } from "../../pages/chat/inlineLiveTurnModel";
import { ChatterFallbackDigestCard } from "./ChatterFallbackDigestCard";

const mockT = (key: string, params?: Record<string, unknown>) =>
  params ? `${key}:${JSON.stringify(params)}` : key;
const mockI18n = { language: "en" };

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: mockT, i18n: mockI18n }) }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

const displayNameMap = new Map<string, string>([
  ["foreman", "Foreman"],
  ["peer-a", "Peer A"],
  ["peer-b", "Peer B"],
]);

function msg(
  id: string,
  by: string,
  to: string[],
  text: string,
  ts: string,
  extra: Record<string, unknown> = {},
): LedgerEvent {
  return { id, kind: "chat.message", ts, by, group_id: "g_main", data: { to, text, ...extra } };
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
  vi.clearAllMocks();
});

describe("ChatterFallbackDigestCard", () => {
  it("renders a compact fallback digest when a turn ends with only folded chatter and skips trailing acks", async () => {
    const raw: LedgerEvent[] = [
      msg("u1", "user", ["@foreman"], "Run the migration check", "2027-01-01T10:00:00Z"),
      msg("m1", "foreman", ["peer-a"], "Check DB schema for T120", "2027-01-01T10:00:10Z"),
      msg(
        "m2",
        "peer-a",
        ["foreman"],
        "T120 verified: zero drift across all 4 tables",
        "2027-01-01T10:00:30Z",
      ),
      msg("m3", "foreman", ["peer-a"], "Got it", "2027-01-01T10:00:35Z"),
      msg(
        "m4",
        "foreman",
        ["peer-b"],
        "Cross-group sync for T240 completed cleanly",
        "2027-01-01T10:01:00Z",
      ),
      msg("m5", "peer-b", ["foreman"], "收到", "2027-01-01T10:01:05Z"),
    ];

    const collapsed = collapseInternalAgentChatter(raw, {
      enabled: true,
      choices: new Map(),
      visibleCounts: new Map(),
    });
    const onToggleUpdate = vi.fn();

    await act(async () => {
      root.render(
        <LiveTurnScope groupId="g_main" turns={[]}>
          <ChatterFallbackDigestCard
            messages={collapsed}
            displayNameMap={displayNameMap}
            groupId="g_main"
            groupLabelById={{}}
            taskById={new Map()}
            onToggleUpdate={onToggleUpdate}
          />
        </LiveTurnScope>,
      );
    });

    const card = host.querySelector<HTMLElement>("[data-chatter-fallback-digest]");
    expect(card).not.toBeNull();
    // Skips trailing "Got it" and "收到" to surface substantive outcomes.
    expect(card!.textContent).toContain("T120 verified: zero drift across all 4 tables");
    expect(card!.textContent).toContain("Cross-group sync for T240 completed cleanly");
    expect(card!.textContent).not.toContain("Got it");
    expect(card!.textContent).not.toContain("收到");
    expect(card!.textContent).toContain('internalChatter.fallbackExpandAll:{"count":5}');

    const items = Array.from(
      host.querySelectorAll<HTMLButtonElement>("[data-chatter-fallback-item]"),
    );
    expect(items.length).toBe(2);

    await act(async () => {
      items[0].click();
    });
    expect(onToggleUpdate).toHaveBeenCalledTimes(1);
    expect(onToggleUpdate).toHaveBeenCalledWith(
      items[0].getAttribute("data-chatter-fallback-item"),
      true,
    );

    onToggleUpdate.mockClear();
    await act(async () => {
      host.querySelector<HTMLButtonElement>("[data-chatter-fallback-expand-all]")!.click();
    });
    // Expands every collapsed row in the trailing run, including filtered solo acks.
    expect(onToggleUpdate).toHaveBeenCalledTimes(4);
  });

  it("hides automatically when an explicit reply to user arrives, during active turns, or for a single solo row", async () => {
    const baseRaw: LedgerEvent[] = [
      msg("u1", "user", ["@foreman"], "Check status", "2027-01-01T10:00:00Z"),
      msg("m1", "foreman", ["peer-a"], "Check status", "2027-01-01T10:00:10Z"),
      msg("m2", "peer-a", ["foreman"], "All checks green", "2027-01-01T10:00:20Z"),
    ];

    // 1. Active turn suppresses digest
    const activeTurn = {
      actorId: "foreman",
      groupId: "g_main",
      phase: "working",
      mode: "structured",
    } as InlineLiveActorTurn;
    const collapsed = collapseInternalAgentChatter(baseRaw, {
      enabled: true,
      choices: new Map(),
      visibleCounts: new Map(),
    });
    await act(async () => {
      root.render(
        <LiveTurnScope groupId="g_main" turns={[activeTurn]}>
          <ChatterFallbackDigestCard
            messages={collapsed}
            displayNameMap={displayNameMap}
            groupId="g_main"
            groupLabelById={{}}
            taskById={new Map()}
            onToggleUpdate={vi.fn()}
          />
        </LiveTurnScope>,
      );
    });
    expect(host.querySelector("[data-chatter-fallback-digest]")).toBeNull();

    // 2. Explicit reply to user dismisses digest
    const withUserReply = collapseInternalAgentChatter(
      [...baseRaw, msg("r1", "foreman", ["user"], "All checks are green.", "2027-01-01T10:00:25Z")],
      { enabled: true, choices: new Map(), visibleCounts: new Map() },
    );
    await act(async () => {
      root.render(
        <LiveTurnScope groupId="g_main" turns={[]}>
          <ChatterFallbackDigestCard
            messages={withUserReply}
            displayNameMap={displayNameMap}
            groupId="g_main"
            groupLabelById={{}}
            taskById={new Map()}
            onToggleUpdate={vi.fn()}
          />
        </LiveTurnScope>,
      );
    });
    expect(host.querySelector("[data-chatter-fallback-digest]")).toBeNull();

    // 3. Single solo collapsed message does not show a redundant card
    const soloCollapsed = collapseInternalAgentChatter(
      [
        msg("u1", "user", ["@foreman"], "Ping", "2027-01-01T10:00:00Z"),
        msg("m1", "foreman", ["peer-a"], "Single internal note", "2027-01-01T10:00:10Z"),
      ],
      { enabled: true, choices: new Map(), visibleCounts: new Map() },
    );
    await act(async () => {
      root.render(
        <LiveTurnScope groupId="g_main" turns={[]}>
          <ChatterFallbackDigestCard
            messages={soloCollapsed}
            displayNameMap={displayNameMap}
            groupId="g_main"
            groupLabelById={{}}
            taskById={new Map()}
            onToggleUpdate={vi.fn()}
          />
        </LiveTurnScope>,
      );
    });
    expect(host.querySelector("[data-chatter-fallback-digest]")).toBeNull();

    // 4. Already-expanded folded group dismisses digest
    const groupId = collapsed.find((row) => row._chatterGroup)?._chatterGroup?.groupId || "";
    const expanded = collapseInternalAgentChatter(baseRaw, {
      enabled: true,
      choices: new Map([[groupId, true]]),
      visibleCounts: new Map(),
    });
    await act(async () => {
      root.render(
        <LiveTurnScope groupId="g_main" turns={[]}>
          <ChatterFallbackDigestCard
            messages={expanded}
            displayNameMap={displayNameMap}
            groupId="g_main"
            groupLabelById={{}}
            taskById={new Map()}
            onToggleUpdate={vi.fn()}
          />
        </LiveTurnScope>,
      );
    });
    expect(host.querySelector("[data-chatter-fallback-digest]")).toBeNull();
  });
});

describe("current turn digest boundaries", () => {
  const prompt = msg("u", "user", ["@foreman"], "Check status", "2027-01-01T10:00:00Z");
  const tail = ["10:01", "10:02", "10:30", "10:31"].map((t, i) =>
    msg("e" + i, "foreman", ["peer-a"], "Check " + i, "2027-01-01T" + t + ":00Z"),
  );

  async function renderRows(events: LedgerEvent[], choices = new Map<string, boolean>()) {
    const messages = collapseInternalAgentChatter(events, {
      enabled: true,
      choices,
      visibleCounts: new Map(),
    });
    await act(async () => {
      root.render(
        <ChatterFallbackDigestCard
          messages={messages}
          displayNameMap={displayNameMap}
          groupId="g_main"
          groupLabelById={{}}
          taskById={new Map()}
          onToggleUpdate={vi.fn()}
        />,
      );
    });
    return host.querySelector<HTMLElement>("[data-chatter-fallback-digest]");
  }

  it.each(["user", "@all", "@user"])(
    "stays hidden after a reply to %s followed by internal work",
    async (target) => {
      const answer = msg("a", "foreman", [target], "Finished", "2027-01-01T10:00:10Z");
      expect(await renderRows([prompt, answer, ...tail])).toBeNull();
      expect(await renderRows([prompt, answer, { ...prompt, id: "u2" }, ...tail])).not.toBeNull();
    },
  );

  it("requires a visible prompt, including scheduled runs and shared humans", async () => {
    expect(await renderRows(tail)).toBeNull();
    expect(
      await renderRows([
        { kind: "system.notify", by: "system", data: { kind: "automation" } },
        ...tail,
      ]),
    ).not.toBeNull();
    expect(await renderRows([{ ...prompt, by: "user:sample" }, ...tail])).not.toBeNull();
  });

  it("expands and counts only the remaining folded messages", async () => {
    const rows = [prompt, ...tail];
    const first = (await renderRows(rows))!
      .querySelector("[data-chatter-fallback-item]")!
      .getAttribute("data-chatter-fallback-item")!;
    const card = await renderRows(rows, new Map([[first, true]]));
    expect(card?.querySelectorAll("[data-chatter-fallback-item]")).toHaveLength(1);
    expect(card?.textContent).toContain('internalChatter.fallbackExpandAll:{"count":2}');
  });
});
