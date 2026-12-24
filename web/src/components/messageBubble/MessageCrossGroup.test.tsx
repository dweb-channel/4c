// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LedgerEvent } from "../../types";
import { MessageBubbleBody } from "./MessageBubbleBody";
import { MessageRoutingMetadata } from "./MessageRoutingMetadata";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

describe("cross-group message presentation", () => {
  it("hides redundant local recipient arrow when cross-group destination already names the same recipient", () => {
    act(() => {
      root.render(
        <MessageRoutingMetadata
          toLabel="tibo"
          isMail={false}
          hasSource={false}
          sourceLabel=""
          sourceTitle=""
          isRemoteSource={false}
          srcGroupId=""
          srcEventId=""
          hasDestination={true}
          destinationLabel="ai-03.local / Dispatch"
          dstTo={["tibo"]}
          messageText="hello"
        />,
      );
    });
    expect(host.querySelector("[data-message-recipient-label]")).toBeNull();
    expect(host.textContent).toContain("ai-03.local / Dispatch");

    // 当本地收件人与目标收件人不同时仍保留展示
    act(() => {
      root.render(
        <MessageRoutingMetadata
          toLabel="design"
          isMail={false}
          hasSource={false}
          sourceLabel=""
          sourceTitle=""
          isRemoteSource={false}
          srcGroupId=""
          srcEventId=""
          hasDestination={true}
          destinationLabel="ai-03.local / Dispatch"
          dstTo={["tibo"]}
          messageText="hello"
        />,
      );
    });
    expect(host.querySelector("[data-message-recipient-label]")?.textContent).toContain("design");
  });

  it("shows inbound arrow for remote source messages", () => {
    act(() => {
      root.render(
        <MessageRoutingMetadata
          toLabel="waterbang"
          isMail={false}
          hasSource={true}
          sourceLabel="ai-03.local / Dispatch"
          sourceTitle="inst-2 / g_dispatch"
          isRemoteSource={true}
          srcGroupId="g_dispatch"
          srcEventId="e1"
          hasDestination={false}
          destinationLabel=""
          dstTo={[]}
          messageText="hi"
        />,
      );
    });
    expect(host.textContent).toContain("↙");
    expect(host.textContent).toContain("relayedFrom");
  });

  it("clamps long cross-group message body by default and toggles full text on demand", () => {
    const event: LedgerEvent = {
      id: "e-long",
      kind: "chat.message",
      by: "waterbang",
      group_id: "g1",
      ts: "2026-12-24T08:00:00Z",
      data: { text: "long content", to: ["tibo"], dst_group_id: "g2" },
    };

    act(() => {
      root.render(
        <MessageBubbleBody
          event={event}
          messageContent={<p>Long cross-group review report</p>}
          isUserMessage={false}
          isDark={true}
          presentationRefs={[]}
          voiceDocumentRefs={[]}
          taskRefs={[]}
          taskById={new Map()}
          collapseLongBody={true}
          insight=""
          blobAttachments={[]}
          blobGroupId="g1"
          panelGroupId="g1"
          senderName="waterbang"
          stableMessageAttachmentKey="e-long"
        />,
      );
    });

    const clampBox = host.querySelector("[data-cross-group-clamped]")!;
    const toggleBtn = host.querySelector<HTMLButtonElement>("[data-cross-group-body-toggle]")!;
    expect(clampBox.getAttribute("data-cross-group-clamped")).toBe("true");
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("false");
    expect(toggleBtn.textContent).toContain("crossGroupExpand");

    act(() => toggleBtn.click());
    expect(clampBox.getAttribute("data-cross-group-clamped")).toBe("false");
    expect(toggleBtn.getAttribute("aria-expanded")).toBe("true");
    expect(toggleBtn.textContent).toContain("crossGroupCollapse");

    act(() => toggleBtn.click());
    expect(clampBox.getAttribute("data-cross-group-clamped")).toBe("true");
  });

  it("keeps sender perspective inside the clamped region when collapseLongBody is enabled", () => {
    const event: LedgerEvent = {
      id: "e-sg-long",
      kind: "chat.message",
      by: "mumu-agent",
      group_id: "g1",
      ts: "2026-12-24T09:30:00Z",
      data: {
        text: "long shared-group update",
        to: ["dev-expert"],
        sg: { author: "mumudemacb", seq: 9, wire_group: "g1" },
      },
    };

    act(() => {
      root.render(
        <MessageBubbleBody
          event={event}
          messageContent={<p>Long sideband body</p>}
          isUserMessage={false}
          isDark={true}
          presentationRefs={[]}
          voiceDocumentRefs={[]}
          taskRefs={[]}
          taskById={new Map()}
          collapseLongBody={true}
          insight="阶段 1 风险已清除"
          blobAttachments={[]}
          blobGroupId="g1"
          panelGroupId="g1"
          senderName="木木"
          stableMessageAttachmentKey="e-sg-long"
        />,
      );
    });

    const clampBox = host.querySelector("[data-cross-group-clamped]")!;
    const insightNodes = host.querySelectorAll("[data-message-insight]");
    expect(insightNodes).toHaveLength(1);
    expect(clampBox.contains(insightNodes[0])).toBe(true);
  });
});
