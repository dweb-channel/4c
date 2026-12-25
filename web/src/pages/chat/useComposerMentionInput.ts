import { useLayoutEffect, useRef, type Dispatch, type RefObject, type SetStateAction } from "react";
import {
  createComposerAgentMentionToken,
  createComposerGroupMentionToken,
  pruneComposerAgentMentionTokens,
  pruneComposerGroupMentionTokens,
  resolveControlledComposerMentionContext,
  type ComposerAgentMentionToken,
  type ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import {
  getComposerGroupMentionInsertToken,
  type ComposerMentionKind,
  type ComposerMentionSuggestion,
} from "./chatMentionSuggestions";
import {
  findComposerMentionAtCaret,
  getComposerTextEdit,
  rebaseComposerMentionTokens,
  retainComposerMentionSuffix,
  replaceComposerMention,
  type ComposerInputSelection,
} from "./composerMentionInput";

export type ComposerMentionStateSnapshot = {
  text: string;
  groupTokens: ComposerGroupMentionToken[];
  agentTokens: ComposerAgentMentionToken[];
};

type Options = {
  text: string;
  getState: () => ComposerMentionStateSnapshot;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  setText: Dispatch<SetStateAction<string>>;
  setGroupTokens: Dispatch<SetStateAction<ComposerGroupMentionToken[]>>;
  setAgentTokens?: Dispatch<SetStateAction<ComposerAgentMentionToken[]>>;
  setShowMenu: Dispatch<SetStateAction<boolean>>;
  setFilter: Dispatch<SetStateAction<string>>;
  setKind?: Dispatch<SetStateAction<ComposerMentionKind>>;
  setActorScope?: Dispatch<SetStateAction<"selected" | "destination">>;
  setTargetGroupId?: Dispatch<SetStateAction<string>>;
  setTriggerIndex?: Dispatch<SetStateAction<number | null>>;
  updateMenuPosition: (textToTrigger: string) => void;
  pickSharedRecipient?: (id: string) => void;
  triggers?: readonly ("@" | "#")[];
  atKind?: ComposerMentionKind;
  formatGroupToken?: (selected: ComposerMentionSuggestion) => string;
  maxUniqueGroups?: number;
  reservedGroupIds?: readonly string[];
  onGroupLimitReached?: () => void;
};

export function useComposerMentionInput({
  text,
  getState,
  composerRef,
  setText,
  setGroupTokens,
  setAgentTokens,
  setShowMenu,
  setFilter,
  setKind,
  setActorScope,
  setTargetGroupId,
  setTriggerIndex,
  updateMenuPosition,
  pickSharedRecipient,
  triggers,
  atKind,
  formatGroupToken,
  maxUniqueGroups,
  reservedGroupIds,
  onGroupLimitReached,
}: Options) {
  const selectionRef = useRef<ComposerInputSelection | null>(null);
  const pendingCaretRef = useRef<{ text: string; caret: number } | null>(null);
  const findOptions = triggers || atKind ? { triggers, atKind } : undefined;

  useLayoutEffect(() => {
    const pending = pendingCaretRef.current;
    const input = composerRef.current;
    if (!pending || !input) return;
    if (pending.text !== text) {
      pendingCaretRef.current = null;
      return;
    }
    input.focus();
    input.setSelectionRange(pending.caret, pending.caret);
    selectionRef.current = { text: pending.text, start: pending.caret, end: pending.caret };
    pendingCaretRef.current = null;
  }, [composerRef, text]);

  const rememberSelection = (input: HTMLTextAreaElement) => {
    selectionRef.current = {
      text: input.value,
      start: input.selectionStart,
      end: input.selectionEnd,
    };
  };

  const clearActiveMention = () => {
    setTriggerIndex?.(null);
  };

  const updateMenu = (value: string, caret: number, selectionEnd = caret) => {
    const trigger = findComposerMentionAtCaret(value, caret, selectionEnd, findOptions);
    setTriggerIndex?.(trigger?.start ?? null);
    if (!trigger) {
      setShowMenu(false);
      setActorScope?.("selected");
      setTargetGroupId?.("");
      setFilter("");
      return;
    }

    const context =
      trigger.kind === "agent"
        ? resolveControlledComposerMentionContext({
            text: value,
            atIndex: trigger.start,
            tokens: getState().groupTokens,
          })
        : { scope: "selected" as const, mentionTargetGroupId: "" };
    setKind?.(trigger.kind);
    setActorScope?.(context.scope);
    setTargetGroupId?.(context.mentionTargetGroupId);
    setFilter(trigger.filter);
    setShowMenu(true);
    requestAnimationFrame(() => updateMenuPosition(value.slice(0, trigger.start + 1)));
  };

  const updateText = (
    value: string,
    selectionStart: number,
    selectionEnd: number,
    inputType?: string,
  ) => {
    const current = getState();
    const caret = Math.min(selectionStart, value.length);
    let edit = getComposerTextEdit(current.text, value, selectionRef.current, caret);
    if (
      !edit &&
      (inputType === "historyUndo" || inputType === "historyRedo") &&
      selectionStart !== selectionEnd
    ) {
      // Undo can restore a selected replacement rather than a collapsed caret.
      // Use that range only when its unchanged prefix/suffix still match. The
      // normal rebase/prune below drops overlapping tokens; it never revives them.
      edit = getComposerTextEdit(
        current.text,
        value,
        { text: current.text, start: selectionStart, end: selectionEnd },
        selectionEnd,
      );
    }
    const trigger = findComposerMentionAtCaret(
      value,
      caret,
      Math.min(selectionEnd, value.length),
      findOptions,
    );
    const rebasedGroups = rebaseComposerMentionTokens(current.groupTokens, edit);
    const rebasedAgents = rebaseComposerMentionTokens(current.agentTokens, edit);
    const liveGroups = pruneComposerGroupMentionTokens({ text: value, tokens: rebasedGroups });
    const liveAgents = pruneComposerAgentMentionTokens({ text: value, tokens: rebasedAgents });
    setText(value);
    setGroupTokens(retainComposerMentionSuffix(value, rebasedGroups, liveGroups, trigger?.end));
    setAgentTokens?.(retainComposerMentionSuffix(value, rebasedAgents, liveAgents, trigger?.end));
    selectionRef.current = { text: value, start: caret, end: caret };
    return caret;
  };

  const selectMention = (selected: ComposerMentionSuggestion | undefined) => {
    if (!selected) return;
    const current = getState();
    const input = composerRef.current;
    const caret = input?.selectionStart ?? current.text.length;
    const trigger = findComposerMentionAtCaret(
      current.text,
      caret,
      input?.selectionEnd ?? caret,
      findOptions,
    );
    const expectedTrigger = selected.kind === "task" ? "group" : selected.kind;
    if (!trigger || trigger.kind !== expectedTrigger) {
      setShowMenu(false);
      clearActiveMention();
      return;
    }
    if (selected.kind === "agent" && pickSharedRecipient) {
      const context = resolveControlledComposerMentionContext({
        text: current.text,
        atIndex: trigger.start,
        tokens: current.groupTokens,
      });
      if (context.scope === "selected") {
        const nextText = current.text.slice(0, trigger.start) + current.text.slice(trigger.end);
        pendingCaretRef.current = { text: nextText, caret: trigger.start };
        updateText(nextText, trigger.start, trigger.start);
        pickSharedRecipient(selected.value);
        setShowMenu(false);
        clearActiveMention();
        input?.focus();
        return;
      }
    }
    if (selected.kind === "group" && maxUniqueGroups !== undefined) {
      const existingIds = new Set<string>([
        ...(reservedGroupIds || []),
        ...pruneComposerGroupMentionTokens({ text: current.text, tokens: current.groupTokens }).map(
          (token) => token.groupId,
        ),
      ]);
      if (!existingIds.has(selected.value) && existingIds.size >= maxUniqueGroups) {
        onGroupLimitReached?.();
        setShowMenu(false);
        clearActiveMention();
        input?.focus();
        return;
      }
    }
    const label = String(selected.label || selected.value || "").trim();
    const tokenText =
      selected.kind === "task"
        ? selected.value
        : selected.kind === "group"
          ? (formatGroupToken ?? getComposerGroupMentionInsertToken)(selected)
          : label.startsWith("@")
            ? label
            : `@${label}`;
    const next = replaceComposerMention(current.text, trigger, tokenText);
    let groups = pruneComposerGroupMentionTokens({
      text: next.text,
      tokens: rebaseComposerMentionTokens(current.groupTokens, next.edit),
    });
    let agents = pruneComposerAgentMentionTokens({
      text: next.text,
      tokens: rebaseComposerMentionTokens(current.agentTokens, next.edit),
    });
    if (selected.kind === "agent") {
      const context = resolveControlledComposerMentionContext({
        text: current.text,
        atIndex: trigger.start,
        tokens: current.groupTokens,
      });
      const token = createComposerAgentMentionToken({
        actorId: selected.value,
        token: tokenText,
        start: next.tokenStart,
        scope: context.scope,
      });
      if (token) agents = [...agents, token];
    } else if (selected.kind === "group") {
      const token = createComposerGroupMentionToken({
        groupId: selected.value,
        remote: selected.remote,
        token: tokenText,
        start: next.tokenStart,
      });
      if (token) groups = [...groups, token];
    }
    pendingCaretRef.current = { text: next.text, caret: next.caret };
    setText(next.text);
    setGroupTokens(groups);
    setAgentTokens?.(agents);
    setShowMenu(false);
    clearActiveMention();
    requestAnimationFrame(() => {
      const textarea = composerRef.current;
      if (!textarea || textarea.value !== next.text || pendingCaretRef.current?.text !== next.text)
        return;
      textarea.focus();
      textarea.setSelectionRange(next.caret, next.caret);
      rememberSelection(textarea);
      pendingCaretRef.current = null;
    });
  };

  return { clearActiveMention, rememberSelection, selectMention, updateMenu, updateText };
}
