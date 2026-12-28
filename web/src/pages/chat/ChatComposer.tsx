import { TriggerMenuInput } from "@ui-sdk/react/trigger-menu";
import { ComposerSuggestionPopup } from "./ComposerSuggestionPopup";
import { ComposerTriggerMenu } from "./ComposerTriggerMenu";
import { ComposerSendControl } from "./ComposerSendControl";
import { ComposerTypingPlaceholder } from "./ComposerTypingPlaceholder";
import { ComposerResizeHandle } from "./ComposerResizeHandle";
import { ComposerFailedSends } from "./ComposerFailedSends";
import { useComposerHeightResize } from "./useComposerHeightResize";

// ChatComposer renders the chat message composer.
import type { Dispatch, RefObject, SetStateAction } from "react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useId } from "react";
import {
  Actor,
  GroupMeta,
  LedgerEvent,
  PresentationMessageRef,
  RUNTIME_INFO,
  ReplyTarget,
  SharedGroupPerson,
  SharedGroupAgent,
  Task,
  VoiceDocumentMessageRef,
} from "../../types";
import { classNames } from "../../utils/classNames";
import { ComposerReplyBar } from "./ComposerReplyBar";
import {
  AttachmentIcon,
  AtSignIcon,
  ChevronDownIcon,
  CloseIcon,
  FolderIcon,
  PlusIcon,
  SparklesIcon,
} from "../../components/Icons";
import { getPresentationRefChipLabel } from "../../utils/presentationRefs";
import { getVoiceDocumentRefLabel } from "../../utils/voiceDocumentRefs";
import { useTranslation } from "react-i18next";
import {
  LazyVoiceSecretaryComposerControl,
  type VoiceSecretaryCaptureMode,
} from "./LazyVoiceSecretaryComposerControl";
import { SlashCommandMenu } from "./SlashCommandMenu";
import { AppNoticeFeedback } from "../../components/app/AppFeedback";
import { useGroupStore, useModalStore } from "../../stores";
import { getChatSession, useUIStore } from "../../stores/useUIStore";
import {
  filterSlashCommands,
  normalizeSlashCommandInput,
  getVisibleSlashCommandPage,
  type SlashCommandItem,
} from "../../utils/slashCommands";
import { getComposerCanSend } from "./chatComposerActions";
import { ComposerFileTray } from "./ComposerFileTray";
import { ComposerMentionOverlay } from "./ComposerMentionOverlay";
import { getMentionMenuLeft, getMentionTriggerX } from "./mentionMenuPosition";
import { ChatMentionMenu } from "./ChatMentionMenu";
import { useComposerMentionInput } from "./useComposerMentionInput";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";
import { useGroupTaskIndex } from "../../hooks/chat/useGroupTaskIndex";
import {
  extractMessageTaskCandidateIds,
  type MessageTaskToken,
} from "../../utils/mentionHighlight";
import {
  addComposerTaskMentionSuggestions,
  isComposerTaskMentionFilter,
  resolveComposerHashRouting,
  type ComposerMentionKind,
  type ComposerMentionSuggestion,
} from "./chatMentionSuggestions";
import type {
  ComposerAgentMentionToken,
  ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import {
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
} from "../../hooks/composerGroupMentions";
import {
  composerTargetAllowsSuggestedUserMessage,
  consumeSuggestedUserMessage,
  latestSuggestedUserMessage,
  readConsumedSuggestedUserMessageIds,
} from "../../utils/suggestedUserMessage";
import { ComposerRecipientsRow } from "./ComposerRecipientsRow";
import { useComposerTextareaAutoResize } from "./useComposerTextareaAutoResize";
import { mergeVoiceComposerDraftText } from "./voice-secretary/voiceComposerDraftRouting";
import { useShortTouchViewport } from "../../hooks/useShortTouchViewport";
import { clipboardFiles } from "../../utils/clipboardFiles";
import { isComposerSendKeystroke } from "../../stores/composerSendKey";
import {
  buildComposerHistoryEntries,
  canStartComposerHistory,
  getComposerHistoryText,
  moveComposerHistory,
  startComposerHistory,
  type ComposerHistorySession,
} from "./chatComposerHistory";
import { useComposerStore } from "../../stores/useComposerStore";

const SLASH_COMMAND_PAGE_SIZE = 8;
const MENTION_MENU_DESKTOP_WIDTH = 320;
const COLLAPSE_AFTER_TAP_MS = 350;

/** A tap moves focus just before its click. Collapsing the composer at once
 *  would slide the controls above it out from under that click. */
function afterTap(apply: () => void) {
  window.setTimeout(apply, COLLAPSE_AFTER_TAP_MS);
}

/** As afterTap, for a press still held: a slow tap is a tap too. */
function afterRelease(apply: () => void) {
  const released = () => {
    window.removeEventListener("pointerup", released, true);
    window.removeEventListener("pointercancel", released, true);
    afterTap(apply);
  };
  window.addEventListener("pointerup", released, true);
  window.addEventListener("pointercancel", released, true);
}

function cleanVoicePromptContextText(value: unknown, maxLen = 240): string {
  const text = String(value || "")
    .replace(/\s+/g, " ")
    .trim();
  if (text.length <= maxLen) return text;
  return `${text.slice(0, Math.max(1, maxLen - 1)).trimEnd()}…`;
}

function buildRecentChatExcerptForVoicePrompt(events: LedgerEvent[]): string {
  const rows: string[] = [];
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const event = events[index];
    if (String(event?.kind || "") !== "chat.message") continue;
    const data =
      event?.data && typeof event.data === "object" ? (event.data as Record<string, unknown>) : {};
    const text = cleanVoicePromptContextText(data.text, 220);
    if (!text) continue;
    const by = cleanVoicePromptContextText(event.by || data.by || "unknown", 40) || "unknown";
    rows.push(`${by}: ${text}`);
    if (rows.length >= 4) break;
  }
  return rows.reverse().join("\n").slice(0, 1000);
}

export interface ChatComposerProps {
  isDark: boolean;
  isSmallScreen: boolean;
  keepExpanded?: boolean;
  /** Reports activity the composer must stay in view for: recording or an open menu. */
  onHoldChange?: (state: { groupId: string; held: boolean }) => void;
  /** Reports each change between the collapsed row and the full composer. */
  onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
  selectedGroupId: string;
  actors: Actor[];
  recipientActorsBusy?: boolean;
  destGroupId: string;
  setDestGroupId: (groupId: string) => void;
  composerGroupSettled: boolean;
  composerRouteGroups?: GroupMeta[];
  selectedGroupActorsHydrating?: boolean;
  destGroupScopeLabel?: string;
  busy: string;
  sendInFlight: boolean;
  uploadInFlight?: boolean;
  onStopUploadWaiting?: () => void;
  canStopActiveTurn?: boolean;
  stoppingActiveTurn?: boolean;
  onStopActiveTurn?: () => void;
  recentMessages?: LedgerEvent[];
  suggestionSourceMessages?: LedgerEvent[];

  // Reply
  replyTarget: ReplyTarget;
  onCancelReply: () => void;
  quotedPresentationRef: PresentationMessageRef | null;
  onClearQuotedPresentationRef: () => void;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  onQuoteVoiceDocumentRef: (ref: VoiceDocumentMessageRef) => void;
  onClearQuotedVoiceDocumentRef: () => void;

  // Recipients
  /** 处于成员 Tab 的 1 对 1 对话模式时锁定收件人并隐藏群聊 @ 收件人行。 */
  directRecipientId?: string | null;
  directRecipientName?: string;
  sharedPeople?: SharedGroupPerson[];
  sharedChat?: boolean;
  sharedAgents?: SharedGroupAgent[];
  sharedDefaultRecipient?: string;
  toTokens: string[];
  unavailableRecipients?: string[];
  onToggleRecipient: (token: string) => void;
  onClearRecipients: () => void;

  // Files
  composerFiles: File[];
  onRemoveComposerFile: (index: number) => void;
  appendComposerFiles: (files: File[]) => void;
  fileInputRef: RefObject<HTMLInputElement | null>;

  // Text input
  composerRef: RefObject<HTMLTextAreaElement | null>;
  setComposerText: Dispatch<SetStateAction<string>>;
  prefixOnlyDraft: boolean;
  onSendMessage: () => void;

  // Mention menu
  showMentionMenu: boolean;
  setShowMentionMenu: Dispatch<SetStateAction<boolean>>;
  mentionSuggestions: ComposerMentionSuggestion[];
  taskMentionFilter?: string;
  taskById?: ReadonlyMap<string, Task>;
  pathRoot?: string;
  connectMentionStatus?: "loading" | "incomplete";
  setMentionFilter: Dispatch<SetStateAction<string>>;
  setMentionKind: Dispatch<SetStateAction<ComposerMentionKind>>;
  setMentionActorScope: Dispatch<SetStateAction<"selected" | "destination">>;
  setMentionTargetGroupId: Dispatch<SetStateAction<string>>;
  setMentionTriggerIndex?: Dispatch<SetStateAction<number | null>>;
  composerGroupMentionTokens: ComposerGroupMentionToken[];
  setComposerGroupMentionTokens: Dispatch<SetStateAction<ComposerGroupMentionToken[]>>;
  composerAgentMentionTokens: ComposerAgentMentionToken[];
  setComposerAgentMentionTokens: Dispatch<SetStateAction<ComposerAgentMentionToken[]>>;
  slashCommands: SlashCommandItem[];
}

export function ChatComposer({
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
  destGroupScopeLabel: _destGroupScopeLabel,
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
}: ChatComposerProps) {
  // The draft text is owned here, not by ChatTab: only the composer needs a
  // re-render per keystroke.
  const composerText = useComposerStore((s) => s.composerText);
  const isWebAdmin = useUIStore((s) => s.isWebAdmin);
  const composerHistoryRef = useRef<ComposerHistorySession | null>(null);
  const [mentionComposing, setMentionComposing] = useState(false);
  const [composerFocused, setComposerFocused] = useState(false);
  // A member key shows its terminal once its click has landed: the composer it took focus
  // from collapses at once instead of after the tap delay, so the terminal view measures
  // its final space before placing the member's pane.
  const terminalRevealNonce = useUIStore((s) => s.terminalRevealNonce);
  useLayoutEffect(() => {
    if (!terminalRevealNonce) return;
    setComposerFocused(document.activeElement === composerRef.current);
  }, [terminalRevealNonce, composerRef]);
  const [expandedGroup, setExpandedGroup] = useState("");
  const [voiceBlocksCompact, setVoiceBlocksCompact] = useState(false);
  const shortTouchViewport = useShortTouchViewport();
  const compactViewport = isSmallScreen || shortTouchViewport;
  // Phones collapse an idle composer to one row.
  const compactMode = compactViewport;
  const composerHelpId = useId();
  const fileInputId = useId();
  const [hintMinHeight, setHintMinHeight] = useState(0);
  const [showSlashMenu, setShowSlashMenu] = useState(false);
  const [slashVisibleCount, setSlashVisibleCount] = useState(SLASH_COMMAND_PAGE_SIZE);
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
  const [mentionMenuLeft, setMentionMenuLeft] = useState(8);
  const [composerScrollTop, setComposerScrollTop] = useState(0);
  const [sessionConsumedSuggestedUserMessageIds, setSessionConsumedSuggestedUserMessageIds] =
    useState<Set<string>>(() => new Set());
  const { t } = useTranslation("chat");
  const composerNotice = useUIStore((state) =>
    !state.webReadOnly && state.notice?.composerGroupId === selectedGroupId ? state.notice : null,
  );
  const dismissNotice = useUIStore((state) => state.dismissNotice);
  const groupSettings = useGroupStore((state) => state.groupSettings);
  const groups = useGroupStore((state) => state.groups);
  const routeGroups = composerRouteGroups.length > 0 ? composerRouteGroups : groups;
  const refreshSettings = useGroupStore((state) => state.refreshSettings);
  const readRootFontScale = () => {
    if (typeof document === "undefined") return 1;
    const rootFontSize = parseFloat(window.getComputedStyle(document.documentElement).fontSize);
    if (!Number.isFinite(rootFontSize) || rootFontSize <= 0) return 1;
    return rootFontSize / 16;
  };

  const readIsPreviewUiStyle = () =>
    typeof document !== "undefined" && document.documentElement.dataset.uiStyle === "preview";
  const [rootFontScale, setRootFontScale] = useState(readRootFontScale);
  const [isPreviewUiStyle, setIsPreviewUiStyle] = useState(readIsPreviewUiStyle);
  const footerRef = useRef<HTMLElement>(null);
  const composerResize = useComposerHeightResize({
    footerRef,
    composerRef,
    // A dragged height would fight the terminal layout, which keeps its panes while typing.
    enabled: !compactMode,
    scale: rootFontScale,
  });
  const composerFontSize = (isSmallScreen ? 15 : isPreviewUiStyle ? 14 : 13) * rootFontScale;
  const composerLineHeight = (isSmallScreen ? 22 : isPreviewUiStyle ? 22 : 20) * rootFontScale;
  const minComposerHeight = compactMode
    ? Math.max(36, composerLineHeight + 12 * rootFontScale)
    : composerResize.minHeight;
  const maxComposerHeight = compactMode ? 112 * rootFontScale : composerResize.maxHeight;
  const expandedMinHeight = compactMode
    ? `${minComposerHeight}px`
    : `var(--composer-min-height, ${minComposerHeight}px)`;
  const expandedMaxHeight = compactMode
    ? `${maxComposerHeight}px`
    : `var(--composer-max-height, ${maxComposerHeight}px)`;
  useEffect(() => {
    if (!compactMode) return;
    const closeWhenOutside = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element) || footerRef.current?.contains(target)) return;
      if (target.closest('[role="dialog"], [role="menu"], [role="listbox"]')) return;
      afterRelease(() => setExpandedGroup(""));
    };
    document.addEventListener("pointerdown", closeWhenOutside, true);
    return () => document.removeEventListener("pointerdown", closeWhenOutside, true);
  }, [compactMode]);

  const exitComposerHistory = useCallback(() => {
    composerHistoryRef.current = null;
  }, []);

  const applyComposerHistoryText = useCallback(
    (text: string) => {
      // History recalls text only. Structured mention tokens encode routing context
      // from an older draft and must never be revived implicitly.
      setComposerGroupMentionTokens([]);
      setComposerAgentMentionTokens([]);
      setComposerText(text);
      requestAnimationFrame(() => {
        const textarea = composerRef.current;
        if (!textarea) return;
        textarea.focus();
        const end = textarea.value.length;
        textarea.setSelectionRange(end, end);
        textarea.scrollTop = textarea.scrollHeight;
        setComposerScrollTop(textarea.scrollTop);
      });
    },
    [composerRef, setComposerAgentMentionTokens, setComposerGroupMentionTokens, setComposerText],
  );

  useEffect(() => {
    exitComposerHistory();
  }, [exitComposerHistory, selectedGroupId]);

  useEffect(() => {
    const session = composerHistoryRef.current;
    if (!session) return;
    if (session.groupId !== selectedGroupId || composerText !== getComposerHistoryText(session)) {
      exitComposerHistory();
    }
  }, [composerText, exitComposerHistory, selectedGroupId]);

  const updateMentionMenuPosition = useCallback(
    (textToTrigger: string) => {
      const el = composerRef.current;
      if (!el || isSmallScreen) {
        setMentionMenuLeft(8);
        return;
      }
      setMentionMenuLeft(
        getMentionMenuLeft({
          triggerX: getMentionTriggerX(el, textToTrigger),
          containerWidth: el.clientWidth,
          menuWidth: MENTION_MENU_DESKTOP_WIDTH,
        }),
      );
    },
    [composerRef, isSmallScreen],
  );
  const suggestionAnchor = useMemo(
    () => ({
      getBoundingClientRect: () => {
        const box = composerRef.current?.parentElement?.getBoundingClientRect();
        if (!box) return new DOMRect();
        const left = isSmallScreen || showSlashMenu ? 8 : mentionMenuLeft;
        return new DOMRect(
          box.left + left,
          box.top,
          isSmallScreen ? Math.max(0, box.width - 16) : 0,
          0,
        );
      },
    }),
    [composerRef, isSmallScreen, mentionMenuLeft, showSlashMenu],
  );
  const { clearActiveMention, rememberSelection, selectMention, updateMenu, updateText } =
    useComposerMentionInput({
      text: composerText,
      getState: () => {
        const state = useComposerStore.getState();
        return {
          text: state.composerText,
          groupTokens: state.composerGroupMentionTokens,
          agentTokens: state.composerAgentMentionTokens,
        };
      },
      composerRef,
      setText: setComposerText,
      setGroupTokens: setComposerGroupMentionTokens,
      setAgentTokens: setComposerAgentMentionTokens,
      setShowMenu: setShowMentionMenu,
      setFilter: setMentionFilter,
      setKind: setMentionKind,
      setActorScope: setMentionActorScope,
      setTargetGroupId: setMentionTargetGroupId,
      setTriggerIndex: setMentionTriggerIndex,
      updateMenuPosition: updateMentionMenuPosition,
      pickSharedRecipient:
        sharedChat && !replyTarget?.crossGroup && !replyTarget?.connectInstanceId
          ? (id) => {
              if (!toTokens.includes(id)) onToggleRecipient(id);
            }
          : undefined,
    });
  const taskFilter =
    showMentionMenu &&
    composerGroupSettled &&
    !mentionComposing &&
    isComposerTaskMentionFilter(taskMentionFilter)
      ? taskMentionFilter
      : undefined;
  const draftTaskIds = useMemo(
    () => (composerGroupSettled ? extractMessageTaskCandidateIds(composerText) : []),
    [composerGroupSettled, composerText],
  );
  const {
    ready: taskIndexReady,
    entries: taskIndex,
    byId: indexedTasksById,
  } = useGroupTaskIndex(selectedGroupId, taskFilter !== undefined || draftTaskIds.length > 0);
  const draftTaskTokens = useMemo<readonly MessageTaskToken[]>(
    () =>
      draftTaskIds.flatMap((id) => {
        const task = indexedTasksById.get(id) ?? taskById?.get(id);
        return task ? [{ id, muted: task.status === "done" || task.status === "archived" }] : [];
      }),
    [draftTaskIds, indexedTasksById, taskById],
  );
  const visibleMentions = useMemo(
    () =>
      taskFilter !== undefined && taskIndexReady
        ? addComposerTaskMentionSuggestions(mentionSuggestions, taskFilter, taskIndex)
        : mentionSuggestions,
    [taskFilter, taskIndexReady, taskIndex, mentionSuggestions],
  );

  useEffect(() => {
    const observer = new MutationObserver(() => {
      setRootFontScale(readRootFontScale());
      setIsPreviewUiStyle(readIsPreviewUiStyle());
    });

    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style", "data-ui-style"],
    });
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (!selectedGroupId || groupSettings) return;
    void refreshSettings(selectedGroupId);
  }, [groupSettings, refreshSettings, selectedGroupId]);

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
  const thread = replyTarget?.crossGroup;
  const fixedReply = !!thread || !!replyTarget?.connectInstanceId;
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
  const slashSuggestions = useMemo(
    () => filterSlashCommands(slashCommands, composerText),
    [composerText, slashCommands],
  );
  const visibleSlashSuggestions = useMemo(
    () => getVisibleSlashCommandPage(slashSuggestions, slashVisibleCount),
    [slashSuggestions, slashVisibleCount],
  );
  const hasMoreSlashSuggestions = visibleSlashSuggestions.length < slashSuggestions.length;
  const loadMoreSlashCommands = useCallback(() => {
    setSlashVisibleCount((count) =>
      Math.min(count + SLASH_COMMAND_PAGE_SIZE, slashSuggestions.length),
    );
  }, [slashSuggestions.length]);
  const hasSuggestionChoices =
    (showSlashMenu && visibleSlashSuggestions.length > 0) ||
    (showMentionMenu && visibleMentions.length > 0);
  const liveGroupMentionTokens = useMemo(
    () =>
      pruneComposerGroupMentionTokens({ text: composerText, tokens: composerGroupMentionTokens }),
    [composerGroupMentionTokens, composerText],
  );
  const liveAgentMentionTokens = useMemo(
    () =>
      pruneComposerAgentMentionTokens({ text: composerText, tokens: composerAgentMentionTokens }),
    [composerAgentMentionTokens, composerText],
  );

  const consumedSuggestedUserMessageIds = useMemo(() => {
    void selectedGroupId;
    const ids = readConsumedSuggestedUserMessageIds();
    for (const eventId of sessionConsumedSuggestedUserMessageIds) {
      ids.add(eventId);
    }
    return ids;
  }, [selectedGroupId, sessionConsumedSuggestedUserMessageIds]);
  const suggestedUserMessage = useMemo(
    () =>
      latestSuggestedUserMessage(
        suggestionSourceMessages || recentMessages,
        consumedSuggestedUserMessageIds,
      ),
    [consumedSuggestedUserMessageIds, recentMessages, suggestionSourceMessages],
  );
  const canShowSuggestedUserMessageForTarget = composerTargetAllowsSuggestedUserMessage({
    selectedGroupId,
    destGroupId,
    composerGroupSettled,
  });
  const showSuggestedUserMessage = Boolean(
    suggestedUserMessage &&
    canShowSuggestedUserMessageForTarget &&
    !composerText.trim() &&
    composerFiles.length === 0 &&
    busy !== "send",
  );
  const suggestedUserMessageHelpId = showSuggestedUserMessage
    ? `suggested-user-message-${suggestedUserMessage?.eventId || "current"}`
    : undefined;
  const suggestedUserMessageHintLabel = t("suggestedUserMessageHint", {
    defaultValue: "Suggested next message. Press Tab to use it.",
  });
  const suggestedUserMessageUseLabel = t("suggestedUserMessageUse", {
    defaultValue: "Use suggestion",
  });
  const markSuggestedUserMessageConsumed = useCallback(() => {
    const eventId = String(suggestedUserMessage?.eventId || "").trim();
    if (!eventId) return;
    consumeSuggestedUserMessage(eventId);
    setSessionConsumedSuggestedUserMessageIds((current) => {
      if (current.has(eventId)) return current;
      const next = new Set(current);
      next.add(eventId);
      return next;
    });
  }, [setSessionConsumedSuggestedUserMessageIds, suggestedUserMessage?.eventId]);
  const acceptSuggestedUserMessage = useCallback(() => {
    const text = String(suggestedUserMessage?.text || "").trim();
    if (!showSuggestedUserMessage || !text) return;
    exitComposerHistory();
    markSuggestedUserMessageConsumed();
    setComposerText(text);
    requestAnimationFrame(() => {
      const textarea = composerRef.current;
      if (!textarea) return;
      textarea.focus();
      textarea.setSelectionRange(text.length, text.length);
    });
  }, [
    composerRef,
    exitComposerHistory,
    markSuggestedUserMessageConsumed,
    setComposerText,
    showSuggestedUserMessage,
    suggestedUserMessage?.text,
  ]);

  // Handle pasted files (clipboard items).
  const handlePaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    exitComposerHistory();
    const files = clipboardFiles(e.clipboardData);
    if (files.length === 0) return;
    if (!selectedGroupId) return;
    e.preventDefault();
    appendComposerFiles(files);
  };

  // Handle text changes.
  const applyInput = (
    value: string,
    selectionStart: number,
    selectionEnd: number,
    composing = false,
    inputType?: string,
  ) => {
    exitComposerHistory();
    // Rewriting the value mid-composition would break the IME; normalize once committed.
    const val = composing ? value : normalizeSlashCommandInput(value);
    if (showSuggestedUserMessage && val.trim()) {
      markSuggestedUserMessageConsumed();
    }
    const caret = updateText(val, selectionStart, selectionEnd, inputType);
    const slashModeActive =
      val === val.trimStart() &&
      normalizeSlashCommandInput(val).startsWith("/") &&
      !val.slice(1).includes(" ");
    // A user's `#<group>` token is a local-group agent delegation hint, not a
    // cross-group route: keep the destination pinned to the local group so the
    // message is never sent directly to the referenced group. The token itself
    // stays in the composer text as delegation context for the local agent.
    const hashRouting = resolveComposerHashRouting({
      text: val,
      selectedGroupId,
      groups: routeGroups,
    });
    if (hashRouting.destGroupId !== destGroupId) {
      setDestGroupId(hashRouting.destGroupId);
    }

    if (slashModeActive) {
      const nextSuggestions = filterSlashCommands(slashCommands, val);
      setShowSlashMenu(nextSuggestions.length > 0 || val === "/");
      setSlashVisibleCount(SLASH_COMMAND_PAGE_SIZE);
      setShowMentionMenu(false);
      setMentionActorScope("selected");
      setMentionTargetGroupId("");
      setMentionFilter("");
      clearActiveMention();
      return;
    }
    setShowSlashMenu(false);
    setSlashVisibleCount(SLASH_COMMAND_PAGE_SIZE);
    updateMenu(val, caret, Math.min(selectionEnd, val.length));
  };
  const handleChange = (e: React.ChangeEvent<HTMLTextAreaElement>) => {
    applyInput(
      e.target.value,
      e.target.selectionStart,
      e.target.selectionEnd,
      (e.nativeEvent as InputEvent).isComposing,
      (e.nativeEvent as InputEvent).inputType,
    );
  };

  // Handle keyboard shortcuts and mention navigation.
  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (hasSuggestionChoices && ["ArrowDown", "ArrowUp", "Tab", "Enter", "Escape"].includes(e.key))
      return;
    if (
      showSuggestedUserMessage &&
      e.key === "Tab" &&
      !e.shiftKey &&
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey
    ) {
      e.preventDefault();
      acceptSuggestedUserMessage();
      return;
    }
    if (showSuggestedUserMessage && e.key === "Escape") {
      e.preventDefault();
      markSuggestedUserMessageConsumed();
      return;
    }

    const hasModifier = e.shiftKey || e.ctrlKey || e.metaKey || e.altKey;
    let historySession = composerHistoryRef.current;
    if (historySession && historySession.groupId !== selectedGroupId) {
      exitComposerHistory();
      historySession = null;
    }

    if (historySession) {
      if (e.key === "Escape") {
        e.preventDefault();
        exitComposerHistory();
        return;
      }
      if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !hasModifier) {
        e.preventDefault();
        const move = moveComposerHistory(historySession, e.key === "ArrowUp" ? "older" : "newer");
        composerHistoryRef.current = move.session;
        applyComposerHistoryText(move.text);
        return;
      }
      if (!(["Shift", "Control", "Alt", "Meta"] as string[]).includes(e.key)) {
        exitComposerHistory();
      }
    }

    if (
      e.key === "ArrowUp" &&
      canStartComposerHistory({
        composerText,
        composerGroupSettled,
        selectedGroupId,
        busy,
        menuOpen: showSlashMenu || showMentionMenu,
        hasModifier,
      })
    ) {
      const entries = buildComposerHistoryEntries(suggestionSourceMessages || recentMessages);
      const session = startComposerHistory(entries, selectedGroupId, composerText);
      if (session) {
        e.preventDefault();
        composerHistoryRef.current = session;
        applyComposerHistoryText(getComposerHistoryText(session));
        return;
      }
    }

    if (e.key === "Enter" && (!showMentionMenu || visibleMentions.length === 0)) {
      if (showSlashMenu) return;
      if (isComposerSendKeystroke(e)) {
        e.preventDefault();
        if (canSend) onSendMessage();
      }
    } else if (e.key === "Escape") {
      setShowMentionMenu(false);
      clearActiveMention();
      setShowSlashMenu(false);
      onCancelReply();
    }
  };

  const selectSlashCommand = (selected: SlashCommandItem | undefined) => {
    if (!selected) return;
    setComposerText(`/${selected.name} `);
    setShowSlashMenu(false);
    requestAnimationFrame(() => composerRef.current?.focus());
  };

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

  const fileDisabledReason = (() => {
    if (!selectedGroupId) return t("selectGroupFirst");
    if (busy === "send") return t("busy");
    return t("attachFile");
  })();
  const sendShortcutLabel = "Enter";
  const sendButtonTitle = t("sendMessageWithShortcut", {
    shortcut: sendShortcutLabel,
    defaultValue: "Send message ({{shortcut}})",
  });
  const composerTextLayout = classNames(
    "whitespace-pre-wrap break-words",
    compactViewport ? "py-1.5" : "py-3",
    showSuggestedUserMessage ? "pl-11 pr-4" : compactViewport ? "px-3" : "px-4",
  );
  const compact = Boolean(
    compactMode &&
    selectedGroupId &&
    composerGroupSettled &&
    !keepExpanded &&
    expandedGroup !== selectedGroupId &&
    !composerFocused &&
    !composerText &&
    composerFiles.length === 0 &&
    !replyTarget &&
    !quotedPresentationRef &&
    !quotedVoiceDocumentRef &&
    !showSuggestedUserMessage &&
    !showMentionMenu &&
    !showSlashMenu &&
    !voiceBlocksCompact &&
    !busy &&
    // The compact row has no Send key, so a send in flight keeps its spinner and
    // the stop-upload key in view.
    !sendInFlight &&
    (!destGroupId || destGroupId === selectedGroupId),
  );
  const isDirectMemberChat = Boolean(directRecipientId);
  const directMemberDisplayName =
    directRecipientName ||
    (directRecipientId ? memberNames.get(directRecipientId) || directRecipientId : "");
  const nonInternalLocalActors = useMemo(
    () => actors.filter((a) => a.enabled !== false && !a.internal_kind),
    [actors],
  );
  const showTypingPlaceholder = Boolean(
    !isPreviewUiStyle &&
    !sharedChat &&
    !isDirectMemberChat &&
    !compactViewport &&
    selectedGroupId &&
    composerGroupSettled &&
    busy !== "send" &&
    composerText.length === 0 &&
    !showSuggestedUserMessage,
  );
  const sharedPlainTarget =
    plainChat &&
    !replyTarget &&
    unavailableRecipients.length === 0 &&
    (!destGroupId || destGroupId === selectedGroupId) &&
    liveGroupMentionTokens.length === 0 &&
    liveAgentMentionTokens.length === 0;
  const sharedDefaultRecipientId = String(sharedDefaultRecipient || "").trim();
  const sharedDefaultRecipientName =
    sharedPlainTarget && sharedDefaultRecipientId
      ? memberNames.get(sharedDefaultRecipientId) || sharedDefaultRecipientId
      : "";
  const composerPlaceholder =
    showSuggestedUserMessage || showTypingPlaceholder
      ? ""
      : isDirectMemberChat
        ? t("workView.directMemberPlaceholder", { name: directMemberDisplayName })
        : sharedChat
          ? sharedDefaultRecipientName
            ? t("sharedChat.placeholderDefault", { name: sharedDefaultRecipientName })
            : t(sharedPlainTarget ? "sharedChat.placeholder" : "messagePlaceholder")
          : compactViewport
            ? t("messagePlaceholder")
            : isPreviewUiStyle
              ? t("composerPromptTask")
              : t("messagePlaceholderDesktop");
  useLayoutEffect(() => {
    onCompactChange?.({ groupId: selectedGroupId, compact });
  }, [compact, onCompactChange, selectedGroupId]);
  // Recording keeps its stop key in view, and an open menu stays where it is being used.
  const held = voiceBlocksCompact || showSlashMenu || showMentionMenu;
  useLayoutEffect(() => {
    onHoldChange?.({ groupId: selectedGroupId, held });
  }, [held, onHoldChange, selectedGroupId]);
  const visibleUnavailableRecipients =
    selectedGroupActorsHydrating || recipientActorsBusy ? [] : unavailableRecipients;
  // Delivery to a member on a retired runtime is on hold; say so where the recipients are
  // chosen, with the way to switch. With no recipient chosen, the message goes to the Foreman.
  const retiredRecipients = useMemo(() => {
    if (fixedReply || (destGroupId && destGroupId !== selectedGroupId)) return [];
    if (directRecipientId) {
      return actors.filter(
        (actor) => actor.runtime_retired === true && actor.id === directRecipientId,
      );
    }
    const toForeman = (!sharedChat && toTokens.length === 0) || toTokens.includes("@foreman");
    return actors.filter(
      (actor) =>
        actor.runtime_retired === true &&
        (toTokens.includes(actor.id) ||
          toTokens.includes("@all") ||
          (actor.role === "foreman" ? toForeman : toTokens.includes("@peers"))),
    );
  }, [actors, destGroupId, directRecipientId, selectedGroupId, fixedReply, toTokens, sharedChat]);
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
  useComposerTextareaAutoResize({
    composerRef,
    value: composerText,
    minHeight: compact ? 44 : minComposerHeight,
    maxHeight: compact ? 44 : maxComposerHeight,
  });

  const focusSelectedRecipient = () => {
    requestAnimationFrame(() => {
      const row = footerRef.current?.querySelector<HTMLElement>("[data-composer-recipient-row]");
      (
        row?.querySelector<HTMLButtonElement>("[data-unavailable-recipient]") ||
        row?.querySelector<HTMLButtonElement>('button[aria-pressed="true"]') ||
        row?.querySelector<HTMLButtonElement>("button")
      )?.focus();
    });
  };

  const attachDisabled = !selectedGroupId || busy === "send";
  const isSingleActorDefaultRoute =
    !sharedChat &&
    nonInternalLocalActors.length <= 1 &&
    toTokens.length === 0 &&
    visibleUnavailableRecipients.length === 0;
  const workspaceBasename = useMemo(() => {
    const clean = String(pathRoot || "")
      .trim()
      .replace(/[\\/]+$/, "");
    if (!clean) return "";
    const parts = clean.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || clean;
  }, [pathRoot]);
  const primaryTargetActor = useMemo(() => {
    if (fixedReply || (destGroupId && destGroupId !== selectedGroupId)) return null;
    if (directRecipientId) {
      return actors.find((actor) => actor.id === directRecipientId) ?? null;
    }
    if (toTokens.length > 0) {
      if (toTokens.length !== 1) return null;
      const token = toTokens[0];
      if (!token.startsWith("@")) {
        return actors.find((actor) => actor.id === token) ?? null;
      }
      if (token === "@foreman") {
        return nonInternalLocalActors.find((actor) => actor.role === "foreman") ?? null;
      }
      if (token === "@all" && nonInternalLocalActors.length === 1) {
        return nonInternalLocalActors[0];
      }
      return null;
    }
    if (sharedChat) {
      return sharedDefaultRecipientId
        ? (actors.find((actor) => actor.id === sharedDefaultRecipientId) ?? null)
        : null;
    }
    if (nonInternalLocalActors.length === 1) return nonInternalLocalActors[0];
    return nonInternalLocalActors.find((actor) => actor.role === "foreman") ?? null;
  }, [
    actors,
    destGroupId,
    directRecipientId,
    fixedReply,
    nonInternalLocalActors,
    selectedGroupId,
    sharedChat,
    sharedDefaultRecipientId,
    toTokens,
  ]);
  const runtimePillInfo = useMemo(() => {
    if (!primaryTargetActor) return null;
    const rawRt = String(
      primaryTargetActor.effective_runtime || primaryTargetActor.runtime || "",
    ).trim();
    if (!rawRt) return null;
    const rawLabel =
      String(primaryTargetActor.model_label || "").trim() || RUNTIME_INFO[rawRt]?.label || rawRt;
    const runtimeLabel = rawLabel.replace(/\s+CLI$/i, "");
    const rawMode = String(
      primaryTargetActor.effective_runtime_mode ||
        primaryTargetActor.runtime_mode ||
        primaryTargetActor.runner_effective ||
        primaryTargetActor.runner ||
        "",
    )
      .trim()
      .toLowerCase();
    const modeLabel = primaryTargetActor.external_session_id
      ? "Native"
      : rawMode === "acp" || rawMode === "headless"
        ? "ACP"
        : rawMode === "pty"
          ? "PTY"
          : "";
    const actorTitle = memberNames.get(primaryTargetActor.id) || primaryTargetActor.id;
    return { actor: primaryTargetActor, runtimeLabel, modeLabel, actorTitle };
  }, [memberNames, primaryTargetActor]);
  const handleInsertMentionTrigger = () => {
    if (attachDisabled) return;
    const el = composerRef.current;
    if (!el) return;
    el.focus();
    const start = el.selectionStart ?? composerText.length;
    const end = el.selectionEnd ?? composerText.length;
    const before = composerText.slice(0, start);
    const after = composerText.slice(end);
    const prefix = before.length > 0 && !/\s$/.test(before) ? " @" : "@";
    const nextVal = `${before}${prefix}${after}`;
    const nextCaret = before.length + prefix.length;
    applyInput(nextVal, nextCaret, nextCaret);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(nextCaret, nextCaret);
    });
  };
  const composerToolButtonClassName = classNames(
    "touch-target-sm flex h-9 w-9 !min-h-9 !min-w-9 items-center justify-center rounded-full text-[var(--color-text-secondary)] transition-colors duration-150 disabled:cursor-not-allowed disabled:text-[var(--color-text-tertiary)] disabled:opacity-60",
    !attachDisabled
      ? isDark
        ? "hover:bg-white/10 hover:text-[var(--color-text-primary)]"
        : "hover:bg-black/5 hover:text-gray-800"
      : "",
  );
  return (
    <footer
      ref={footerRef}
      data-composer-compact={compact ? "true" : undefined}
      data-single-actor-group={isSingleActorDefaultRoute ? "true" : undefined}
      onPointerDownCapture={(event) => {
        if (
          compactMode &&
          event.target instanceof Element &&
          event.currentTarget.contains(event.target) &&
          event.target.closest("button, [data-composer-attach]")
        ) {
          // The compact chip leaves the DOM as soon as the row expands, before
          // a touch click fires. Restore focus after that row is rendered.
          if (compact && event.target.closest(".compact-composer-recipients")) {
            setExpandedGroup(selectedGroupId);
            focusSelectedRecipient();
          } else if (!compact) {
            // Keep an already expanded row open while focus moves from the
            // textarea to a recipient, attachment, or voice control.
            setExpandedGroup(selectedGroupId);
          }
        }
      }}
      onClickCapture={(event) => {
        // 紧凑态下点击原生 <label data-composer-attach> 不在此刻触发展开重排，
        // 避免 iOS Safari/WKWebView 吞掉系统文件选择器手势；选完文件后由 composerFiles>0 自然展开。
        if (
          compact &&
          event.target instanceof Element &&
          event.target.closest("button") &&
          !event.target.closest("[data-composer-attach]")
        ) {
          // Let the first tap reach the compact control before the layout moves.
          setExpandedGroup(selectedGroupId);
        }
      }}
      onBlurCapture={(event) => {
        const next = event.relatedTarget;
        if (
          next instanceof Element &&
          !event.currentTarget.contains(next) &&
          !next.closest('[role="dialog"], [role="menu"], [role="listbox"]')
        ) {
          afterTap(() => setExpandedGroup(""));
        }
      }}
      className={classNames(
        "relative z-40 flex-shrink-0 px-2 sm:px-4",
        // 手机软键盘弹起时不再保留底部 Home Indicator 安全区，避免键盘上方出现一大块死空白。
        compactMode && composerFocused
          ? "pt-1 pb-1.5"
          : compactMode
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
      {!compactMode ? (
        <ComposerResizeHandle {...composerResize} label={t("layout:resizeComposer")} />
      ) : null}
      <div
        data-composer-surface
        className={classNames(
          "@container/composer chat-reading-width rounded-2xl border border-[var(--glass-border)] bg-[var(--glass-panel-bg)] shadow-sm transition-[border-color,box-shadow] duration-150 focus-within:border-[var(--color-border-secondary)] motion-reduce:transition-none",
          compactMode ? "px-1 pt-0.5" : "px-1.5 pt-1",
        )}
      >
        <ComposerFailedSends groupId={selectedGroupId} isDark={isDark} />

        {replyTarget && (
          <ComposerReplyBar
            replyByDisplayName={replyByDisplayName}
            text={replyTarget.text}
            fixedReply={fixedReply}
            isDark={isDark}
            onCancelReply={onCancelReply}
          />
        )}

        {quotedPresentationRef && (
          <div className="mx-1 mb-0.5 flex items-center gap-1.5 border-b border-[var(--glass-border-subtle)]/70 px-2 py-1.5 text-xs text-[var(--color-text-secondary)]">
            <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
              {t("presentationQuotedViewLabel", { defaultValue: "Quoted view" })}
            </span>
            <span
              className="min-w-0 flex-1 truncate opacity-80"
              title={quotedPresentationRef.title || quotedPresentationRefLabel}
            >
              {quotedPresentationRefLabel}
            </span>
            <button
              className="rounded-full p-1 text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
              onClick={onClearQuotedPresentationRef}
              title={t("presentationRemoveQuotedView", { defaultValue: "Remove quoted view" })}
              aria-label={t("presentationRemoveQuotedView", { defaultValue: "Remove quoted view" })}
            >
              <CloseIcon size={13} />
            </button>
          </div>
        )}

        {quotedVoiceDocumentRef && (
          <div className="mx-1 mb-0.5 flex items-center gap-1.5 border-b border-[var(--glass-border-subtle)]/70 px-2 py-1.5 text-xs text-[var(--color-text-secondary)]">
            <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
              {t("voiceSecretaryQuotedDocumentLabel", { defaultValue: "Quoted document" })}
            </span>
            <span
              className="min-w-0 flex-1 truncate opacity-80"
              title={quotedVoiceDocumentRef.document_path}
            >
              {quotedVoiceDocumentRefLabel}
            </span>
            <button
              className="rounded-full p-1 text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
              onClick={onClearQuotedVoiceDocumentRef}
              title={t("voiceSecretaryRemoveQuotedDocument", {
                defaultValue: "Remove quoted document",
              })}
              aria-label={t("voiceSecretaryRemoveQuotedDocument", {
                defaultValue: "Remove quoted document",
              })}
            >
              <CloseIcon size={13} />
            </button>
          </div>
        )}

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
              allowChet={isWebAdmin === true && (!destGroupId || destGroupId === selectedGroupId)}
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
                  className="font-medium text-[var(--color-text-primary)] underline underline-offset-2"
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
                  onClick={() => {
                    setExpandedGroup(selectedGroupId);
                    focusSelectedRecipient();
                  }}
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
                onMention={selectMention}
                onCommand={selectSlashCommand}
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
                  )}
                  style={{
                    minHeight: compact
                      ? "44px"
                      : showTypingPlaceholder
                        ? `max(${hintMinHeight}px, ${expandedMinHeight})`
                        : expandedMinHeight,
                    maxHeight: compact ? "44px" : expandedMaxHeight,
                    fontSize: `${composerFontSize}px`,
                    lineHeight: `${composerLineHeight}px`,
                    border: "none",
                    outline: "none",
                    boxShadow: "none",
                    // A textarea draws its text from the top: the compact row centres its one
                    // line in the 44px beside the keys, whatever the text size.
                    ...(compact
                      ? { padding: `${Math.max(0, (44 - composerLineHeight) / 2)}px 6px` }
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
                      return;
                    }
                    // A fast filter can leave the popup with a single result
                    // before its keyboard highlight catches up.
                    if (
                      sharedChat &&
                      showMentionMenu &&
                      visibleMentions.length === 1 &&
                      visibleMentions[0].kind === "agent" &&
                      (event.key === "Enter" || event.key === "Tab") &&
                      !event.shiftKey &&
                      !event.ctrlKey &&
                      !event.metaKey &&
                      !event.altKey
                    ) {
                      event.preventDefault();
                      event.stopPropagation();
                      selectMention(visibleMentions[0]);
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
                    afterTap(() =>
                      setComposerFocused(document.activeElement === composerRef.current),
                    );
                    setTimeout(() => {
                      const field = composerRef.current;
                      if (field && field.ownerDocument.activeElement !== field)
                        setShowMentionMenu(false);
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
                      "touch-target-sm absolute left-3 top-3 z-10 flex h-6 w-6 items-center justify-center rounded-md transition-colors",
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
                    <ChatMentionMenu
                      items={visibleMentions}
                      status={connectMentionStatus}
                      onPickRecipient={sharedChat ? selectMention : undefined}
                    />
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
            {/* Row 3 — Action bar */}
            <div
              data-composer-action-bar
              className={classNames(
                "flex flex-wrap items-center gap-1.5 px-1.5 @max-[320px]/composer:gap-x-1 @max-[320px]/composer:px-1 @min-[480px]/composer:flex-nowrap @min-[480px]/composer:justify-between @min-[480px]/composer:gap-2 @min-[480px]/composer:px-2",
                compactViewport ? "pb-1.5 pt-0" : "pb-2 pt-1",
              )}
            >
              <div
                data-composer-action-group
                className="contents @min-[480px]/composer:flex @min-[480px]/composer:min-w-0 @min-[480px]/composer:flex-1 @min-[480px]/composer:items-center @min-[480px]/composer:gap-1.5"
              >
                <label
                  htmlFor={attachDisabled ? undefined : fileInputId}
                  role="button"
                  tabIndex={attachDisabled ? -1 : 0}
                  data-composer-attach
                  aria-disabled={attachDisabled || undefined}
                  aria-label={t("attachFile")}
                  title={fileDisabledReason}
                  className={classNames(
                    composerToolButtonClassName,
                    attachDisabled
                      ? "pointer-events-none cursor-not-allowed text-[var(--color-text-tertiary)] opacity-60"
                      : "cursor-pointer",
                  )}
                  onKeyDown={(event) => {
                    if (attachDisabled) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      fileInputRef.current?.click();
                    }
                  }}
                >
                  <AttachmentIcon
                    data-composer-attach-icon="classic"
                    size={18}
                    aria-hidden="true"
                  />
                  <PlusIcon
                    data-composer-attach-icon="preview"
                    size={17}
                    strokeWidth={1.85}
                    aria-hidden="true"
                  />
                </label>

                <button
                  type="button"
                  data-composer-at-trigger
                  disabled={attachDisabled}
                  onClick={handleInsertMentionTrigger}
                  aria-label={t("composerPromptActor")}
                  title={t("composerPromptActor")}
                  className={composerToolButtonClassName}
                >
                  <AtSignIcon size={15.5} strokeWidth={1.75} aria-hidden="true" />
                </button>

                {workspaceBasename ? (
                  <span
                    data-composer-workspace-chip
                    title={pathRoot}
                    className="hidden max-w-[11.5rem] min-w-0 shrink items-center gap-1.5 truncate rounded-lg bg-[var(--glass-tab-bg)] px-2.5 py-1 text-xs text-[var(--color-text-secondary)] @min-[580px]/composer:inline-flex"
                  >
                    <FolderIcon
                      size={13}
                      strokeWidth={1.65}
                      className="shrink-0 opacity-75"
                      aria-hidden="true"
                    />
                    <span className="truncate">{workspaceBasename}</span>
                  </span>
                ) : null}

                {runtimePillInfo ? (
                  <button
                    type="button"
                    data-composer-runtime-pill
                    disabled={!selectedGroupId || busy === "send"}
                    onClick={() => useModalStore.getState().openActorEditor(runtimePillInfo.actor)}
                    title={`${runtimePillInfo.actorTitle} · ${runtimePillInfo.runtimeLabel}${runtimePillInfo.modeLabel ? ` (${runtimePillInfo.modeLabel})` : ""}`}
                    aria-label={`${runtimePillInfo.actorTitle} · ${runtimePillInfo.runtimeLabel}`}
                    className="hidden h-7 max-w-[13.5rem] min-w-0 shrink items-center gap-1 rounded-full px-2.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50 @min-[480px]/composer:ml-auto @min-[480px]/composer:inline-flex"
                  >
                    <span
                      aria-hidden="true"
                      className="text-[11px] text-indigo-600 dark:text-indigo-400"
                    >
                      ✦
                    </span>
                    <span className="truncate">{runtimePillInfo.runtimeLabel}</span>
                    <ChevronDownIcon size={12} className="shrink-0 opacity-65" aria-hidden="true" />
                    {runtimePillInfo.modeLabel ? (
                      <>
                        <span aria-hidden="true" className="opacity-35">
                          ·
                        </span>
                        <span className="shrink-0 text-[11.5px] text-[var(--color-text-tertiary)]">
                          {runtimePillInfo.modeLabel}
                        </span>
                      </>
                    ) : null}
                  </button>
                ) : null}

                <div
                  data-composer-voice
                  className={classNames(
                    "min-w-0 shrink-0 @min-[480px]/composer:shrink",
                    !runtimePillInfo && "@min-[480px]/composer:ml-auto",
                  )}
                >
                  <LazyVoiceSecretaryComposerControl
                    isDark={isDark}
                    selectedGroupId={selectedGroupId}
                    busy={busy}
                    disabled={!selectedGroupId || busy === "send" || !composerGroupSettled}
                    variant="assistantRow"
                    statusPortalTarget={voiceStatusTarget}
                    captureMode={voiceCaptureMode}
                    onCaptureModeChange={setVoiceCaptureMode}
                    hasComposerText={Boolean(composerText.trim())}
                    composerContext={composerAssistantContext}
                    onQuoteDocument={onQuoteVoiceDocumentRef}
                    onPromptDraft={fillPromptDraftFromSpeech}
                    onFocusComposer={focusComposerAfterSpeech}
                    onCompactBlockChange={setVoiceBlocksCompact}
                  />
                </div>
              </div>

              <div className="ml-auto flex shrink-0 items-center @min-[480px]/composer:ml-0">
                <ComposerSendControl
                  onSend={onSendMessage}
                  busy={busy === "send" || sendInFlight}
                  onStopUploadWaiting={uploadInFlight ? onStopUploadWaiting : undefined}
                  canStopActiveTurn={canStopActiveTurn}
                  stoppingActiveTurn={stoppingActiveTurn}
                  onStopActiveTurn={onStopActiveTurn}
                  canSend={canSend}
                  title={sendButtonTitle}
                />
              </div>
            </div>
          </div>
        </div>
      </div>
    </footer>
  );
}
