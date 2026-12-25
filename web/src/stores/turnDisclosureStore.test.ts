import { beforeEach, describe, expect, it } from "vite-plus/test";
import {
  TURN_DISCLOSURE_MAX_ENTRIES,
  buildTurnDisclosureKey,
  useTurnDisclosureStore,
} from "./turnDisclosureStore";

describe("turnDisclosureStore", () => {
  beforeEach(() => {
    useTurnDisclosureStore.getState().clear();
  });

  it("builds a stable shared key only when group, actor, and turnEventId are all non-empty", () => {
    expect(buildTurnDisclosureKey("g1", "claude-1", "ev-1")).toBe("g1:claude-1:ev-1");
    expect(buildTurnDisclosureKey("g1", "claude-1", "")).toBeNull();
    expect(buildTurnDisclosureKey("", "claude-1", "ev-1")).toBeNull();
    expect(buildTurnDisclosureKey("g1", null, "ev-1")).toBeNull();
  });

  it("enforces an LRU cap of 64 entries and keeps recently touched turns", () => {
    const store = useTurnDisclosureStore.getState();
    for (let i = 0; i < TURN_DISCLOSURE_MAX_ENTRIES; i += 1) {
      store.setOpen(`g1:a:ev-${i}`, true);
    }
    // 刷新 ev-0 为最近访问，避免被淘汰。
    store.setOpen("g1:a:ev-0", true);
    // 再写入 6 条新记录，淘汰最旧的 ev-1..ev-6。
    for (let i = 0; i < 6; i += 1) {
      store.setOpen(`g1:a:new-${i}`, true);
    }

    const entries = useTurnDisclosureStore.getState().entries;
    expect(entries.size).toBe(TURN_DISCLOSURE_MAX_ENTRIES);
    expect(entries.get("g1:a:ev-0")).toBe(true);
    expect(entries.has("g1:a:ev-1")).toBe(false);
    expect(entries.has("g1:a:ev-6")).toBe(false);
    expect(entries.get("g1:a:ev-7")).toBe(true);
    expect(entries.get("g1:a:new-5")).toBe(true);
  });
});
