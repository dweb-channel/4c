import {
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ClipboardEvent,
  type ChangeEvent,
  type Dispatch,
  type KeyboardEvent,
  type MutableRefObject,
  type RefObject,
  type SetStateAction,
} from "react";
import type { GroupMeta, LedgerEvent, Task } from "../../types";
import {
  filterSlashCommands,
  getVisibleSlashCommandPage,
  normalizeSlashCommandInput,
  type SlashCommandItem,
} from "../../utils/slashCommands";
import { clipboardFiles } from "../../utils/clipboardFiles";
import {
  extractMessageTaskCandidateIds,
  type MessageTaskToken,
} from "../../utils/mentionHighlight";
import { isComposerSendKeystroke } from "../../stores/composerSendKey";
import { useComposerStore } from "../../stores/useComposerStore";
import {
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
  type ComposerAgentMentionToken,
  type ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import { useGroupTaskIndex } from "../../hooks/chat/useGroupTaskIndex";
import {
  addComposerTaskMentionSuggestions,
  isComposerTaskMentionFilter,
  resolveComposerHashRouting,
  type ComposerMentionKind,
  type ComposerMentionSuggestion,
} from "./chatMentionSuggestions";
import {
  buildComposerHistoryEntries,
  canStartComposerHistory,
  getComposerHistoryText,
  moveComposerHistory,
  startComposerHistory,
  type ComposerHistorySession,
} from "./chatComposerHistory";
import { getMentionMenuLeft, getMentionTriggerX } from "./mentionMenuPosition";
import { useComposerMentionInput } from "./useComposerMentionInput";
import {
  EMPTY_SLASH_SUGGESTIONS,
  EMPTY_TASK_IDS,
  MENTION_MENU_DESKTOP_WIDTH,
  SLASH_COMMAND_PAGE_SIZE,
} from "./chatComposerHelpers";

export function useComposerInputHandlers(params: {
  selectedGroupId: string;
  destGroupId: string;
  setDestGroupId: (groupId: string) => void;
  composerGroupSettled: boolean;
  routeGroups: GroupMeta[];
  busy: string;
  isSmallScreen: boolean;
  canSyncMentionRecipient: boolean;
  canSend: boolean;
  composerText: string;
  setComposerText: Dispatch<SetStateAction<string>>;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  composerHistoryRef: MutableRefObject<ComposerHistorySession | null>;
  exitComposerHistory: () => void;
  recentMessages: LedgerEvent[];
  suggestionSourceMessages?: LedgerEvent[];
  appendComposerFiles: (files: File[]) => void;
  onSendMessage: () => void;
  onCancelReply: () => void;
  showMentionMenu: boolean;
  setShowMentionMenu: Dispatch<SetStateAction<boolean>>;
  mentionSuggestions: ComposerMentionSuggestion[];
  taskMentionFilter?: string;
  taskById?: ReadonlyMap<string, Task>;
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
  showSuggestedUserMessage: boolean;
  markSuggestedUserMessageConsumed: () => void;
  acceptSuggestedUserMessage: () => void;
}) {
  const {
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
    showSuggestedUserMessage,
    markSuggestedUserMessageConsumed,
    acceptSuggestedUserMessage,
  } = params;

  const [mentionComposing, setMentionComposing] = useState(false);
  const [showSlashMenu, setShowSlashMenu] = useState(false);
  const [slashVisibleCount, setSlashVisibleCount] = useState(SLASH_COMMAND_PAGE_SIZE);
  const [mentionMenuLeft, setMentionMenuLeft] = useState(8);
  const [composerScrollTop, setComposerScrollTop] = useState(0);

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
  }, [composerHistoryRef, composerText, exitComposerHistory, selectedGroupId]);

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
      addressSelectedAgents: canSyncMentionRecipient,
    });

  const taskFilter =
    showMentionMenu &&
    composerGroupSettled &&
    !mentionComposing &&
    isComposerTaskMentionFilter(taskMentionFilter)
      ? taskMentionFilter
      : undefined;

  const draftTaskIds = useMemo(() => {
    if (!composerGroupSettled || (!composerText.includes("T") && !composerText.includes("t"))) {
      return EMPTY_TASK_IDS;
    }
    const ids = extractMessageTaskCandidateIds(composerText);
    return ids.length > 0 ? ids : EMPTY_TASK_IDS;
  }, [composerGroupSettled, composerText]);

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

  const slashSuggestions = useMemo(() => {
    if (!showSlashMenu && !composerText.trimStart().startsWith("/")) return EMPTY_SLASH_SUGGESTIONS;
    const filtered = filterSlashCommands(slashCommands, composerText);
    return filtered.length > 0 ? filtered : EMPTY_SLASH_SUGGESTIONS;
  }, [composerText, showSlashMenu, slashCommands]);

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
      composerGroupMentionTokens.length === 0
        ? composerGroupMentionTokens
        : pruneComposerGroupMentionTokens({
            text: composerText,
            tokens: composerGroupMentionTokens,
          }),
    [composerGroupMentionTokens, composerText],
  );

  const liveAgentMentionTokens = useMemo(
    () =>
      composerAgentMentionTokens.length === 0
        ? composerAgentMentionTokens
        : pruneComposerAgentMentionTokens({
            text: composerText,
            tokens: composerAgentMentionTokens,
          }),
    [composerAgentMentionTokens, composerText],
  );

  // Handle pasted files (clipboard items).
  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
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

  const handleChange = (e: ChangeEvent<HTMLTextAreaElement>) => {
    applyInput(
      e.target.value,
      e.target.selectionStart,
      e.target.selectionEnd,
      (e.nativeEvent as InputEvent).isComposing,
      (e.nativeEvent as InputEvent).inputType,
    );
  };

  // Handle keyboard shortcuts and mention navigation.
  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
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

  return {
    showSlashMenu,
    setShowSlashMenu,
    composerScrollTop,
    setComposerScrollTop,
    setMentionComposing,
    suggestionAnchor,
    clearActiveMention,
    rememberSelection,
    selectMention,
    updateMenu,
    draftTaskTokens,
    visibleMentions,
    slashSuggestions,
    visibleSlashSuggestions,
    hasMoreSlashSuggestions,
    loadMoreSlashCommands,
    hasSuggestionChoices,
    liveGroupMentionTokens,
    liveAgentMentionTokens,
    handlePaste,
    handleChange,
    handleKeyDown,
    selectSlashCommand,
  };
}
