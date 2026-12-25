import { describe, expect, it } from "vite-plus/test";
import type { LedgerEvent } from "../types";
import { isAdjacentReply, shouldSuppressDirectRoute } from "./virtualMessageListHelpers";

describe("shouldSuppressDirectRoute", () => {
  const userToDesign: LedgerEvent = {
    id: "m1",
    kind: "chat.message",
    by: "user",
    ts: "2026-12-25T10:00:00Z",
    data: { text: "hello", to: ["design"] },
  };
  const sharedUserToDesign: LedgerEvent = {
    id: "m2",
    kind: "chat.message",
    by: "user:alice",
    ts: "2026-12-25T10:00:01Z",
    data: { text: "hello", to: ["design"] },
  };
  const userToAll: LedgerEvent = {
    id: "m3",
    kind: "chat.message",
    by: "user",
    ts: "2026-12-25T10:00:02Z",
    data: { text: "everyone", to: ["@all"] },
  };
  const designToUser: LedgerEvent = {
    id: "m4",
    kind: "chat.message",
    by: "design",
    ts: "2026-12-25T10:00:03Z",
    data: { text: "hi", to: ["user"] },
  };

  it("keeps You -> member in multi-member Messages tab and hides it in that member's 1v1 tab", () => {
    expect(shouldSuppressDirectRoute(userToDesign, 3, null)).toBe(false);
    expect(shouldSuppressDirectRoute(userToDesign, 3, "design")).toBe(true);
    expect(shouldSuppressDirectRoute(userToDesign, 3, "dev")).toBe(false);

    expect(shouldSuppressDirectRoute(sharedUserToDesign, 3, null)).toBe(false);
    expect(shouldSuppressDirectRoute(sharedUserToDesign, 3, "design")).toBe(true);

    expect(shouldSuppressDirectRoute(userToAll, 3, "design")).toBe(false);
    expect(shouldSuppressDirectRoute(designToUser, 3, null)).toBe(true);
    expect(shouldSuppressDirectRoute(designToUser, 3, "design")).toBe(true);
  });

  it("detects adjacent replies", () => {
    const reply: LedgerEvent = {
      id: "m5",
      kind: "chat.message",
      by: "design",
      ts: "2026-12-25T10:00:04Z",
      data: { text: "ok", reply_to: "m1" },
    };
    expect(isAdjacentReply(userToDesign, reply)).toBe(true);
    expect(isAdjacentReply(userToAll, reply)).toBe(false);
  });
});
