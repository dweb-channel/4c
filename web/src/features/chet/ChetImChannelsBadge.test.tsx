// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import type { ChetImChannel } from "../../services/api/chet";
import { ChetImChannelsBadge } from "./ChetImChannelsBadge";
import { ChetTimeline } from "./ChetTimelineView";
import type { ChetRequestItem } from "./chetTimeline";

vi.mock("react-i18next", () => {
  const t = (key: string, opts?: string | Record<string, unknown>) => {
    let text =
      typeof opts === "string"
        ? opts
        : typeof opts?.defaultValue === "string"
          ? opts.defaultValue
          : key;
    if (opts && typeof opts === "object") {
      for (const [name, value] of Object.entries(opts)) {
        if (name === "defaultValue") continue;
        text = text.split(`{{${name}}}`).join(String(value));
      }
    }
    return text;
  };
  return { useTranslation: () => ({ t }) };
});

vi.mock("../../components/LazyMarkdownRenderer", () => ({
  LazyMarkdownRenderer: ({ content }: { content: string }) => <div>{content}</div>,
}));

vi.mock("../../services/api", async (importOriginal) => {
  const original = await importOriginal<typeof import("../../services/api")>();
  return { ...original, startIMBridge: vi.fn() };
});

describe("Chet IM channel badge and timeline rendering", () => {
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
    vi.clearAllMocks();
  });

  it("renders nothing when no IM channels are connected and shows connection card + retry when disconnected", async () => {
    const onOpenSettings = vi.fn();
    const onRetried = vi.fn();
    await act(async () =>
      root.render(<ChetImChannelsBadge channels={[]} onOpenSettings={onOpenSettings} />),
    );
    expect(host.querySelector("[data-chet-im-badge]")).toBeNull();

    const channels: ChetImChannel[] = [
      {
        platform: "dingtalk",
        group_id: "g-1",
        group_title: "Core",
        chat_id: "cid-1",
        owner_name: "Alice",
        connection_state: "disconnected",
      },
    ];
    vi.mocked(api.startIMBridge).mockResolvedValue({ ok: true, result: {} });

    await act(async () =>
      root.render(
        <ChetImChannelsBadge
          channels={channels}
          onOpenSettings={onOpenSettings}
          onRetried={onRetried}
        />,
      ),
    );

    const badge = host.querySelector<HTMLButtonElement>("[data-chet-im-badge]");
    expect(badge).toBeTruthy();
    expect(badge?.dataset.chetImState).toBe("disconnected");
    expect(badge?.textContent).toContain("DingTalk");

    await act(async () => badge!.click());
    const popover = document.querySelector("[data-chet-im-popover]");
    expect(popover).toBeTruthy();
    expect(popover?.textContent).toContain("Connected as Alice");
    expect(popover?.textContent).toContain("Not you?");

    const retryButton = document.querySelector<HTMLButtonElement>("[data-chet-im-retry]");
    expect(retryButton).toBeTruthy();
    await act(async () => retryButton!.click());
    expect(api.startIMBridge).toHaveBeenCalledWith("g-1");
    expect(onRetried).toHaveBeenCalledOnce();

    const settingsButton = document.querySelector<HTMLButtonElement>(
      "[data-chet-im-open-settings]",
    );
    await act(async () => settingsButton!.click());
    expect(onOpenSettings).toHaveBeenCalledWith("g-1");
  });

  it("renders ImMessageBlock origin badge and ImReplyLine delivery states in ChetTimeline", async () => {
    const baseItem = (
      id: string,
      delivery: { status: "pending" | "sent" | "failed"; error: string },
    ): ChetRequestItem => ({
      kind: "request",
      id,
      source: "im",
      createdAt: "2026-12-10T10:00:00Z",
      text: "Check today's blockers",
      context: null,
      state: "completed",
      outcome: {
        generation: "gen-1",
        turn_id: `turn-${id}`,
        status: "completed",
        text: "Two blockers found.",
        error: "",
      },
      resultAt: "2026-12-10T10:00:05Z",
      outcomeShownLater: false,
      notStartedReason: "",
      sourceMissing: false,
      group: null,
      im: {
        input: {
          platform: "dingtalk",
          robot_code: "bot",
          chat_id: "cid-1",
          message_id: "m-1",
          sender_id: "u-1",
          sender_name: "Alice",
          group_id: "g-1",
          text: "Check today's blockers",
          has_attachments: true,
        },
        delivery,
      },
    });

    await act(async () =>
      root.render(
        <ChetTimeline
          items={[
            baseItem("1", { status: "sent", error: "" }),
            baseItem("2", { status: "pending", error: "" }),
            baseItem("3", { status: "failed", error: "token expired" }),
          ]}
          liveTurns={[]}
          loaded
          hasOlder={false}
          loadingOlder={false}
          onLoadOlder={() => {}}
          isDark={false}
          actions={{
            problems: new Map(),
            storageAvailable: true,
            sendAgainDisabled: false,
            resentIds: new Set(),
            onSendAgain: vi.fn(),
            onRetry: vi.fn(),
            onPutBack: vi.fn(),
            onDismiss: vi.fn(),
            onReviewRecovery: vi.fn(),
          }}
        />,
      ),
    );

    const originBadges = host.querySelectorAll("[data-chet-im-origin-badge]");
    expect(originBadges).toHaveLength(3);
    expect(originBadges[0]?.textContent).toContain("DingTalk Direct");
    expect(host.querySelector('[data-chet-im-delivery="sent"]')?.textContent).toContain(
      "Replied in DingTalk",
    );
    expect(host.querySelector('[data-chet-im-delivery="pending"]')?.textContent).toContain(
      "Sending reply to DingTalk",
    );
    expect(host.querySelector('[data-chet-im-delivery="failed"]')?.textContent).toContain(
      "token expired",
    );
  });
});
