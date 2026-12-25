// @vitest-environment happy-dom
import { act, useRef, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { useGroupStore } from "../../stores";
import { ChatComposer } from "./ChatComposer";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("./LazyVoiceSecretaryComposerControl", () => ({
  LazyVoiceSecretaryComposerControl: () => <button type="button">voice</button>,
}));

function DesktopHarness({
  initialTokens = [],
  unavailableRecipients = [],
  directRecipientId = null,
  directRecipientName,
}: {
  initialTokens?: string[];
  unavailableRecipients?: string[];
  directRecipientId?: string | null;
  directRecipientName?: string;
}) {
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [tokens, setTokens] = useState<string[]>(initialTokens);
  const noop = () => {};
  return (
    <ChatComposer
      isDark
      isSmallScreen={false}
      selectedGroupId="g1"
      actors={[
        { id: "claude-1", title: "claude-1", runtime: "claude", role: "foreman" },
        { id: "design", title: "design", runtime: "antigravity", role: "peer" },
      ]}
      destGroupId="g1"
      setDestGroupId={noop}
      composerGroupSettled
      busy=""
      sendInFlight={false}
      replyTarget={null}
      onCancelReply={noop}
      quotedPresentationRef={null}
      onClearQuotedPresentationRef={noop}
      quotedVoiceDocumentRef={null}
      onQuoteVoiceDocumentRef={noop}
      onClearQuotedVoiceDocumentRef={noop}
      directRecipientId={directRecipientId}
      directRecipientName={directRecipientName}
      toTokens={tokens}
      unavailableRecipients={unavailableRecipients}
      onToggleRecipient={(token) =>
        setTokens((current) =>
          current.includes(token) ? current.filter((item) => item !== token) : [...current, token],
        )
      }
      onClearRecipients={() => setTokens([])}
      composerFiles={[]}
      onRemoveComposerFile={noop}
      appendComposerFiles={noop}
      fileInputRef={fileInputRef}
      composerRef={composerRef}
      setComposerText={useComposerStore.getState().setComposerText}
      prefixOnlyDraft={false}
      onSendMessage={noop}
      showMentionMenu={false}
      setShowMentionMenu={noop}
      mentionSuggestions={[]}
      setMentionFilter={noop}
      setMentionKind={noop}
      setMentionActorScope={noop}
      setMentionTargetGroupId={noop}
      composerGroupMentionTokens={[]}
      setComposerGroupMentionTokens={noop}
      composerAgentMentionTokens={[]}
      setComposerAgentMentionTokens={noop}
      slashCommands={[]}
    />
  );
}

describe("ChatComposer desktop slim layout", () => {
  let host: HTMLDivElement;
  let root: Root;
  const originalRefreshSettings = useGroupStore.getState().refreshSettings;

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    useGroupStore.setState({ refreshSettings: async () => {} });
    useComposerStore.setState({ composerText: "" });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    host.remove();
    useGroupStore.setState({ refreshSettings: originalRefreshSettings });
  });

  it("桌面端默认展示顶部收件人栏，且底部不渲染收件人展开切换按钮", async () => {
    await act(async () => root.render(<DesktopHarness />));
    expect(host.querySelector("[data-composer-recipient-row]")).not.toBeNull();
    expect(host.querySelector("[data-composer-recipients-toggle]")).toBeNull();
  });

  it("存在不可用收件人时在收件人栏中正常展示", async () => {
    await act(async () => root.render(<DesktopHarness unavailableRecipients={["gone-agent"]} />));
    expect(host.querySelector("[data-composer-recipient-row]")).not.toBeNull();
    expect(host.querySelector("[data-unavailable-recipient]")).not.toBeNull();
  });

  it("成员对话模式下隐藏底部 @ 收件人栏，并展示成员对话占位文案", async () => {
    await act(async () =>
      root.render(<DesktopHarness directRecipientId="design" directRecipientName="design" />),
    );
    expect(host.querySelector("[data-composer-recipient-row]")).toBeNull();
    expect(host.querySelector("textarea")?.getAttribute("placeholder")).toBe(
      "workView.directMemberPlaceholder",
    );

    // 切回「消息」Tab 时收件人栏恢复显示。
    await act(async () => root.render(<DesktopHarness directRecipientId={null} />));
    expect(host.querySelector("[data-composer-recipient-row]")).not.toBeNull();
  });
});
