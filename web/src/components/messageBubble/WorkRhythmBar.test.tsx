// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { HeadlessPreviewSession, StreamingActivity } from "../../types";
import { WorkRhythmBar } from "./WorkRhythmBar";
import { resolveBubbleRhythmActivities } from "./workRhythmActivities";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

function makeActivity(id: string, summary: string, ts: string): StreamingActivity {
  return { id, kind: "tool", status: "completed", summary, ts };
}

describe("resolveBubbleRhythmActivities", () => {
  it("never bleeds an earlier turn's cached activities onto a later no-tool reply after a stopped turn", () => {
    const turn1Tool = makeActivity("a1", "cccc_task", "2026-12-25T10:00:05Z");
    const sessions: HeadlessPreviewSession[] = [
      {
        actorId: "agy-1",
        pendingEventId: "user-msg-1",
        currentStreamId: "s-1",
        phase: "completed",
        streamPhase: "final_answer",
        updatedAt: "2026-12-25T10:00:10Z",
        latestText: "已更新任务板",
        transcriptBlocks: [],
        activities: [turn1Tool],
      },
    ];

    // 第 1 轮（replyToEventId === "user-msg-1"）命中精确 session，应展示工具活动。
    expect(
      resolveBubbleRhythmActivities({
        msgActivities: [],
        replyToEventId: "user-msg-1",
        eventTs: "2026-12-25T10:00:11Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual([turn1Tool]);

    // 第 2 轮被停止，第 3 轮（user-msg-3）在 20 秒内收到无工具调用的普通回复：
    // 绝不能把 user-msg-1 的 cccc_task 活动或 fallbackActorActivities 错挂到第 3 轮消息上。
    expect(
      resolveBubbleRhythmActivities({
        msgActivities: [],
        replyToEventId: "user-msg-3",
        eventTs: "2026-12-25T10:00:30Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual([]);
  });

  it("respects an empty exact-match session for the current turn instead of falling back", () => {
    const turn1Tool = makeActivity("a1", "cccc_task", "2026-12-25T10:00:05Z");
    const sessions: HeadlessPreviewSession[] = [
      {
        actorId: "agy-1",
        pendingEventId: "user-msg-1",
        currentStreamId: "s-1",
        phase: "completed",
        streamPhase: "final_answer",
        updatedAt: "2026-12-25T10:00:10Z",
        latestText: "turn 1",
        transcriptBlocks: [],
        activities: [turn1Tool],
      },
      {
        actorId: "agy-1",
        pendingEventId: "user-msg-3",
        currentStreamId: "s-3",
        phase: "completed",
        streamPhase: "final_answer",
        updatedAt: "2026-12-25T10:00:25Z",
        latestText: "普通文字回复",
        transcriptBlocks: [],
        activities: [],
      },
    ];

    expect(
      resolveBubbleRhythmActivities({
        msgActivities: [],
        replyToEventId: "user-msg-3",
        eventTs: "2026-12-25T10:00:26Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual([]);
  });
});

describe("WorkRhythmBar touch visibility", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("renders a visible expand chevron without requiring hover", async () => {
    await act(async () => {
      root.render(
        <WorkRhythmBar
          activities={[makeActivity("a1", "cccc_task", "2026-12-25T10:00:05Z")]}
          messageTs="2026-12-25T10:00:10Z"
        />,
      );
    });
    const chevron = host.querySelector<SVGElement>("[data-work-rhythm-bar] svg");
    expect(chevron).not.toBeNull();
    expect(chevron?.getAttribute("class")).toContain("opacity-60");
    expect(chevron?.getAttribute("class")).not.toContain("opacity-0");
  });
});
