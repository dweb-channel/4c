// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { HeadlessPreviewSession, StreamingActivity } from "../../types";
import { buildTurnDisclosureKey, useTurnDisclosureStore } from "../../stores/turnDisclosureStore";
import { WorkRhythmBar } from "./WorkRhythmBar";
import { resolveBubbleRhythmActivities, resolveBubbleTurnTrace } from "./workRhythmActivities";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

function makeActivity(id: string, summary: string, ts: string): StreamingActivity {
  return { id, kind: "tool", status: "completed", summary, ts };
}

describe("resolveBubbleRhythmActivities & resolveBubbleTurnTrace", () => {
  it("never bleeds an earlier turn's cached activities or thinking onto a later no-tool reply after a stopped turn", () => {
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
        transcriptBlocks: [
          {
            id: "th-1",
            streamId: "s-1",
            streamPhase: "thinking",
            text: "先核对任务板再更新状态。",
            updatedAt: "2026-12-25T10:00:04Z",
            completed: true,
            transient: true,
          },
        ],
        activities: [turn1Tool],
      },
    ];

    // 第 1 轮（replyToEventId === "user-msg-1"）命中精确 session，应同时展示工具活动与思考摘要。
    expect(
      resolveBubbleTurnTrace({
        msgActivities: [],
        replyToEventId: "user-msg-1",
        eventTs: "2026-12-25T10:00:11Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual({
      activities: [turn1Tool],
      thoughtText: "先核对任务板再更新状态。",
      turnEventId: "user-msg-1",
    });

    // 第 2 轮被停止，第 3 轮（user-msg-3）在 20 秒内收到无工具无思考的普通回复：
    // 绝不能把 user-msg-1 的 cccc_task 或思考摘要串到第 3 轮消息上。
    expect(
      resolveBubbleTurnTrace({
        msgActivities: [],
        replyToEventId: "user-msg-3",
        eventTs: "2026-12-25T10:00:30Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual({ activities: [], thoughtText: "", turnEventId: "user-msg-3" });

    // 同一时间窗口内不带 reply_to 的独立消息也绝不能反向借用绑定了 pendingEventId 的回合缓存。
    expect(
      resolveBubbleTurnTrace({
        msgActivities: [],
        replyToEventId: "",
        eventTs: "2026-12-25T10:00:08Z",
        actorPreviewSessions: sessions,
        fallbackActorActivities: [turn1Tool],
      }),
    ).toEqual({ activities: [], thoughtText: "", turnEventId: "" });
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

describe("WorkRhythmBar disclosure continuity & accessibility", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    useTurnDisclosureStore.getState().clear();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("keeps closed disclosure inert/overflow-hidden and renders a visible chevron on touch", async () => {
    await act(async () => {
      root.render(
        <WorkRhythmBar
          activities={[makeActivity("a1", "cccc_task", "2026-12-25T10:00:05Z")]}
          thoughtText="先核对契约再更新状态"
          messageTs="2026-12-25T10:00:10Z"
        />,
      );
    });
    const chevron = host.querySelector<SVGElement>("[data-work-rhythm-bar] button svg");
    expect(chevron?.getAttribute("class")).toContain("opacity-60");
    expect(chevron?.getAttribute("class")).not.toContain("opacity-0");

    const disclosure = host.querySelector<HTMLElement>("[data-smooth-disclosure]")!;
    expect(disclosure.dataset.smoothDisclosure).toBe("closed");
    expect(disclosure.hasAttribute("inert")).toBe(true);
    expect(disclosure.getAttribute("aria-hidden")).toBe("true");
    expect(disclosure.firstElementChild?.className).toContain("overflow-hidden");
  });

  it("preserves open state across live-to-settled handoff via shared disclosureKey and bounds thinking height", async () => {
    const key = buildTurnDisclosureKey("g1", "claude-1", "u-10")!;
    useTurnDisclosureStore.getState().setOpen(key, true);

    await act(async () => {
      root.render(
        <WorkRhythmBar
          activities={[]}
          thoughtText="这是一段很长的思考摘要，应保持在限高滚动容器内。"
          disclosureKey={key}
          messageTs="2026-12-25T10:00:10Z"
        />,
      );
    });

    const disclosure = host.querySelector<HTMLElement>("[data-smooth-disclosure]")!;
    expect(disclosure.dataset.smoothDisclosure).toBe("open");
    expect(disclosure.hasAttribute("inert")).toBe(false);

    const thoughtEl = host.querySelector<HTMLElement>("[data-work-rhythm-thought]")!;
    expect(thoughtEl.textContent).toContain("限高滚动容器");
    expect(thoughtEl.className).toContain("max-h-60");
    expect(thoughtEl.className).toContain("overflow-y-auto");
  });
});
