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
  destGroupId = "g1",
  sharedChat = false,
  actors = [
    { id: "claude-1", title: "claude-1", runtime: "claude", role: "foreman" },
    { id: "design", title: "design", runtime: "antigravity", role: "peer" },
  ],
}: {
  initialTokens?: string[];
  unavailableRecipients?: string[];
  directRecipientId?: string | null;
  directRecipientName?: string;
  destGroupId?: string;
  sharedChat?: boolean;
  actors?: Array<{ id: string; title: string; runtime: string; role: "foreman" | "peer" }>;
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
      actors={actors}
      destGroupId={destGroupId}
      sharedChat={sharedChat}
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

  it("引擎模式胶囊严格对齐唯一本地投递目标，在跨群、多人广播及共享纯群聊下自动收起", async () => {
    // 默认空 toTokens 路由至本地 Foreman
    await act(async () => root.render(<DesktopHarness key="default" />));
    expect(
      host.querySelector("[data-composer-runtime-pill]")?.getAttribute("aria-label"),
    ).toContain("claude-1");

    // 单选本地成员切换为对应成员引擎
    await act(async () => root.render(<DesktopHarness key="design" initialTokens={["design"]} />));
    expect(
      host.querySelector("[data-composer-runtime-pill]")?.getAttribute("aria-label"),
    ).toContain("design");

    // 跨群投递、多选成员广播、共享群纯群聊下均隐藏本地引擎编辑胶囊
    await act(async () => root.render(<DesktopHarness key="remote" destGroupId="g_remote" />));
    expect(host.querySelector("[data-composer-runtime-pill]")).toBeNull();

    await act(async () =>
      root.render(<DesktopHarness key="multi" initialTokens={["claude-1", "design"]} />),
    );
    expect(host.querySelector("[data-composer-runtime-pill]")).toBeNull();

    await act(async () => root.render(<DesktopHarness key="shared" sharedChat />));
    expect(host.querySelector("[data-composer-runtime-pill]")).toBeNull();
  });
});
