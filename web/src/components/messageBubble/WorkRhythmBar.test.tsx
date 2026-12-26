// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { HeadlessPreviewSession, StreamingActivity } from "../../types";
import { mergeStreamingActivity } from "../../stores/chatStreamingSessions";
import { buildTurnDisclosureKey, useTurnDisclosureStore } from "../../stores/turnDisclosureStore";
import { parseHeadlessActivity } from "../../utils/headlessActivity";
import { splitMarkdownBlocks } from "./streamingMarkdownBlocks";
import { WorkRhythmBar } from "./WorkRhythmBar";
import { WorkStepTimeline } from "./WorkStepTimeline";
import { resolveBubbleRhythmActivities, resolveBubbleTurnTrace } from "./workRhythmActivities";
import {
  buildWorkRhythm,
  buildWorkTimelineStepFromActivity,
  MAX_WORK_RHYTHM_BEATS,
} from "./workRhythmModel";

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

  it("renders 4-level rhythm beats and supports inline step detail drilldown with diff & output_preview", async () => {
    const activities: StreamingActivity[] = [
      {
        id: "r1",
        kind: "read",
        status: "completed",
        summary: "Read auth.rs",
        file_paths: ["crates/cccc-web/src/auth.rs"],
        ts: "2026-12-25T10:00:01Z",
      },
      {
        id: "p1",
        kind: "patch",
        status: "completed",
        summary: "Edit system.rs",
        file_paths: ["crates/cccc-web/src/routes/system.rs"],
        diff_added: 12,
        diff_removed: 3,
        ts: "2026-12-25T10:00:03Z",
      },
      {
        id: "c1",
        kind: "command",
        status: "failed",
        summary: "Run cargo test",
        command: "cargo test -p cccc-web",
        output_preview: "test result: FAILED. 1 passed; 1 failed",
        ts: "2026-12-25T10:00:06Z",
      },
    ];

    await act(async () => {
      root.render(<WorkRhythmBar activities={activities} messageTs="2026-12-25T10:00:08Z" />);
    });

    const beats = Array.from(host.querySelectorAll<HTMLElement>("[data-work-rhythm-beats] i"));
    expect(beats.map((b) => Number(b.dataset.rhythmLevel))).toEqual([2, 4, 3]);
    expect(beats[2].dataset.rhythmError).toBe("true");

    // 展开节拍条抽屉并核对 diff 计数与单步点击下钻详情
    const toggleBar = host.querySelector<HTMLButtonElement>("[data-work-rhythm-bar] > button")!;
    await act(async () => {
      toggleBar.click();
    });
    expect(host.querySelector("[data-work-step-diff]")?.textContent).toBe("+12-3");

    const cmdToggle = host.querySelector<HTMLButtonElement>(
      '[data-work-step="c1"] [data-work-step-toggle]',
    )!;
    await act(async () => {
      cmdToggle.click();
    });
    expect(
      host.querySelector('[data-work-step="c1"] [data-work-step-output]')?.textContent,
    ).toContain("test result: FAILED");
  });

  it("caps live WorkStepTimeline preview to 4 steps and smoothly expands earlier steps", async () => {
    const steps = Array.from({ length: 6 }, (_, idx) =>
      buildWorkTimelineStepFromActivity(
        {
          id: `s${idx + 1}`,
          kind: idx === 5 ? "command" : "read",
          status: idx === 5 ? "started" : "completed",
          summary: `step ${idx + 1}`,
          file_paths: idx === 5 ? undefined : [`src/file-${idx + 1}.ts`],
          command: idx === 5 ? "npm test" : undefined,
        },
        undefined,
        { isLive: idx === 5 },
      ),
    );

    await act(async () => {
      root.render(<WorkStepTimeline steps={steps} previewLimit={4} />);
    });

    expect(host.querySelectorAll("[data-work-timeline-list] > li").length).toBe(4);
    expect(host.querySelector<HTMLElement>("[data-work-step='s6']")?.dataset.workStepStatus).toBe(
      "running",
    );

    const expandAll = host.querySelector<HTMLButtonElement>("[data-work-timeline-expand-all]")!;
    await act(async () => {
      expandAll.click();
    });
    expect(
      host.querySelector<HTMLElement>("[data-work-timeline-list]")?.dataset.continuesRail,
    ).toBe("true");
  });
});

describe("Cindy rhythm, activity passthrough & streaming markdown blocks", () => {
  it("downsamples buildWorkRhythm to at most 24 beats while preserving failure signal", () => {
    const many: StreamingActivity[] = Array.from({ length: 40 }, (_, i) => ({
      id: `a${i}`,
      kind: i % 5 === 0 ? "patch" : i % 2 === 0 ? "read" : "command",
      status: i === 29 ? "failed" : "completed",
      summary: `step ${i}`,
    }));
    const beats = buildWorkRhythm(many, true);
    expect(beats.length).toBe(MAX_WORK_RHYTHM_BEATS);
    expect(beats.some((b) => b.failed)).toBe(true);
    expect(beats.some((b) => b.level === 4)).toBe(true);
  });

  it("parses and merges output_preview, diff_added, diff_removed and failed status across SSE updates", () => {
    const started = parseHeadlessActivity({
      type: "headless.activity.started",
      ts: "2026-12-26T09:00:00Z",
      data: {
        activity_id: "act-1",
        kind: "patch",
        summary: "Edit auth.rs",
        file_paths: ["src/auth.rs"],
      },
    });
    const completed = parseHeadlessActivity({
      type: "headless.activity.completed",
      ts: "2026-12-26T09:00:02Z",
      data: {
        activity_id: "act-1",
        kind: "patch",
        status: "failed",
        summary: "Edit auth.rs",
        diff_added: 8,
        diff_removed: 2,
        output_preview: "line1\nline2",
      },
    });
    const merged = mergeStreamingActivity(started ?? undefined, completed ?? undefined);
    expect(merged).toMatchObject({
      id: "act-1",
      kind: "patch",
      status: "failed",
      diff_added: 8,
      diff_removed: 2,
      output_preview: "line1\nline2",
      file_paths: ["src/auth.rs"],
    });
  });

  it("splits markdown into stable blocks without breaking fenced code blocks containing blank lines", () => {
    const md = [
      "First paragraph line 1.",
      "",
      "```ts",
      "const a = 1;",
      "",
      "const b = 2;",
      "```",
      "",
      "Trailing active paragraph",
    ].join("\n");
    const blocks = splitMarkdownBlocks(md);
    expect(blocks).toEqual([
      "First paragraph line 1.",
      "```ts\nconst a = 1;\n\nconst b = 2;\n```",
      "Trailing active paragraph",
    ]);
  });
});
