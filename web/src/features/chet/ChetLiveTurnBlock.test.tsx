// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { ChetLiveTurn } from "../../services/api/chet";
import { ChetLiveTurnBlock } from "./ChetLiveTurnBlock";
import { liveTurnOwnerInputId, type ChetRequestItem } from "./chetTimeline";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { defaultValue?: string }) => opts?.defaultValue ?? key,
  }),
}));

function makeRequest(
  id: string,
  state: ChetRequestItem["state"],
  outcome = false,
): ChetRequestItem {
  return {
    kind: "request",
    id,
    source: "text",
    createdAt: "2026-12-26T10:00:00Z",
    text: `req ${id}`,
    context: null,
    state,
    outcome: outcome
      ? { generation: "g1", turn_id: "t1", status: "completed", text: "done", error: "" }
      : null,
    resultAt: outcome ? "2026-12-26T10:00:10Z" : "",
    outcomeShownLater: false,
    notStartedReason: "",
    sourceMissing: false,
    group: null,
  };
}

describe("ChetLiveTurnBlock", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("renders thinking, tool steps, plan entries, and streaming text, and expands full thinking on click", async () => {
    const live: ChetLiveTurn = {
      turn_id: "turn-1",
      input_ids: ["req-1"],
      revision: 3,
      thinking: "Compare Chet lifecycle with group headless output before replying.",
      thinking_truncated: false,
      activities: [
        {
          activity_id: "turn-1:cmd-1",
          kind: "command",
          status: "started",
          summary: "Run git status",
          tool_name: "bash",
          command: "git status",
        },
        {
          activity_id: "turn-1:plan",
          kind: "plan",
          status: "updated",
          summary: "Plan",
          plan_entries: [
            { content: "Check daemon state", status: "completed" },
            { content: "Summarize findings", status: "in_progress" },
          ],
        },
      ],
      text: "Here is the live answer.",
    };

    await act(async () => {
      root.render(
        <ChetLiveTurnBlock
          live={live}
          state="working"
          dot="active"
          fallbackLabel="Working…"
          createdAt="2026-12-26T10:00:00Z"
          isDark={false}
        />,
      );
    });

    expect(host.querySelector('[data-chet-live-turn="turn-1"]')).not.toBeNull();
    expect(host.querySelector('[data-work-step-kind="thinking"]')).not.toBeNull();
    expect(host.querySelector("[data-chet-live-plan]")?.textContent).toContain(
      "Summarize findings",
    );
    expect(host.querySelector("[data-chet-live-text]")?.textContent).toContain(
      "Here is the live answer.",
    );

    const thinkingBtn = host.querySelector<HTMLButtonElement>(
      '[data-work-step-kind="thinking"] button',
    )!;
    expect(thinkingBtn).not.toBeNull();
    await act(async () => thinkingBtn.click());
    expect(thinkingBtn.getAttribute("aria-expanded")).toBe("true");
    expect(host.textContent).toContain(
      "Compare Chet lifecycle with group headless output before replying.",
    );
  });

  it("omits any empty thinking row when the runtime only emits tool activities", async () => {
    const live: ChetLiveTurn = {
      turn_id: "turn-no-thought",
      input_ids: ["req-1"],
      revision: 1,
      thinking: "   ",
      thinking_truncated: false,
      activities: [
        {
          activity_id: "turn-no-thought:read-1",
          kind: "read",
          status: "completed",
          summary: "Read chet.rs",
          tool_name: "read_file",
          file_paths: ["crates/cccc-web/src/routes/chet.rs"],
        },
      ],
      text: "",
    };

    await act(async () => {
      root.render(
        <ChetLiveTurnBlock
          live={live}
          state="working"
          dot="active"
          fallbackLabel="Working…"
          createdAt="2026-12-26T10:00:00Z"
          isDark={false}
        />,
      );
    });

    expect(host.querySelector('[data-work-step-kind="thinking"]')).toBeNull();
    expect(host.querySelector("[data-chet-live-steps]")?.textContent).toContain("chet.rs");
  });

  it("attaches a multi-input live turn only to the latest unsettled matching request", () => {
    const live: ChetLiveTurn = {
      turn_id: "t1",
      input_ids: ["a", "b"],
      revision: 2,
      thinking: "thinking",
      thinking_truncated: false,
      activities: [],
      text: "",
    };
    expect(
      liveTurnOwnerInputId([makeRequest("a", "working"), makeRequest("b", "working")], live),
    ).toBe("b");
    expect(
      liveTurnOwnerInputId(
        [makeRequest("a", "completed", true), makeRequest("b", "completed", true)],
        live,
      ),
    ).toBeNull();
  });
});
