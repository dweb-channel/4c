import { expect, it } from "vite-plus/test";
import { usePinStore } from "../../features/pins/pinStore";
import type { LedgerEvent } from "../../types";
import {
  matchesChatFilters,
  matchesDirectMemberChat,
  pinnedEmptyKey,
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

it("matchesDirectMemberChat only keeps direct 1-on-1 messages between user and the selected member", () => {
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

  // 屏蔽该成员与其他成员的内部协作，以及你单独发给其他成员的消息
  expect(matchesDirectMemberChat(mk("design", ["dev"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("dev", ["design"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("user", ["dev"]), "design", "peer")).toBe(false);
  expect(matchesDirectMemberChat(mk("dev", ["user"]), "design", "peer")).toBe(false);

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
