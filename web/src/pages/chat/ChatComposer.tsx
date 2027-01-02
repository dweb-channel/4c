// ChatComposer renders the chat message composer.
import type { RefObject } from "react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import { getPresentationRefChipLabel } from "../../utils/presentationRefs";
import { getVoiceDocumentRefLabel } from "../../utils/voiceDocumentRefs";
import { parseSlashCommandInput } from "../../utils/slashCommands";
import { useGroupStore } from "../../stores";
import { getChatSession, useUIStore } from "../../stores/useUIStore";
import { useComposerStore } from "../../stores/useComposerStore";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";
import type { DirectMemberWake } from "../../hooks/chat/useDirectMemberWake";
import { AppNoticeFeedback } from "../../components/app/AppFeedback";
import { prepareMarkdownRenderer } from "../../components/markdownRendererLoader";
import type { VoiceSecretaryCaptureMode } from "./LazyVoiceSecretaryComposerControl";
import { getComposerCanSend } from "./chatComposerActions";
import type { ComposerHistorySession } from "./chatComposerHistory";
import { ChetWaitingNotice } from "./ChetWaitingNotice";
import { ComposerFailedSends } from "./ComposerFailedSends";
import { ComposerFileTray } from "./ComposerFileTray";
import { ComposerRecipientsRow } from "./ComposerRecipientsRow";
import { ComposerReplyBar } from "./ComposerReplyBar";
import { ComposerResizeHandle } from "./ComposerResizeHandle";
import { mergeVoiceComposerDraftText } from "./voice-secretary/voiceComposerDraftRouting";
import {
  buildRecentChatExcerptForVoicePrompt,
  resolveComposerPlaceholder,
  resolveRetiredRecipients,
  type ChatComposerProps,
} from "./chatComposerHelpers";
import { useComposerSuggestedMessage } from "./useComposerSuggestedMessage";
import { useComposerRuntimeTarget } from "./useComposerRuntimeTarget";
import { useComposerInputHandlers } from "./useComposerInputHandlers";
import { useComposerLayoutState } from "./useComposerLayoutState";
import { ComposerQuotedRefs } from "./ComposerQuotedRefs";
import { ComposerInputField } from "./ComposerInputField";
import { ComposerActionBar } from "./ComposerActionBar";

export type { ChatComposerProps };

export function ChatComposer(props: ChatComposerProps) {
  const {
    isDark,
    isSmallScreen,
    keepExpanded = false,
    onHoldChange,
    onCompactChange,
    selectedGroupId,
    actors,
    recipientActorsBusy,
    destGroupId,
    setDestGroupId,
    composerGroupSettled,
    composerRouteGroups = [],
    selectedGroupActorsHydrating,
    busy,
    sendInFlight,
    uploadInFlight,
    onStopUploadWaiting,
    canStopActiveTurn,
    stoppingActiveTurn,
    onStopActiveTurn,
    recentMessages = [],
    suggestionSourceMessages,
    replyTarget,
    onCancelReply,
    quotedPresentationRef,
    onClearQuotedPresentationRef,
    quotedVoiceDocumentRef,
    onQuoteVoiceDocumentRef,
    onClearQuotedVoiceDocumentRef,
    directRecipientId = null,
    directRecipientName,
    directMemberWake,
    sharedPeople,
    sharedChat = false,
    sharedAgents,
    sharedDefaultRecipient,
    toTokens,
    unavailableRecipients = [],
    onToggleRecipient,
    onClearRecipients,
    composerFiles,
    onRemoveComposerFile,
    appendComposerFiles,
    fileInputRef,
    composerRef,
    setComposerText,
    prefixOnlyDraft,
    onSendMessage,
    showMentionMenu,
    setShowMentionMenu,
    mentionSuggestions,
    taskMentionFilter,
    taskById,
    pathRoot,
    connectMentionStatus,
    setMentionFilter,
    setMentionKind,
    setMentionActorScope,
    setMentionTargetGroupId,
    setMentionTriggerIndex,
    composerGroupMentionTokens,
    setComposerGroupMentionTokens,
    composerAgentMentionTokens,
    setComposerAgentMentionTokens,
    slashCommands,
  } = props;

  // The draft text is owned here, not by ChatTab: only the composer needs a
  // re-render per keystroke.
  const composerText = useComposerStore((s) => s.composerText);
  const webReadOnly = useUIStore((s) => s.webReadOnly);
  useEffect(() => {
    if (selectedGroupId && !webReadOnly) prepareMarkdownRenderer();
  }, [selectedGroupId, webReadOnly]);

  const composerHistoryRef = useRef<ComposerHistorySession | null>(null);
  const exitComposerHistory = useCallback(() => {
    composerHistoryRef.current = null;
  }, []);

  const composerHelpId = useId();
  const fileInputId = useId();
  const [voiceStatusTarget, setVoiceStatusTarget] = useState<HTMLDivElement | null>(null);
  const voiceCaptureMode = useUIStore(
    (state) => getChatSession(selectedGroupId, state.chatSessions).voiceCaptureMode,
  );
  const setVoiceCaptureMode = useCallback(
    (mode: VoiceSecretaryCaptureMode) => {
      useUIStore.getState().setChatVoicePreferences(selectedGroupId, { voiceCaptureMode: mode });
    },
    [selectedGroupId],
  );
  const { t } = useTranslation("chat");
  const composerNotice = useUIStore((state) =>
    !state.webReadOnly && state.notice?.composerGroupId === selectedGroupId ? state.notice : null,
  );
  const dismissNotice = useUIStore((state) => state.dismissNotice);
  const groupSettings = useGroupStore((state) => state.groupSettings);
  const groups = useGroupStore((state) => state.groups);
  const routeGroups = composerRouteGroups.length > 0 ? composerRouteGroups : groups;
  const refreshSettings = useGroupStore((state) => state.refreshSettings);

  useEffect(() => {
    if (!selectedGroupId || groupSettings) return;
    void refreshSettings(selectedGroupId);
  }, [groupSettings, refreshSettings, selectedGroupId]);

  const thread = replyTarget?.crossGroup;
  const fixedReply = !!thread || !!replyTarget?.connectInstanceId;
  const canSyncMentionRecipient =
    !directRecipientId && !fixedReply && (!destGroupId || destGroupId === selectedGroupId);
  const plainChat = sharedChat && !fixedReply && !replyTarget?.toChet && !toTokens.length;
  const canSend =
    !sendInFlight &&
    (!prefixOnlyDraft || composerFiles.length > 0) &&
    getComposerCanSend({
      composerText,
      composerFilesCount: composerFiles.length,
      recipientResolutionBusy: selectedGroupActorsHydrating || recipientActorsBusy,
      messageMode: "send",
      toTokens,
    });

  const suggested = useComposerSuggestedMessage({
    selectedGroupId,
    destGroupId,
    composerGroupSettled,
    composerText,
    composerFilesCount: composerFiles.length,
    busy,
    recentMessages,
    suggestionSourceMessages,
    composerRef,
    setComposerText,
    onBeforeAccept: exitComposerHistory,
  });

  const inputHandlers = useComposerInputHandlers({
    selectedGroupId,
    destGroupId,
    setDestGroupId,
    composerGroupSettled,
    routeGroups,
    busy,
    isSmallScreen,
    canSyncMentionRecipient,
    canSend,
    composerText,
    setComposerText,
    composerRef,
    composerHistoryRef,
    exitComposerHistory,
    recentMessages,
    suggestionSourceMessages,
    appendComposerFiles,
    onSendMessage,
    onCancelReply,
    showMentionMenu,
    setShowMentionMenu,
    mentionSuggestions,
    taskMentionFilter,
    taskById,
    setMentionFilter,
    setMentionKind,
    setMentionActorScope,
    setMentionTargetGroupId,
    setMentionTriggerIndex,
    composerGroupMentionTokens,
    setComposerGroupMentionTokens,
    composerAgentMentionTokens,
    setComposerAgentMentionTokens,
    slashCommands,
    showSuggestedUserMessage: suggested.showSuggestedUserMessage,
    markSuggestedUserMessageConsumed: suggested.markSuggestedUserMessageConsumed,
    acceptSuggestedUserMessage: suggested.acceptSuggestedUserMessage,
  });

  const layout = useComposerLayoutState({
    selectedGroupId,
    destGroupId,
    composerGroupSettled,
    isSmallScreen,
    keepExpanded,
    composerText,
    composerFilesCount: composerFiles.length,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    showSuggestedUserMessage: suggested.showSuggestedUserMessage,
    showMentionMenu,
    showSlashMenu: inputHandlers.showSlashMenu,
    busy,
    sendInFlight,
    composerRef,
    onCompactChange,
    onHoldChange,
  });

  const storeSharedGroup = useGroupStore((s) =>
    s.groupDoc?.group_id === selectedGroupId ? s.groupDoc.shared_group : undefined,
  );
  // 优先复用当前组完整的 shared_group（含已移出成员与全部 Agent），与消息列表 100% 同源并严格跨组隔离；
  // 独立渲染未挂载 store 时回退到 props。
  const sharedDisplayGroup = useMemo(() => {
    if (storeSharedGroup) return storeSharedGroup;
    if (!sharedChat && !sharedPeople?.length && !sharedAgents?.length) return undefined;
    return { people: sharedPeople, agents: sharedAgents };
  }, [sharedAgents, sharedChat, sharedPeople, storeSharedGroup]);
  const memberNames = useActorDisplayNameMap(actors, sharedDisplayGroup);

  // A remote reply can carry a display name rather than a local member ID.
  const replyByDisplayName = useMemo(() => {
    if (thread) {
      // A genuine incoming message can be answered without listing its Group.
      const name = groups.find((g) => g.group_id === thread.groupId)?.title?.trim();
      const unique =
        name && !groups.some((g) => g.group_id !== thread.groupId && g.title?.trim() === name);
      return `${unique ? name : thread.groupId}::${thread.to.join(", ")}`;
    }
    if (!replyTarget?.by) return "";
    if (replyTarget.connectInstanceId || replyTarget.toChet) return replyTarget.by;
    return memberNames.get(replyTarget.by) || replyTarget.by;
  }, [groups, thread, replyTarget, memberNames]);

  const quotedPresentationRefLabel = useMemo(
    () => (quotedPresentationRef ? getPresentationRefChipLabel(quotedPresentationRef) : ""),
    [quotedPresentationRef],
  );
  const quotedVoiceDocumentRefLabel = useMemo(
    () => (quotedVoiceDocumentRef ? getVoiceDocumentRefLabel(quotedVoiceDocumentRef) : ""),
    [quotedVoiceDocumentRef],
  );
  const recentChatExcerpt = useMemo(
    () => buildRecentChatExcerptForVoicePrompt(recentMessages),
    [recentMessages],
  );
  const composerAssistantContext = useMemo<Record<string, unknown>>(
    () => ({
      recipients: thread ? thread.to.map((id) => `${thread.groupId}::${id}`) : toTokens,
      message_mode: "send",
      reply_target: replyTarget
        ? `${thread ? replyByDisplayName : replyTarget.by || "unknown"}: ${String(replyTarget.text || "").slice(0, 240)}`
        : "",
      quoted_reference: quotedPresentationRef
        ? getPresentationRefChipLabel(quotedPresentationRef)
        : quotedVoiceDocumentRef
          ? `Voice document: ${getVoiceDocumentRefLabel(quotedVoiceDocumentRef)} (${quotedVoiceDocumentRef.document_path})`
          : "",
      recent_chat_excerpt: recentChatExcerpt,
    }),
    [
      quotedPresentationRef,
      quotedVoiceDocumentRef,
      recentChatExcerpt,
      replyTarget,
      replyByDisplayName,
      thread,
      toTokens,
    ],
  );

  const focusComposerAfterSpeech = useCallback(() => {
    requestAnimationFrame(() => {
      const textarea = composerRef.current;
      if (!textarea) return;
      textarea.focus();
      const end = textarea.value.length;
      textarea.setSelectionRange(end, end);
    });
  }, [composerRef]);

  const fillPromptDraftFromSpeech = useCallback(
    (draft: string, opts?: { mode?: "replace" | "append" }) => {
      const text = String(draft || "").trim();
      if (!text) return;
      setComposerText((current) =>
        mergeVoiceComposerDraftText(String(current || ""), text, opts?.mode ?? "append"),
      );
      focusComposerAfterSpeech();
    },
    [focusComposerAfterSpeech, setComposerText],
  );

  const fileDisabledReason = !selectedGroupId
    ? t("selectGroupFirst")
    : busy === "send"
      ? t("busy")
      : t("attachFile");
  const composerTextLayout = classNames(
    "whitespace-pre-wrap break-words",
    layout.compactViewport ? "py-1.5" : "py-2",
    suggested.showSuggestedUserMessage ? "pl-11 pr-4" : layout.compactViewport ? "px-2.5" : "px-4",
  );
  const isDirectMemberChat = Boolean(directRecipientId);
  const directMemberDisplayName =
    directRecipientName ||
    (directRecipientId ? memberNames.get(directRecipientId) || directRecipientId : "");
  const memberWake: DirectMemberWake =
    isDirectMemberChat &&
    composerGroupSettled &&
    !fixedReply &&
    (!destGroupId || destGroupId === selectedGroupId) &&
    !replyTarget?.toChet &&
    !parseSlashCommandInput(composerText, slashCommands)
      ? (directMemberWake ?? null)
      : null;
  const wakeOnSend = memberWake === "stopped";
  const sendShortcutLabel = "Enter";
  const sendButtonTitle = wakeOnSend
    ? t("workView.wakeAndSendShortcut", { shortcut: sendShortcutLabel })
    : t("sendMessageWithShortcut", {
        shortcut: sendShortcutLabel,
        defaultValue: "Send message ({{shortcut}})",
      });

  const nonInternalLocalActors = useMemo(
    () => actors.filter((a) => a.enabled !== false && !a.internal_kind),
    [actors],
  );
  const showTypingPlaceholder = Boolean(
    !layout.isPreviewUiStyle &&
    !sharedChat &&
    !isDirectMemberChat &&
    !layout.compactViewport &&
    selectedGroupId &&
    composerGroupSettled &&
    busy !== "send" &&
    composerText.length === 0 &&
    !suggested.showSuggestedUserMessage,
  );
  const sharedPlainTarget =
    plainChat &&
    unavailableRecipients.length === 0 &&
    (!destGroupId || destGroupId === selectedGroupId) &&
    inputHandlers.liveGroupMentionTokens.length === 0 &&
    inputHandlers.liveAgentMentionTokens.length === 0;
  const sharedDefaultRecipientId = String(sharedDefaultRecipient || "").trim();
  const sharedDefaultRecipientName =
    sharedPlainTarget && sharedDefaultRecipientId
      ? memberNames.get(sharedDefaultRecipientId) || sharedDefaultRecipientId
      : "";
  const composerPlaceholder = resolveComposerPlaceholder({
    t,
    showSuggestedUserMessage: suggested.showSuggestedUserMessage,
    showTypingPlaceholder,
    isDirectMemberChat,
    memberWake,
    wakeOnSend,
    directMemberDisplayName,
    sharedChat,
    sharedDefaultRecipientName,
    sharedPlainTarget,
    compactViewport: layout.compactViewport,
    isPreviewUiStyle: layout.isPreviewUiStyle,
  });

  const visibleUnavailableRecipients =
    selectedGroupActorsHydrating || recipientActorsBusy ? [] : unavailableRecipients;
  // Delivery to a member on a retired runtime is on hold; say so where the recipients are
  // chosen, with the way to switch. With no recipient chosen, the message goes to the Foreman.
  const retiredRecipients = useMemo(
    () =>
      resolveRetiredRecipients({
        actors,
        destGroupId,
        directRecipientId,
        selectedGroupId,
        fixedReply,
        toTokens,
        sharedChat,
      }),
    [actors, destGroupId, directRecipientId, selectedGroupId, fixedReply, toTokens, sharedChat],
  );
  const recipientTitles =
    fixedReply || isDirectMemberChat
      ? []
      : [
          ...visibleUnavailableRecipients.map((name) => t("unavailableRecipient", { name })),
          ...toTokens.map((token) => memberNames.get(token) || token),
        ];
  const compactRecipients = recipientTitles.length
    ? `${recipientTitles[0]}${recipientTitles.length > 1 ? ` +${recipientTitles.length - 1}` : ""}`
    : "";

  const attachDisabled = !selectedGroupId || busy === "send";
  const isSingleActorDefaultRoute =
    !sharedChat &&
    nonInternalLocalActors.length <= 1 &&
    toTokens.length === 0 &&
    visibleUnavailableRecipients.length === 0;

  const { composerRuntimeTarget, handleSaveActorQuickModel } = useComposerRuntimeTarget({
    actors,
    nonInternalLocalActors,
    destGroupId,
    directRecipientId,
    fixedReply,
    selectedGroupId,
    sharedChat,
    sharedDefaultRecipientId,
    toTokens,
    memberNames,
    webReadOnly,
  });

  return (
    <footer
      ref={layout.footerRef}
      data-composer-compact={layout.compact ? "true" : undefined}
      data-single-actor-group={isSingleActorDefaultRoute ? "true" : undefined}
      onPointerDownCapture={layout.onFooterPointerDownCapture}
      onClickCapture={layout.onFooterClickCapture}
      onBlurCapture={layout.onFooterBlurCapture}
      className={classNames(
        "relative z-40 flex-shrink-0 px-2 sm:px-4",
        // 手机软键盘弹起时不再保留底部 Home Indicator 安全区，避免键盘上方出现一大块死空白。
        layout.compactMode && layout.composerFocused
          ? "pt-1 pb-1.5"
          : layout.compactMode
            ? "pt-1 pb-[max(0.375rem,env(safe-area-inset-bottom,0px))]"
            : "pt-1.5 pb-[max(0.75rem,env(safe-area-inset-bottom,0px))]",
        "bg-[var(--color-chat-bg)]",
      )}
    >
      {composerNotice ? (
        <div className="chat-reading-width mb-1 flex justify-center" data-composer-notice>
          <AppNoticeFeedback notice={composerNotice} dismissNotice={dismissNotice} nearComposer />
        </div>
      ) : null}
      {!layout.compactMode ? (
        <ComposerResizeHandle {...layout.composerResize} label={t("layout:resizeComposer")} />
      ) : null}
      <div
        data-composer-surface
        className={classNames(
          "@container/composer chat-reading-width rounded-2xl border border-[var(--glass-border)] bg-[var(--glass-panel-bg)] shadow-sm transition-[border-color,box-shadow] duration-150 focus-within:border-[var(--color-border-secondary)] motion-reduce:transition-none",
          layout.compactMode ? "px-1 pt-0.5" : "px-1.5 pt-1",
        )}
      >
        <ComposerFailedSends groupId={selectedGroupId} isDark={isDark} />
        <ChetWaitingNotice groupId={selectedGroupId} actors={actors} />

        {replyTarget && (
          <ComposerReplyBar
            replyByDisplayName={replyByDisplayName}
            text={replyTarget.text}
            fixedReply={fixedReply}
            isDark={isDark}
            onCancelReply={onCancelReply}
          />
        )}

        <ComposerQuotedRefs
          quotedPresentationRef={quotedPresentationRef}
          quotedPresentationRefLabel={quotedPresentationRefLabel}
          onClearQuotedPresentationRef={onClearQuotedPresentationRef}
          quotedVoiceDocumentRef={quotedVoiceDocumentRef}
          quotedVoiceDocumentRefLabel={quotedVoiceDocumentRefLabel}
          onClearQuotedVoiceDocumentRef={onClearQuotedVoiceDocumentRef}
        />

        <ComposerFileTray
          groupId={selectedGroupId}
          files={composerFiles}
          onRemove={onRemoveComposerFile}
          removeLabel={(file) => t("removeAttachment", { name: file.name })}
        />

        {/* 使用 sr-only 而非 display:none，确保 iOS Safari / WKWebView 原生 label 激活文件选择器与 onChange 稳定触发。 */}
        <input
          id={fileInputId}
          ref={fileInputRef as RefObject<HTMLInputElement>}
          type="file"
          multiple
          disabled={attachDisabled}
          className="sr-only"
          onChange={(e) => {
            const files = Array.from(e.target.files || []);
            if (files.length > 0) appendComposerFiles(files);
            e.target.value = "";
          }}
        />

        {/* Integrated composer */}
        <div className="flex flex-col">
          {!fixedReply && !isDirectMemberChat && (
            <ComposerRecipientsRow
              isDark={isDark}
              isSmallScreen={isSmallScreen}
              selectedGroupId={selectedGroupId}
              busy={busy}
              actors={actors}
              sharedPeople={sharedPeople}
              sharedAgents={sharedAgents}
              sharedNames={sharedChat ? memberNames : undefined}
              selectedGroupActorsHydrating={selectedGroupActorsHydrating}
              toTokens={toTokens}
              unavailableRecipients={visibleUnavailableRecipients}
              onToggleRecipient={(id) => {
                onToggleRecipient(id);
                if (sharedChat) composerRef.current?.focus();
              }}
              onClearRecipients={() => {
                onClearRecipients();
                if (sharedChat) composerRef.current?.focus();
              }}
            />
          )}
          <div className="relative flex min-w-0 flex-1 flex-col" data-composer-inner>
            <ComposerInputField
              isDark={isDark}
              selectedGroupId={selectedGroupId}
              compact={layout.compact}
              sharedChat={sharedChat}
              memberWake={memberWake}
              composerRef={composerRef}
              composerText={composerText}
              composerPlaceholder={composerPlaceholder}
              composerTextLayout={composerTextLayout}
              composerScrollTop={inputHandlers.composerScrollTop}
              setComposerScrollTop={inputHandlers.setComposerScrollTop}
              composerFocused={layout.composerFocused}
              setComposerFocused={layout.setComposerFocused}
              composerFontSize={layout.composerFontSize}
              composerLineHeight={layout.composerLineHeight}
              expandedMinHeight={layout.expandedMinHeight}
              expandedMaxHeight={layout.expandedMaxHeight}
              hintMinHeight={layout.hintMinHeight}
              setHintMinHeight={layout.setHintMinHeight}
              showTypingPlaceholder={showTypingPlaceholder}
              composerHelpId={composerHelpId}
              sendShortcutLabel={sendShortcutLabel}
              pathRoot={pathRoot}
              retiredRecipients={retiredRecipients}
              memberNames={memberNames}
              recipientTitles={recipientTitles}
              compactRecipients={compactRecipients}
              onExpandCompactRecipients={layout.expandCompactRecipients}
              setVoiceStatusTarget={setVoiceStatusTarget}
              liveGroupMentionTokens={inputHandlers.liveGroupMentionTokens}
              liveAgentMentionTokens={inputHandlers.liveAgentMentionTokens}
              draftTaskTokens={inputHandlers.draftTaskTokens}
              visibleMentions={inputHandlers.visibleMentions}
              slashSuggestions={inputHandlers.slashSuggestions}
              visibleSlashSuggestions={inputHandlers.visibleSlashSuggestions}
              hasMoreSlashSuggestions={inputHandlers.hasMoreSlashSuggestions}
              loadMoreSlashCommands={inputHandlers.loadMoreSlashCommands}
              hasSuggestionChoices={inputHandlers.hasSuggestionChoices}
              suggestionAnchor={inputHandlers.suggestionAnchor}
              showMentionMenu={showMentionMenu}
              setShowMentionMenu={setShowMentionMenu}
              showSlashMenu={inputHandlers.showSlashMenu}
              setShowSlashMenu={inputHandlers.setShowSlashMenu}
              connectMentionStatus={connectMentionStatus}
              onSelectMention={inputHandlers.selectMention}
              onSelectSlashCommand={inputHandlers.selectSlashCommand}
              clearActiveMention={inputHandlers.clearActiveMention}
              rememberSelection={inputHandlers.rememberSelection}
              updateMenu={inputHandlers.updateMenu}
              setMentionComposing={inputHandlers.setMentionComposing}
              exitComposerHistory={exitComposerHistory}
              handlePaste={inputHandlers.handlePaste}
              handleChange={inputHandlers.handleChange}
              handleKeyDown={inputHandlers.handleKeyDown}
              showSuggestedUserMessage={suggested.showSuggestedUserMessage}
              suggestedUserMessage={suggested.suggestedUserMessage}
              suggestedUserMessageHelpId={suggested.suggestedUserMessageHelpId}
              suggestedUserMessageHintLabel={suggested.suggestedUserMessageHintLabel}
              suggestedUserMessageUseLabel={suggested.suggestedUserMessageUseLabel}
              acceptSuggestedUserMessage={suggested.acceptSuggestedUserMessage}
            />

            {/* Row 3 — Action bar */}
            <ComposerActionBar
              isDark={isDark}
              compactViewport={layout.compactViewport}
              selectedGroupId={selectedGroupId}
              busy={busy}
              composerGroupSettled={composerGroupSettled}
              composerText={composerText}
              fileInputId={fileInputId}
              fileInputRef={fileInputRef}
              attachDisabled={attachDisabled}
              fileDisabledReason={fileDisabledReason}
              voiceStatusTarget={voiceStatusTarget}
              voiceCaptureMode={voiceCaptureMode}
              setVoiceCaptureMode={setVoiceCaptureMode}
              composerAssistantContext={composerAssistantContext}
              onQuoteVoiceDocumentRef={onQuoteVoiceDocumentRef}
              fillPromptDraftFromSpeech={fillPromptDraftFromSpeech}
              focusComposerAfterSpeech={focusComposerAfterSpeech}
              setVoiceBlocksCompact={layout.setVoiceBlocksCompact}
              memberWake={memberWake}
              directMemberDisplayName={directMemberDisplayName}
              composerRuntimeTarget={composerRuntimeTarget}
              onSaveActorQuickModel={handleSaveActorQuickModel}
              wakeOnSend={wakeOnSend}
              onSendMessage={onSendMessage}
              sendInFlight={sendInFlight}
              uploadInFlight={uploadInFlight}
              onStopUploadWaiting={onStopUploadWaiting}
              canStopActiveTurn={canStopActiveTurn}
              stoppingActiveTurn={stoppingActiveTurn}
              onStopActiveTurn={onStopActiveTurn}
              canSend={canSend}
              sendButtonTitle={sendButtonTitle}
            />
          </div>
        </div>
      </div>
    </footer>
  );
}
