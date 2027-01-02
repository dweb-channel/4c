import type {
  ChangeEvent,
  ClipboardEvent,
  Dispatch,
  KeyboardEvent,
  RefObject,
  SetStateAction,
} from "react";
import { TriggerMenuInput } from "@ui-sdk/react/trigger-menu";
import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import type { DirectMemberWake } from "../../hooks/chat/useDirectMemberWake";
import type {
  ComposerAgentMentionToken,
  ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import type { MessageTaskToken } from "../../utils/mentionHighlight";
import type { SlashCommandItem } from "../../utils/slashCommands";
import type { SuggestedUserMessage } from "../../utils/suggestedUserMessage";
import { classNames } from "../../utils/classNames";
import { useModalStore } from "../../stores";
import { SparklesIcon } from "../../components/Icons";
import type { ComposerMentionSuggestion } from "./chatMentionSuggestions";
import { ChatMentionMenu } from "./ChatMentionMenu";
import { ComposerMentionOverlay } from "./ComposerMentionOverlay";
import { ComposerSuggestionPopup } from "./ComposerSuggestionPopup";
import { ComposerTriggerMenu } from "./ComposerTriggerMenu";
import { ComposerTypingPlaceholder } from "./ComposerTypingPlaceholder";
import { SlashCommandMenu } from "./SlashCommandMenu";
import { afterTap } from "./chatComposerHelpers";

interface ComposerInputFieldProps {
  isDark: boolean;
  selectedGroupId: string;
  compact: boolean;
  sharedChat: boolean;
  memberWake: DirectMemberWake;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  composerText: string;
  composerPlaceholder: string;
  composerTextLayout: string;
  composerScrollTop: number;
  setComposerScrollTop: Dispatch<SetStateAction<number>>;
  composerFocused: boolean;
  setComposerFocused: Dispatch<SetStateAction<boolean>>;
  composerFontSize: number;
  composerLineHeight: number;
  expandedMinHeight: string;
  expandedMaxHeight: string;
  hintMinHeight: number;
  setHintMinHeight: Dispatch<SetStateAction<number>>;
  showTypingPlaceholder: boolean;
  composerHelpId: string;
  sendShortcutLabel: string;
  pathRoot?: string;
  retiredRecipients: Actor[];
  memberNames: ReadonlyMap<string, string>;
  recipientTitles: string[];
  compactRecipients: string;
  onExpandCompactRecipients: () => void;
  setVoiceStatusTarget: Dispatch<SetStateAction<HTMLDivElement | null>>;
  liveGroupMentionTokens: readonly ComposerGroupMentionToken[];
  liveAgentMentionTokens: readonly ComposerAgentMentionToken[];
  draftTaskTokens: readonly MessageTaskToken[];
  visibleMentions: ComposerMentionSuggestion[];
  slashSuggestions: SlashCommandItem[];
  visibleSlashSuggestions: SlashCommandItem[];
  hasMoreSlashSuggestions: boolean;
  loadMoreSlashCommands: () => void;
  hasSuggestionChoices: boolean;
  suggestionAnchor: Pick<Element, "getBoundingClientRect">;
  showMentionMenu: boolean;
  setShowMentionMenu: Dispatch<SetStateAction<boolean>>;
  showSlashMenu: boolean;
  setShowSlashMenu: Dispatch<SetStateAction<boolean>>;
  connectMentionStatus?: "loading" | "incomplete";
  onSelectMention: (item: ComposerMentionSuggestion) => void;
  onSelectSlashCommand: (item: SlashCommandItem | undefined) => void;
  clearActiveMention: () => void;
  rememberSelection: (input: HTMLTextAreaElement) => void;
  updateMenu: (value: string, selectionStart: number, selectionEnd: number) => void;
  setMentionComposing: Dispatch<SetStateAction<boolean>>;
  exitComposerHistory: () => void;
  handlePaste: (e: ClipboardEvent<HTMLTextAreaElement>) => void;
  handleChange: (e: ChangeEvent<HTMLTextAreaElement>) => void;
  handleKeyDown: (e: KeyboardEvent<HTMLTextAreaElement>) => void;
  showSuggestedUserMessage: boolean;
  suggestedUserMessage: SuggestedUserMessage | null;
  suggestedUserMessageHelpId?: string;
  suggestedUserMessageHintLabel: string;
  suggestedUserMessageUseLabel: string;
  acceptSuggestedUserMessage: () => void;
}

export function ComposerInputField({
  isDark,
  selectedGroupId,
  compact,
  sharedChat,
  memberWake,
  composerRef,
  composerText,
  composerPlaceholder,
  composerTextLayout,
  composerScrollTop,
  setComposerScrollTop,
  composerFocused,
  setComposerFocused,
  composerFontSize,
  composerLineHeight,
  expandedMinHeight,
  expandedMaxHeight,
  hintMinHeight,
  setHintMinHeight,
  showTypingPlaceholder,
  composerHelpId,
  sendShortcutLabel,
  pathRoot,
  retiredRecipients,
  memberNames,
  recipientTitles,
  compactRecipients,
  onExpandCompactRecipients,
  setVoiceStatusTarget,
  liveGroupMentionTokens,
  liveAgentMentionTokens,
  draftTaskTokens,
  visibleMentions,
  slashSuggestions,
  visibleSlashSuggestions,
  hasMoreSlashSuggestions,
  loadMoreSlashCommands,
  hasSuggestionChoices,
  suggestionAnchor,
  showMentionMenu,
  setShowMentionMenu,
  showSlashMenu,
  setShowSlashMenu,
  connectMentionStatus,
  onSelectMention,
  onSelectSlashCommand,
  clearActiveMention,
  rememberSelection,
  updateMenu,
  setMentionComposing,
  exitComposerHistory,
  handlePaste,
  handleChange,
  handleKeyDown,
  showSuggestedUserMessage,
  suggestedUserMessage,
  suggestedUserMessageHelpId,
  suggestedUserMessageHintLabel,
  suggestedUserMessageUseLabel,
  acceptSuggestedUserMessage,
}: ComposerInputFieldProps) {
  const { t } = useTranslation("chat");

  return (
    <>
      {retiredRecipients.length > 0 ? (
        <p
          data-composer-retired-recipients
          className="flex flex-wrap items-center gap-x-2 px-3 pb-1 text-xs text-[var(--color-text-secondary)]"
        >
          <span>
            {t("retiredRecipients", {
              names: retiredRecipients
                .map((actor) => memberNames.get(actor.id) || actor.id)
                .join(", "),
            })}
          </span>
          <button
            type="button"
            className="!min-h-0 !min-w-0 font-medium text-[var(--color-text-primary)] underline underline-offset-2"
            onClick={() => useModalStore.getState().openActorEditor(retiredRecipients[0])}
          >
            {t("retiredRecipientsAction")}
          </button>
        </p>
      ) : null}

      <div ref={setVoiceStatusTarget} data-voice-mobile-status-slot />

      {/* Row 2 — Textarea */}
      <div className="relative min-w-0 flex-1" data-composer-input>
        {compact && !sharedChat && compactRecipients ? (
          <button
            type="button"
            className="compact-composer-recipients"
            aria-label={`${t("to", "To")}: ${recipientTitles.join(", ")}`}
            title={recipientTitles.join(", ")}
            onClick={onExpandCompactRecipients}
          >
            <span>{compactRecipients}</span>
          </button>
        ) : null}
        {liveGroupMentionTokens.length ||
        liveAgentMentionTokens.length ||
        draftTaskTokens.length ? (
          <ComposerMentionOverlay
            text={composerText}
            groupTokens={liveGroupMentionTokens}
            agentTokens={liveAgentMentionTokens}
            taskTokens={draftTaskTokens}
            pathRoot={pathRoot}
            scrollTop={composerScrollTop}
            textLayout={composerTextLayout}
            minHeight={expandedMinHeight}
            maxHeight={expandedMaxHeight}
            fontSize={composerFontSize}
            lineHeight={composerLineHeight}
          />
        ) : null}
        <ComposerTriggerMenu
          fieldRef={composerRef}
          text={composerText}
          mentions={visibleMentions}
          commands={slashSuggestions}
          onMention={onSelectMention}
          onCommand={onSelectSlashCommand}
          open={hasSuggestionChoices}
          loading={showMentionMenu && connectMentionStatus === "loading"}
          onDismiss={() => {
            setShowMentionMenu(false);
            setShowSlashMenu(false);
            clearActiveMention();
          }}
        >
          <TriggerMenuInput
            ref={composerRef as RefObject<HTMLTextAreaElement>}
            className={classNames(
              "relative w-full bg-transparent border-none resize-none overflow-y-auto scrollbar-hide focus:outline-none focus:ring-0 focus-visible:shadow-none text-[var(--color-text-primary)] placeholder:text-[var(--color-text-muted)]",
              composerTextLayout,
              compact && memberWake && "placeholder:whitespace-nowrap placeholder:text-ellipsis",
            )}
            style={{
              minHeight: compact
                ? "36px"
                : showTypingPlaceholder
                  ? `max(${hintMinHeight}px, ${expandedMinHeight})`
                  : expandedMinHeight,
              maxHeight: compact ? "36px" : expandedMaxHeight,
              fontSize: `${composerFontSize}px`,
              lineHeight: `${composerLineHeight}px`,
              border: "none",
              outline: "none",
              boxShadow: "none",
              // 紧凑态保持完整宽度单行输入，纵向居中贴合下方统一工具栏。
              ...(compact
                ? { padding: `${Math.max(0, (36 - composerLineHeight) / 2)}px 10px` }
                : {}),
            }}
            placeholder={composerPlaceholder}
            rows={1}
            value={composerText}
            onPaste={handlePaste}
            onBeforeInput={(event) => rememberSelection(event.currentTarget)}
            onChange={handleChange}
            onCompositionStart={() => setMentionComposing(true)}
            onCompositionEnd={() => setMentionComposing(false)}
            onKeyDown={handleKeyDown}
            onKeyDownCapture={(event) => {
              // Safari can report an IME confirmation as Enter with keyCode 229.
              if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) {
                event.stopPropagation();
              }
            }}
            onPointerDown={exitComposerHistory}
            onSelect={(event) => {
              const input = event.currentTarget;
              rememberSelection(input);
              if (showMentionMenu)
                updateMenu(input.value, input.selectionStart, input.selectionEnd);
            }}
            onScroll={(event) => setComposerScrollTop(event.currentTarget.scrollTop)}
            onFocus={() => setComposerFocused(true)}
            onBlur={() => {
              afterTap(() => setComposerFocused(document.activeElement === composerRef.current));
              setTimeout(() => {
                const field = composerRef.current;
                if (field && field.ownerDocument.activeElement !== field) setShowMentionMenu(false);
              }, 150);
            }}
            aria-label={t("messageInput")}
            aria-describedby={[composerHelpId, suggestedUserMessageHelpId]
              .filter(Boolean)
              .join(" ")}
          />
          {showTypingPlaceholder && (
            <ComposerTypingPlaceholder
              key={selectedGroupId}
              focused={composerFocused}
              fontSize={composerFontSize}
              lineHeight={composerLineHeight}
              onHeightChange={setHintMinHeight}
            />
          )}
          {showSuggestedUserMessage && suggestedUserMessage ? (
            <button
              type="button"
              className={classNames(
                "absolute left-3 top-3 z-10 flex h-6 w-6 !min-h-0 !min-w-0 items-center justify-center rounded-md transition-colors after:absolute after:-inset-1.5 after:content-['']",
                isDark
                  ? "text-white/45 hover:bg-white/10 hover:text-white/75"
                  : "text-gray-400 hover:bg-black/[0.06] hover:text-gray-600",
              )}
              onClick={acceptSuggestedUserMessage}
              aria-label={suggestedUserMessageUseLabel}
              title={suggestedUserMessageUseLabel}
            >
              <SparklesIcon size={14} aria-hidden="true" />
            </button>
          ) : null}
          {showSuggestedUserMessage && suggestedUserMessage ? (
            <div
              className={classNames(
                "pointer-events-none absolute inset-x-0 top-0 overflow-hidden py-3 pl-11 pr-4 whitespace-pre-wrap",
                isDark ? "text-white/22" : "text-gray-400/80",
              )}
              style={{
                maxHeight: expandedMaxHeight,
                fontSize: `${composerFontSize}px`,
                lineHeight: `${composerLineHeight}px`,
              }}
              aria-hidden="true"
            >
              {suggestedUserMessage.text}
            </div>
          ) : null}
          {showSuggestedUserMessage && suggestedUserMessageHelpId ? (
            <span id={suggestedUserMessageHelpId} className="sr-only">
              {suggestedUserMessageHintLabel}
            </span>
          ) : null}

          <ComposerSuggestionPopup
            active={hasSuggestionChoices}
            anchor={suggestionAnchor}
            commands={showSlashMenu}
            onLoadMore={
              showSlashMenu && hasMoreSlashSuggestions ? loadMoreSlashCommands : undefined
            }
          >
            {showSlashMenu ? (
              <SlashCommandMenu
                isDark={isDark}
                suggestions={visibleSlashSuggestions}
                onLoadMore={hasMoreSlashSuggestions ? loadMoreSlashCommands : undefined}
                loadMoreLabel={t("slashCommandLoadMore", { defaultValue: "Scroll for more" })}
              />
            ) : (
              <ChatMentionMenu items={visibleMentions} status={connectMentionStatus} />
            )}
          </ComposerSuggestionPopup>
          {showMentionMenu && !visibleMentions.length && connectMentionStatus && (
            <div
              role="status"
              data-lcd-menu
              className="glass-panel absolute bottom-full left-2 z-30 mb-3 rounded-xl px-4 py-2 text-xs"
            >
              {t(
                connectMentionStatus === "loading"
                  ? "connectMentionLoading"
                  : "connectMentionIncomplete",
              )}
            </div>
          )}
        </ComposerTriggerMenu>
      </div>
      <span id={composerHelpId} className="sr-only">
        {t("composerPromptSkill")} {t("composerPromptActor")} {t("composerPromptGroup")}{" "}
        {t("composerSendShortcut", { shortcut: sendShortcutLabel })}
      </span>
    </>
  );
}
