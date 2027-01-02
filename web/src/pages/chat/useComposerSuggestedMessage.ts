import {
  useCallback,
  useMemo,
  useState,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";
import { useTranslation } from "react-i18next";
import type { LedgerEvent } from "../../types";
import {
  composerTargetAllowsSuggestedUserMessage,
  consumeSuggestedUserMessage,
  latestSuggestedUserMessage,
  readConsumedSuggestedUserMessageIds,
} from "../../utils/suggestedUserMessage";

export function useComposerSuggestedMessage(params: {
  selectedGroupId: string;
  destGroupId: string;
  composerGroupSettled: boolean;
  composerText: string;
  composerFilesCount: number;
  busy: string;
  recentMessages: LedgerEvent[];
  suggestionSourceMessages?: LedgerEvent[];
  composerRef: RefObject<HTMLTextAreaElement | null>;
  setComposerText: Dispatch<SetStateAction<string>>;
  onBeforeAccept: () => void;
}) {
  const {
    selectedGroupId,
    destGroupId,
    composerGroupSettled,
    composerText,
    composerFilesCount,
    busy,
    recentMessages,
    suggestionSourceMessages,
    composerRef,
    setComposerText,
    onBeforeAccept,
  } = params;
  const { t } = useTranslation("chat");
  const [sessionConsumedSuggestedUserMessageIds, setSessionConsumedSuggestedUserMessageIds] =
    useState<Set<string>>(() => new Set());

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
    composerFilesCount === 0 &&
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
  }, [suggestedUserMessage?.eventId]);

  const acceptSuggestedUserMessage = useCallback(() => {
    const text = String(suggestedUserMessage?.text || "").trim();
    if (!showSuggestedUserMessage || !text) return;
    onBeforeAccept();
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
    markSuggestedUserMessageConsumed,
    onBeforeAccept,
    setComposerText,
    showSuggestedUserMessage,
    suggestedUserMessage?.text,
  ]);

  return {
    suggestedUserMessage,
    showSuggestedUserMessage,
    suggestedUserMessageHelpId,
    suggestedUserMessageHintLabel,
    suggestedUserMessageUseLabel,
    markSuggestedUserMessageConsumed,
    acceptSuggestedUserMessage,
  };
}
