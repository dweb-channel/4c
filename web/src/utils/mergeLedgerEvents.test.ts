import { describe, expect, it } from "vite-plus/test";

import type { LedgerEvent } from "../types";
import { mergeLedgerEvents } from "./mergeLedgerEvents";

describe("mergeLedgerEvents", () => {
  it("hydrates existing source messages when a later receipt arrives", () => {
    const existing: LedgerEvent = {
      id: "evt_src",
      ts: "2026-01-01T00:00:01.000Z",
      kind: "chat.message",
      data: { text: "relay ping", dst_group_id: "g_dst" },
    };
    const receipt: LedgerEvent = {
      id: "evt_receipt",
      ts: "2026-01-01T00:00:02.000Z",
      kind: "chat.cross_group_receipt",
      data: {
        source_event_id: "evt_src",
        dst_group_id: "g_dst",
        dst_event_id: "evt_dst",
        status: "sent",
      },
    };

    const merged = mergeLedgerEvents([existing], [receipt], 100);

    expect(merged).toHaveLength(1);
    expect(merged[0].id).toBe("evt_src");
    expect(merged[0].data).toMatchObject({
      text: "relay ping",
      dst_group_id: "g_dst",
      dst_event_id: "evt_dst",
    });
  });
});

it("keeps each cancellation outcome independent of delivery across replay", () => {
  const source: LedgerEvent = {
    id: "source",
    kind: "chat.message",
    data: { text: "question", dst_instance_id: "remote" },
    _connect_delivery: { state: "sent", remote_event_id: "remote-message" },
  };
  const cancel: LedgerEvent = {
    id: "cancel",
    kind: "chat.reply_request.cancelled",
    data: { source_event_id: "source", connect_cancel: { delivery_id: "cancel-job" } },
  };
  const pending = mergeLedgerEvents([source], [cancel], 100);
  expect(pending.find((e) => e.id === "source")?._connect_cancellation?.state).toBe("queued");

  for (const state of ["sent", "failed", "unconfirmed"] as const) {
    const receipt: LedgerEvent = {
      id: "receipt",
      kind: "chat.cross_group_receipt",
      data: {
        source_event_id: "cancel",
        original_event_id: "source",
        transport: "connect",
        action: "cancel",
        status: state,
        remote_event_id: "remote-control",
      },
    };
    const final = mergeLedgerEvents(pending, [receipt], 100);
    const replayed = mergeLedgerEvents(final, [source, cancel], 100).find(
      (event) => event.id === "source",
    );
    expect(replayed?._connect_cancellation?.state, state).toBe(state);
    expect(replayed?._connect_delivery, state).toEqual(source._connect_delivery);
    expect(replayed?.data?.remote_event_id, state).not.toBe("remote-control");
  }
});

it("keeps retired Bridge reply suppression across receipt projection and raw replay", async () => {
  const { getReplyEventId } = await import("./chatReply");
  const source: LedgerEvent = {
    id: "old-source",
    kind: "chat.message",
    by: "user",
    data: { text: "Old remote request", dst_group_id: "colliding-local-group" },
  };
  const receipt: LedgerEvent = {
    id: "retired-receipt",
    kind: "chat.cross_group_receipt",
    by: "system",
    data: { source_event_id: source.id, status: "unconfirmed", group_bridge_retired: true },
  };
  const projected = mergeLedgerEvents([source], [receipt], 100);
  expect(projected).toHaveLength(1);
  expect(projected[0]._retired_bridge).toBe(true);
  expect(projected[0].data).toEqual(source.data);
  expect(getReplyEventId(projected[0])).toBe("");
  const replayed = mergeLedgerEvents(projected, [source], 100);
  expect(getReplyEventId(replayed[0])).toBe("");
});

it("keeps replies after their parent message even when cross-machine clocks skew backwards", () => {
  const question: LedgerEvent = {
    id: "evt_q",
    ts: "2026-12-31T09:29:28.509989Z",
    kind: "chat.message",
    by: "user",
    data: { text: "Why can orca access project files?" },
  };
  const reply: LedgerEvent = {
    id: "evt_r",
    ts: "2026-12-31T09:29:24.733405Z",
    kind: "chat.message",
    by: "remote-chet",
    data: { text: "Working directory and permissions are separate.", reply_to: "evt_q" },
  };
  const followUpReply: LedgerEvent = {
    id: "evt_r2",
    ts: "2026-12-31T09:29:26.100000Z",
    kind: "chat.message",
    by: "user",
    data: { text: "Follow-up on that reply", reply_to: "evt_r" },
  };
  const laterMessage: LedgerEvent = {
    id: "evt_next",
    ts: "2026-12-31T09:30:30.029556Z",
    kind: "chat.message",
    by: "user",
    data: { text: "Next unrelated question" },
  };

  const merged = mergeLedgerEvents([], [reply, followUpReply, laterMessage, question], 100);
  expect(merged.map((e) => e.id)).toEqual(["evt_q", "evt_r", "evt_r2", "evt_next"]);
});

it("handles cyclic reply_to references safely without throwing", () => {
  const a: LedgerEvent = {
    id: "evt_a",
    ts: "2026-12-31T09:00:02.000Z",
    kind: "chat.message",
    data: { text: "A", reply_to: "evt_b" },
  };
  const b: LedgerEvent = {
    id: "evt_b",
    ts: "2026-12-31T09:00:01.000Z",
    kind: "chat.message",
    data: { text: "B", reply_to: "evt_a" },
  };

  const merged = mergeLedgerEvents([], [a, b], 100);
  expect(merged).toHaveLength(2);
  expect(new Set(merged.map((e) => e.id))).toEqual(new Set(["evt_a", "evt_b"]));
});

it("orders a reverse chain deeper than the JavaScript call stack", () => {
  const chain: LedgerEvent[] = Array.from({ length: 20_000 }, (_, i) => ({
    id: String(i),
    ts: "2026-12-31T09:00:00Z",
    kind: "chat.message",
    data: i ? { reply_to: String(i - 1) } : {},
  }));
  const sorted = mergeLedgerEvents([], chain.reverse(), chain.length);
  expect(sorted.length).toBe(chain.length);
  expect(sorted.every((event, i) => event.id === String(i))).toBe(true);
});

it("keeps an undated parent ahead of its dated reply", () => {
  const question: LedgerEvent = { id: "q", ts: "", kind: "chat.message", data: {} };
  const reply: LedgerEvent = {
    id: "r",
    ts: "2026-12-31T09:00:00Z",
    kind: "chat.message",
    data: { reply_to: "q" },
  };
  expect(mergeLedgerEvents([], [reply, question], 10).map((e) => e.id)).toEqual(["q", "r"]);
});
