import { useMemo, type MutableRefObject } from "react";
import type { ChatDisplayEvent } from "../../hooks/chat/chatInternalChatter";
import type { Actor, AgentState, LedgerEvent } from "../../types";
import type { MessageBubbleProps } from "../MessageBubble";
import {
  getReplyQuoteText,
  getStableMessageKey,
  isAdjacentReply,
  shouldSuppressDirectRoute,
} from "../virtualMessageListHelpers";
import type { ShowMoreUpdates, ToggleUpdate } from "../timelineUpdates/UpdateFold";
import { VirtualMessageRow } from "./VirtualMessageRow";
import { ChatterFallbackDigestCard } from "./ChatterFallbackDigestCard";
import {
  computeMessageTurnDurations,
  getMessageRowGrouping,
  shouldShowPreviewTimeDivider,
} from "./grouping";
import { formatMessageTimestamp } from "../../utils/time";
import type { VirtualMessageListProps } from "./types";

type MessageRowsProps = Pick<
  VirtualMessageListProps,
  | "actors"
  | "taskById"
  | "isDark"
  | "readOnly"
  | "groupId"
  | "directMemberId"
  | "groupLabelById"
  | "webModelDeliveryStatusByEventId"
  | "onReply"
  | "onShowRecipients"
  | "onViewContext"
  | "onCopyLink"
  | "onTogglePin"
  | "onRelay"
  | "onBranch"
  | "getBranchDisabledReason"
  | "onOpenSource"
  | "onOpenPresentationRef"
  | "onOpenTaskRef"
> & {
  messages: ChatDisplayEvent[];
  shouldVirtualize: boolean;
  virtualItems: { key: React.Key; index: number; start: number }[];
  totalVirtualSize: number;
  nonVirtualTopMargin: number;
  nonVirtualBottomInset: number;
  contentRef: MutableRefObject<HTMLDivElement | null>;
  messageTextById: ReadonlyMap<string, string>;
  actorById: Map<string, Actor>;
  agentStateById: Map<string, AgentState>;
  displayNameMap: Map<string, string>;
  sharedNames?: MessageBubbleProps["sharedNames"];
  effectiveHighlightEventId?: string;
  onOpenReplyTarget: (eventId: string) => void;
  onToggleUpdate: ToggleUpdate;
  onShowMoreUpdates?: ShowMoreUpdates;
  measureElement: (node: Element | null) => void;
};

export function MessageRows({
  messages,
  shouldVirtualize,
  virtualItems,
  totalVirtualSize,
  nonVirtualTopMargin,
  nonVirtualBottomInset,
  contentRef,
  messageTextById,
  actorById,
  actors,
  agentStateById,
  displayNameMap,
  sharedNames,
  taskById,
  isDark,
  readOnly,
  groupId,
  directMemberId = null,
  groupLabelById,
  webModelDeliveryStatusByEventId,
  effectiveHighlightEventId,
  onReply,
  onShowRecipients,
  onCopyLink,
  onTogglePin,
  onViewContext,
  onRelay,
  onBranch,
  getBranchDisabledReason,
  onOpenSource,
  onOpenPresentationRef,
  onOpenTaskRef,
  onOpenReplyTarget,
  onToggleUpdate,
  onShowMoreUpdates,
  measureElement,
}: MessageRowsProps) {
  const common = {
    actorById,
    actors,
    displayNameMap,
    sharedNames,
    taskById,
    isDark,
    readOnly,
    groupId,
    groupLabelById,
    onCopyLink,
    onTogglePin,
    onViewContext,
    onRelay,
    onBranch,
    getBranchDisabledReason,
    onOpenSource,
    onOpenPresentationRef,
    onOpenTaskRef,
    onOpenReplyTarget,
  };
  const deliveryStatus = (message: LedgerEvent) =>
    message.id ? webModelDeliveryStatusByEventId?.[String(message.id)] : undefined;
  const nonInternalActorCount = actors.filter((actor) => actor && !actor.internal_kind).length;
  const turnDurations = useMemo(() => computeMessageTurnDurations(messages), [messages]);

  const renderRow = (index: number, key: React.Key, start?: number) => {
    const message = messages[index];
    const previous = messages[index - 1];
    const grouping = getMessageRowGrouping(previous, message);
    return (
      <VirtualMessageRow
        {...common}
        {...grouping}
        key={key}
        index={index}
        start={start}
        message={message}
        timeDivider={
          shouldShowPreviewTimeDivider(previous, message) ? formatMessageTimestamp(message.ts) : ""
        }
        turnDuration={turnDurations[index] || undefined}
        resolvedReplyQuoteText={getReplyQuoteText(message, messageTextById)}
        suppressAdjacentReplyQuote={isAdjacentReply(previous, message)}
        suppressDirectRoute={shouldSuppressDirectRoute(
          message,
          nonInternalActorCount,
          directMemberId,
        )}
        agentState={agentStateById.get(String(message.by || "")) || null}
        webModelDeliveryStatus={deliveryStatus(message)}
        highlightEventId={effectiveHighlightEventId}
        onReply={onReply}
        onShowRecipients={onShowRecipients}
        onToggleUpdate={onToggleUpdate}
        onShowMoreUpdates={onShowMoreUpdates}
        measureElement={measureElement}
      />
    );
  };

  const fallbackDigest = (
    <ChatterFallbackDigestCard
      messages={messages}
      displayNameMap={sharedNames?.names ?? displayNameMap}
      groupId={groupId}
      groupLabelById={groupLabelById}
      taskById={taskById}
      onToggleUpdate={onToggleUpdate}
    />
  );

  if (shouldVirtualize) {
    return (
      <>
        <div
          ref={contentRef}
          className="chat-reading-width"
          data-message-column
          style={{
            height: `${totalVirtualSize}px`,
            width: "100%",
            position: "relative",
            contain: "layout paint",
            // Paint containment clips at the column edge; let rows paint into the gutter as a
            // short list does, for the ink bar of a message a jump lands on (lcd.css).
            overflowClipMargin: "0.5rem",
          }}
        >
          {virtualItems.map(({ index, key, start }) => renderRow(index, key, start))}
        </div>
        <div className="chat-reading-width empty:hidden">{fallbackDigest}</div>
      </>
    );
  }

  return (
    <div
      ref={contentRef}
      className="chat-reading-width"
      data-message-column
      style={{ marginTop: nonVirtualTopMargin }}
    >
      {messages.map((message, index) => renderRow(index, getStableMessageKey(message, index)))}
      {fallbackDigest}
      {nonVirtualBottomInset > 0 && (
        <div aria-hidden="true" style={{ height: nonVirtualBottomInset }} />
      )}
    </div>
  );
}
