import { describe, expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import {
  collapseInternalAgentChatter,
  countInternalAgentChatter,
  findChatterGroupIdForEvent,
  isInternalAgentChatter,
} from "./chatInternalChatter";

function msg(
  id: string,
  by: string,
  to: string[],
  extra?: Partial<LedgerEvent> & { dataExtra?: Record<string, unknown> },
): LedgerEvent {
  return {
    id,
    ts: `2026-12-23T11:00:0${id.slice(-1)}Z`,
    kind: "chat.message",
    group_id: "g1",
    by,
    data: { text: `msg ${id}`, to, ...(extra?.dataExtra ?? {}) },
    ...extra,
  };
}

describe("chatInternalChatter", () => {
  it("classifies pure agent-to-agent messages as internal chatter and keeps user/broadcast/question messages visible", () => {
    expect(isInternalAgentChatter(msg("1", "claude-1", ["design"]))).toBe(true);
    expect(isInternalAgentChatter(msg("2", "design", ["claude-1", "agy"]))).toBe(true);
    expect(isInternalAgentChatter(msg("3", "user", ["claude-1"]))).toBe(false);
    expect(isInternalAgentChatter(msg("4", "design", ["user"]))).toBe(false);
    expect(isInternalAgentChatter(msg("5", "design", ["@user"]))).toBe(false);
    expect(isInternalAgentChatter(msg("6", "claude-1", ["@all"]))).toBe(false);
    expect(isInternalAgentChatter(msg("7", "claude-1", []))).toBe(false);
    expect(
      isInternalAgentChatter(
        msg("8", "claude-1", ["design"], { dataExtra: { question: { v: 1, prompt: "pick one" } } }),
      ),
    ).toBe(false);
    expect(isInternalAgentChatter(msg("9", "claude-1", ["design"], { _streaming: true }))).toBe(
      false,
    );
    expect(
      isInternalAgentChatter(
        msg("10", "claude-1", ["design"], { dataExtra: { dst_group_id: "g2" } }),
      ),
    ).toBe(false);
  });

  it("collapses contiguous internal segments into single placeholder rows and preserves surrounding user messages", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
      msg("e5", "testagy", ["claude-1"]),
    ];
    const collapsed = collapseInternalAgentChatter(events, { enabled: true });
    expect(collapsed).toHaveLength(4);
    expect(collapsed[0].id).toBe("e1");
    expect(collapsed[1]._chatterGroup?.groupId).toBe("chatter:e2");
    expect(collapsed[1]._chatterGroup?.events.map((e) => e.id)).toEqual(["e2", "e3"]);
    expect(collapsed[1]._chatterGroup?.senders).toEqual(["claude-1", "design"]);
    expect(collapsed[2].id).toBe("e4");
    expect(collapsed[3]._chatterGroup?.groupId).toBe("chatter:e5");
    expect(collapsed[3]._chatterGroup?.events.map((e) => e.id)).toEqual(["e5"]);
  });

  it("reveals segments that are explicitly expanded or contain a jump/highlight target", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
    ];

    const expanded = collapseInternalAgentChatter(events, {
      enabled: true,
      expandedGroupIds: new Set(["chatter:e2"]),
    });
    expect(expanded.map((e) => e.id)).toEqual(["e1", "e2", "e3", "e4"]);
    expect(expanded[1]._chatterExpandedHeader).toEqual({
      groupId: "chatter:e2",
      count: 2,
      senders: ["claude-1", "design"],
    });

    const revealedByJump = collapseInternalAgentChatter(events, {
      enabled: true,
      keepVisibleIds: new Set(["e3"]),
    });
    expect(revealedByJump.map((e) => e.id)).toEqual(["e1", "e2", "e3", "e4"]);
    expect(revealedByJump[1]._chatterExpandedHeader?.groupId).toBe("chatter:e2");
  });

  it("counts internal chatter segments and resolves target event ids back to their group id", () => {
    const events = [
      msg("e1", "user", ["claude-1"]),
      msg("e2", "claude-1", ["design"]),
      msg("e3", "design", ["claude-1"]),
      msg("e4", "claude-1", ["user"]),
      msg("e5", "testagy", ["claude-1"]),
    ];
    expect(countInternalAgentChatter(events)).toEqual({ groups: 2, messages: 3 });
    expect(findChatterGroupIdForEvent(events, "e3")).toBe("chatter:e2");
    expect(findChatterGroupIdForEvent(events, "e5")).toBe("chatter:e5");
    expect(findChatterGroupIdForEvent(events, "e1")).toBeNull();
  });
});
