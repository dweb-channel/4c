import { expect, it } from "vite-plus/test";
import { usePinStore } from "../../features/pins/pinStore";
import type { LedgerEvent } from "../../types";
import {
  matchesChatFilters,
  matchesDirectMemberChat,
  pinnedEmptyKey,
  replyTargetMatchesDirectMember,
  shownChatFilter,
} from "./chatMessageFilters";

it("matches Pinned by the Group's pins, combined with the sender set", () => {
  usePinStore.getState().replace("g1", [{ event_id: "e1", pinned_at: "2026-11-03T00:00:00Z" }]);
  const pinned = { id: "e1", group_id: "g1", by: "leader", data: {} } as LedgerEvent;
  expect(matchesChatFilters(pinned, "pinned", [])).toBe(true);
  expect(matchesChatFilters(pinned, "pinned", ["leader", "peer"])).toBe(true);
  expect(matchesChatFilters(pinned, "pinned", ["peer"])).toBe(false);
  expect(matchesChatFilters({ ...pinned, id: "e2" }, "pinned", [])).toBe(false);
  expect(matchesChatFilters({ ...pinned, group_id: "g2" }, "pinned", [])).toBe(false);
});

it("shows All for a stored filter whose tab is not offered", () => {
  const all = { pinned: true, attachments: true };
  expect(shownChatFilter("pinned", all)).toBe("pinned");
  expect(shownChatFilter("pinned", { ...all, pinned: false })).toBe("all");
  expect(shownChatFilter("attachments", all)).toBe("attachments");
  // An exhibit shows no filter tabs, so a remembered Attachments view would have no way out.
  expect(shownChatFilter("attachments", { ...all, attachments: false })).toBe("all");
  expect(shownChatFilter("user", { pinned: false, attachments: false })).toBe("user");
});

it("says a Group has no pinned messages only when it has none", () => {
  expect(pinnedEmptyKey(false, 0)).toBe("pins.empty");
  // Not known yet is not none.
  expect(pinnedEmptyKey(false, null)).toBeUndefined();
  // Two pins exist, but the sender filter hides them or they can no longer be read.
  expect(pinnedEmptyKey(false, 2)).toBeUndefined();
  expect(pinnedEmptyKey(true, 2)).toBe("pins.loadFailed");
});

it("keeps only chat messages that carry attachments under Attachments, combined with senders", () => {
  const file = { path: "state/blobs/0123_report.pdf", title: "report.pdf" };
  const message = {
    kind: "chat.message",
    by: "leader",
    data: { text: "see the report", attachments: [file] },
  } as LedgerEvent;
  expect(matchesChatFilters(message, "attachments", [])).toBe(true);
  expect(matchesChatFilters(message, "attachments", ["leader"])).toBe(true);
  expect(matchesChatFilters(message, "attachments", ["peer"])).toBe(false);
  expect(
    matchesChatFilters({ ...message, data: { text: "x", attachments: [] } }, "attachments", []),
  ).toBe(false);
  expect(
    matchesChatFilters({ ...message, data: { text: "x", attachments: "a" } }, "attachments", []),
  ).toBe(false);
  expect(matchesChatFilters({ ...message, kind: "system.notify" }, "attachments", [])).toBe(false);
});

it("matchesDirectMemberChat keeps 1-on-1 messages plus member collaboration and cross-group traffic", () => {
  const mk = (by: string, to: string[], kind: LedgerEvent["kind"] = "chat.message") =>
    ({ kind, by, data: { text: "hi", to } }) as LedgerEvent;

  // 你发给该成员 / 该成员发给你（含未显式写 to 的默认用户回复）
  expect(matchesDirectMemberChat(mk("user", ["design"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("design", ["user"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("design", []), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("design", ["@all"]), "design", "peer")).toBe(true);

  // 你群发覆盖到该成员（@all / 按角色 @peers / @foreman）
  expect(matchesDirectMemberChat(mk("user", ["@all"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("user", ["@peers"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("user", ["@foreman"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("user", ["@foreman"]), "claude-1", "foreman")).toBe(true);
  expect(matchesDirectMemberChat(mk("user", []), "claude-1", "foreman")).toBe(true);
  expect(matchesDirectMemberChat(mk("user", []), "design", "peer")).toBe(false);

  // 涉及该成员的同群协作消息保留（在成员 Tab 中默认折叠展示），无关成员消息仍屏蔽
  expect(matchesDirectMemberChat(mk("design", ["dev"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("dev", ["design"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("dev", ["@peers"]), "design", "peer")).toBe(true);
  expect(matchesDirectMemberChat(mk("dev", ["@foreman"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("dev", ["claude-1"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("user", ["dev"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("dev", ["user"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("dev", ["@all"]), "design", "peer")).toBe(false);

  // 涉及该成员的跨群外发与入站保留，其他成员/用户发往外群（即使目标群有同名成员）仍屏蔽
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "design",
        data: { text: "sync", to: ["tibo"], dst_group_id: "g_dispatch", dst_to: ["tibo"] },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "connect:12D3KooW",
        data: {
          text: "reply",
          to: ["design"],
          src_group_id: "g_dispatch",
          connect_message: { sender: { id: "tibo" } },
        },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "dev",
        data: {
          text: "other outbound",
          to: ["design"],
          dst_group_id: "g_other",
          dst_to: ["design"],
        },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(false);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "user",
        data: { text: "user cross", to: ["design"], dst_group_id: "g_other", dst_to: ["design"] },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(false);

  // 共享群组：人类发言与收件人使用 user:<handle>，且公屏消息带有 group_chat: true
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "user:alice",
        data: { text: "hi", to: ["design"] },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "design",
        data: { text: "reply", to: ["user:alice"] },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "user:alice",
        data: { text: "public", to: [], group_chat: true },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "design",
        data: { text: "public reply", to: ["dev"], group_chat: true },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      {
        kind: "chat.message",
        by: "user:alice",
        data: { text: "other", to: ["dev"] },
      } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(false);

  // 系统通知仅保留指向该成员或全员的提醒
  expect(
    matchesDirectMemberChat(
      { kind: "system.notify", by: "system", data: { target_actor_id: "design" } } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(true);
  expect(
    matchesDirectMemberChat(
      { kind: "system.notify", by: "system", data: { target_actor_id: "dev" } } as LedgerEvent,
      "design",
      "peer",
    ),
  ).toBe(false);
});

it("replyTargetMatchesDirectMember keeps matching/cross-group replies and rejects stale local replies", () => {
  const events: LedgerEvent[] = [
    {
      id: "e-a",
      kind: "chat.message",
      by: "dev",
      data: { text: "from dev", to: ["user"] },
    } as LedgerEvent,
    {
      id: "e-b",
      kind: "chat.message",
      by: "design",
      data: { text: "from design", to: ["user"] },
    } as LedgerEvent,
    {
      id: "e-u-a",
      kind: "chat.message",
      by: "user",
      data: { text: "to dev", to: ["dev"] },
    } as LedgerEvent,
    {
      id: "e-u-b",
      kind: "chat.message",
      by: "user",
      data: { text: "to design", to: ["design"] },
    } as LedgerEvent,
  ];

  // 同成员对话消息保留
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-b", by: "design", text: "from design" },
      "design",
      "peer",
      events,
    ),
  ).toBe(true);
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-u-b", by: "user", text: "to design" },
      "design",
      "peer",
      events,
    ),
  ).toBe(true);

  // 切到另一成员 Tab 后，旧成员对话消息与 Chet 回复判定为不匹配（应自动清理）
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-a", by: "dev", text: "from dev" },
      "design",
      "peer",
      events,
    ),
  ).toBe(false);
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-u-a", by: "user", text: "to dev" },
      "design",
      "peer",
      events,
    ),
  ).toBe(false);
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-chet", by: "Chet", text: "hi", toChet: true },
      "design",
      "peer",
      events,
    ),
  ).toBe(false);

  // 跨群与 Connect 固定回复不受本地成员 Tab 清理影响
  expect(
    replyTargetMatchesDirectMember(
      {
        eventId: "e-remote",
        by: "dev",
        text: "remote",
        crossGroup: { groupId: "g2", to: ["dev"], direction: "incoming" },
      },
      "design",
      "peer",
      events,
    ),
  ).toBe(true);
  expect(
    replyTargetMatchesDirectMember(
      { eventId: "e-connect", by: "dev", text: "connect", connectInstanceId: "inst-1" },
      "design",
      "peer",
      events,
    ),
  ).toBe(true);
});
