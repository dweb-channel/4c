import { describe, expect, it } from "vite-plus/test";

import type { LedgerEvent } from "../../types";
import {
  computeMessageTurnDurations,
  getMessageRowGrouping,
  shouldShowPreviewTimeDivider,
} from "./grouping";

function message(by: string, ts: string, data: Record<string, unknown> = {}): LedgerEvent {
  return {
    id: `${by}-${ts}`,
    kind: "chat.message",
    by,
    ts,
    data: { text: "Hello", to: ["user"], message_mode: "send", ...data },
  };
}

describe("message row grouping", () => {
  it("separates a change of sender, yours included", () => {
    const agent = message("claude", "2026-11-02T15:00:00Z");
    const user = message("user", "2026-11-02T15:00:30Z", { to: ["claude"] });
    expect(getMessageRowGrouping(agent, user).sameSender).toBe(false);
    expect(getMessageRowGrouping(user, agent).sameSender).toBe(false);
    expect(getMessageRowGrouping(user, { ...user, id: "u2" }).sameSender).toBe(true);
  });

  it("tells apart writers who share one relay sender", () => {
    const remote = (user: string, group = "g_remote") =>
      message("connect:i_remote", "2026-11-02T15:00:00Z", {
        source_platform: "cccc_connect",
        source_user_id: user,
        src_group_id: group,
      });
    expect(getMessageRowGrouping(remote("peer1"), remote("peer2")).sameSender).toBe(false);
    expect(getMessageRowGrouping(remote("peer1"), remote("peer1", "g_other")).sameSender).toBe(
      false,
    );
    expect(getMessageRowGrouping(remote("peer1"), remote("peer1"))).toEqual({
      collapseHeader: true,
      compactSpacing: true,
      sameSender: true,
    });

    const im = (user: string) =>
      message("user", "2026-11-02T15:00:00Z", {
        source_platform: "telegram",
        source_user_id: user,
      });
    expect(getMessageRowGrouping(im("staff-1"), im("staff-2")).sameSender).toBe(false);
    // An ID names its writer only on its own platform.
    const discord = message("user", "2026-11-02T15:00:00Z", {
      source_platform: "discord",
      source_user_id: "staff-1",
    });
    expect(getMessageRowGrouping(im("staff-1"), discord).sameSender).toBe(false);
    expect(getMessageRowGrouping(im("staff-1"), im("staff-1")).sameSender).toBe(true);

    // 相同 by（system 或桥接 ID）下仅 source_user_name / source_user_id / source_platform 不同时必须拆组
    const sysAlice = message("system", "2026-11-02T15:00:00Z", {
      source_platform: "dingtalk",
      source_user_name: "张三",
    });
    const sysBob = message("system", "2026-11-02T15:00:20Z", {
      source_platform: "dingtalk",
      source_user_name: "李四",
    });
    expect(getMessageRowGrouping(sysAlice, sysBob)).toEqual({
      collapseHeader: false,
      compactSpacing: false,
      sameSender: false,
    });
    expect(
      getMessageRowGrouping(sysAlice, { ...sysAlice, id: "sys-2", ts: "2026-11-02T15:00:30Z" }),
    ).toEqual({ collapseHeader: true, compactSpacing: true, sameSender: true });

    const bridgeA = message("dingtalk-bridge-9f3a", "2026-11-02T15:00:00Z", {
      source_platform: "dingtalk",
      source_user_id: "u1",
      source_user_name: "王五",
    });
    const bridgeB = message("dingtalk-bridge-9f3a", "2026-11-02T15:00:15Z", {
      source_platform: "dingtalk",
      source_user_id: "u2",
      source_user_name: "赵六",
    });
    const bridgeFeishu = message("dingtalk-bridge-9f3a", "2026-11-02T15:00:20Z", {
      source_platform: "feishu",
      source_user_id: "u1",
      source_user_name: "王五",
    });
    expect(getMessageRowGrouping(bridgeA, bridgeB).sameSender).toBe(false);
    expect(getMessageRowGrouping(bridgeA, bridgeFeishu).sameSender).toBe(false);
    expect(
      getMessageRowGrouping(bridgeA, { ...bridgeA, id: "bridge-2", ts: "2026-11-02T15:00:25Z" })
        .collapseHeader,
    ).toBe(true);

    // 本机网页 user 与 IM 转入 user 拆组
    const localUser = message("user", "2026-11-02T15:00:00Z", { to: ["dev"] });
    expect(getMessageRowGrouping(localUser, im("staff-1")).sameSender).toBe(false);
  });

  it("does not join a message to anything but a message", () => {
    const notice: LedgerEvent = { id: "n1", kind: "system.notify", by: "claude", data: {} };
    expect(
      getMessageRowGrouping(notice, message("claude", "2026-11-02T15:00:00Z")).sameSender,
    ).toBe(false);
    expect(getMessageRowGrouping(undefined, message("claude", "2026-11-02T15:00:00Z"))).toEqual({
      collapseHeader: false,
      compactSpacing: false,
      sameSender: false,
    });
  });

  it("shows preview time dividers on the first message and after >= 5 minute gaps", () => {
    const first = message("user", "2026-11-02T15:00:00Z");
    const withinFiveMin = message("claude", "2026-11-02T15:04:59Z");
    const afterFiveMin = message("user", "2026-11-02T15:09:59Z");
    const notice: LedgerEvent = {
      id: "n2",
      kind: "system.notify",
      by: "system",
      ts: "2026-11-02T15:20:00Z",
      data: {},
    };

    expect(shouldShowPreviewTimeDivider(undefined, first)).toBe(true);
    expect(shouldShowPreviewTimeDivider(first, withinFiveMin)).toBe(false);
    expect(shouldShowPreviewTimeDivider(withinFiveMin, afterFiveMin)).toBe(true);
    expect(shouldShowPreviewTimeDivider(first, notice)).toBe(false);
  });

  it("computes end-to-end turn elapsed durations from reply_to and adjacent user prompts", () => {
    const u1 = { ...message("user", "2026-11-02T15:00:00.000Z", { to: ["@foreman"] }), id: "u1" };
    const a1 = { ...message("claude", "2026-11-02T15:00:06.200Z", { reply_to: "u1" }), id: "a1" };
    // Second reply to the same user prompt measures incremental time from a1, not double-counting
    const a2 = { ...message("claude", "2026-11-02T15:01:18.200Z", { reply_to: "u1" }), id: "a2" };
    // PTY fallback without reply_to immediately following a user prompt
    const u2 = { ...message("user", "2026-11-02T15:05:00.000Z", { to: ["claude"] }), id: "u2" };
    const a3 = { ...message("claude", "2026-11-02T15:05:31.000Z"), id: "a3" };

    expect(computeMessageTurnDurations([u1, a1, a2, u2, a3])).toEqual([
      "",
      "6s",
      "1m 12s",
      "",
      "31s",
    ]);

    // Walks across folded _chatterGroup rows, ignores prompts addressed strictly to another actor, and skips cross-group relays
    const uToPeerA = {
      ...message("user", "2026-11-02T15:10:00.000Z", { to: ["peer-a"] }),
      id: "u-pa",
    };
    const foldedChatter = {
      id: "chatter-1",
      kind: "chat.message",
      by: "foreman",
      ts: "2026-11-02T15:10:05.000Z",
      data: {},
      _chatterGroup: {
        groupId: "cg-1",
        events: [
          {
            ...message("foreman", "2026-11-02T15:10:05.000Z", { to: ["peer-a"] }),
            id: "inner-dispatch",
          },
        ],
        senders: ["foreman"],
        recipients: ["peer-a"],
      },
    };
    const peerBUnrelated = { ...message("peer-b", "2026-11-02T15:10:12.000Z"), id: "pb-1" };
    const peerAReply = { ...message("peer-a", "2026-11-02T15:10:20.000Z"), id: "pa-1" };
    const peerAReplyInner = {
      ...message("peer-a", "2026-11-02T15:10:29.000Z", { reply_to: "inner-dispatch" }),
      id: "pa-2",
    };
    const crossGroupRelay = {
      ...message("claude", "2026-11-02T15:10:35.000Z", {
        reply_to: "u-pa",
        src_group_id: "g_other",
      }),
      id: "xg-1",
    };

    expect(
      computeMessageTurnDurations([
        uToPeerA,
        foldedChatter,
        peerBUnrelated,
        peerAReply,
        peerAReplyInner,
        crossGroupRelay,
      ]),
    ).toEqual(["", "", "", "20s", "24s", ""]);
  });
});
