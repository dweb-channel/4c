import { useContext, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import { ChevronRightIcon } from "../../components/Icons";
import { LazyMarkdownRenderer } from "../../components/LazyMarkdownRenderer";
import { MessageAttachments } from "../../components/messageBubble/MessageAttachments";
import type { PlacedAttachment } from "../../components/messageBubble/attachmentPreviewItems";
import { PendingReplySlot } from "../../components/messageBubble/PendingReplySlot";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { cancelReplyRequest } from "../../services/api/context";
import { useGroupStore } from "../../stores";
import type { ChatMessageData, LedgerEvent, MessageAttachment } from "../../types";
import { classNames } from "../../utils/classNames";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { extractCancelledReason } from "../../utils/ledgerEventHandlers";
import { formatTime } from "../../utils/time";
import { PendingSummaryContext } from "./context";
import { pendingReplyView } from "./model";
import {
  createPendingReplyStore,
  EMPTY_REPLY_ENTRY,
  PendingReplyStoreContext,
  replyKey,
  type PendingReplyStoreApi,
  type ReplyEntry,
} from "./store";

const EMPTY_STORE = createPendingReplyStore();

/** 将多行或含轻量 Markdown 标记的正文整理为单段摘要，用于未展开态的一眼扫读。 */
function summarizeReplyText(raw: string): string {
  const cleaned = raw
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/^\s{0,3}#{1,6}\s+/gm, "")
    .replace(/^\s*[-*+]\s+/gm, "")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  return cleaned;
}

/** 正文是否需要展开后以完整 Markdown 呈现（短单行问题不重复渲染，避免视觉冗余）。 */
function needsExpandedBody(raw: string, summary: string): boolean {
  if (!raw) return false;
  if (raw.length > 110) return true;
  if (raw.includes("\n")) return true;
  if (raw !== summary) return true;
  return false;
}

function hasActiveReplyState(entry: ReplyEntry): boolean {
  if (entry.closed || entry.resolvedElsewhere) return false;
  return Boolean(
    entry.attempt ||
    entry.draft.selection?.kind === "option" ||
    /\P{White_Space}/u.test(entry.draft.text) ||
    /\P{White_Space}/u.test(entry.draft.note ?? "") ||
    entry.draft.files?.length,
  );
}

function useEntryState(store: PendingReplyStoreApi | null, key: string): ReplyEntry {
  return useStore(store ?? EMPTY_STORE, (state) =>
    store ? (state.entries[key] ?? EMPTY_REPLY_ENTRY) : EMPTY_REPLY_ENTRY,
  );
}

function extractAttachments(data: ChatMessageData | undefined): PlacedAttachment[] {
  const list = Array.isArray(data?.attachments) ? (data.attachments as MessageAttachment[]) : [];
  return list
    .map((item, sourceIndex) => ({ ...item, sourceIndex }))
    .filter((item) => Boolean(item.path || item.local_preview_url));
}

/**
 * 统一「待你答复」细线流中的待回复项：
 * 默认收起为极简两行（主摘要 + 工作组·成员·时间 + 右侧「回复」），
 * 点击「回复」或行主体平滑展开行内极简选项/输入框，有未发草稿时自动保持展开。
 */
export function PendingReplyInboxRow({
  groupId,
  groupTitle,
  event,
  isDark,
  readOnly,
  onOpenGroup,
  onOpenMessage,
  onDismissed,
}: {
  groupId: string;
  groupTitle: string;
  event: LedgerEvent;
  isDark: boolean;
  readOnly: boolean;
  onOpenGroup: (groupId: string) => void;
  onOpenMessage: (groupId: string, eventId: string) => void;
  onDismissed?: () => void;
}) {
  const { t, i18n } = useTranslation(["layout", "chat"]);
  const store = useContext(PendingReplyStoreContext);
  const summary = useContext(PendingSummaryContext);
  const eventId = String(event.id || "").trim();
  const key = replyKey(groupId, eventId);
  const entry = useEntryState(store, key);
  const hasDraft = hasActiveReplyState(entry);

  const [manualExpanded, setManualExpanded] = useState(false);
  const [dismissing, setDismissing] = useState(false);
  const [localWithdrawn, setLocalWithdrawn] = useState(false);
  const [dismissError, setDismissError] = useState("");
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const isWithdrawn = localWithdrawn || entry.closed === "withdrawn";
  const isClosed = isWithdrawn || entry.closed === "answered";
  const expanded = !isWithdrawn && (manualExpanded || hasDraft);
  const disclosureRef = useRef<HTMLDivElement>(null);

  const data = event.data as ChatMessageData | undefined;
  const rawText = String(data?.text || "").trim();
  const view = useMemo(() => pendingReplyView(event), [event]);
  const summaryText = useMemo(() => {
    const prompt = view?.question?.prompt?.trim();
    if (prompt) return summarizeReplyText(prompt);
    const summarized = summarizeReplyText(rawText);
    if (summarized) return summarized;
    return t("needsYou.replyDefaultSummary");
  }, [rawText, t, view?.question?.prompt]);
  const expandedBodyText = useMemo(() => {
    const prompt = view?.question?.prompt?.trim();
    const context = view?.question?.context?.trim();
    if (prompt) {
      if (context && context !== prompt) return context;
      if (rawText && rawText !== prompt) return rawText;
      return "";
    }
    return needsExpandedBody(rawText, summaryText) ? rawText : "";
  }, [rawText, summaryText, view?.question?.context, view?.question?.prompt]);
  const attachments = useMemo(() => extractAttachments(data), [data]);
  const senderName = String(data?.sender_title || event.by || "").trim();
  const timeText = formatTime(event.ts, i18n.language);
  const canReplyInline = !readOnly && !isClosed && Boolean(store) && Boolean(view);
  const canDismissInline =
    !readOnly &&
    Boolean(eventId) &&
    !isClosed &&
    !entry.attempt &&
    !entry.closingToken &&
    (!view || (view.state !== "answered" && view.state !== "withdrawn"));

  // 点击展开时温和聚焦行内输入框或首个选项，方便直接键入。
  useEffect(() => {
    if (!manualExpanded || isWithdrawn) return;
    const frame = requestAnimationFrame(() => {
      const container = disclosureRef.current;
      if (!container) return;
      const focusable = container.querySelector<HTMLElement>(
        'textarea:not([disabled]), input[type="radio"]:not([disabled])',
      );
      focusable?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [isWithdrawn, manualExpanded]);

  const toggleExpand = () => {
    if (dismissing || isWithdrawn) return;
    if (!canReplyInline) {
      if (eventId) onOpenMessage(groupId, eventId);
      return;
    }
    setManualExpanded((prev) => !prev);
  };

  const handleDismiss = async () => {
    if (!canDismissInline || dismissing) return;
    setDismissing(true);
    setDismissError("");
    const response = await cancelReplyRequest(groupId, eventId).catch(() => null);
    if (!mountedRef.current) return;
    setDismissing(false);
    if (response?.ok) {
      const cancelReason = extractCancelledReason(
        (response.result as { event?: unknown } | undefined)?.event,
      );
      useGroupStore
        .getState()
        .updateObligationStatus(
          eventId,
          cancelReason ? { cancelled: true, cancelReason } : { cancelled: true },
          groupId,
        );
      store?.getState().withdraw(key);
      setLocalWithdrawn(true);
      setManualExpanded(false);
      summary?.refresh();
      onDismissed?.();
      return;
    }
    setDismissError(
      formatDaemonError(
        response && !response.ok ? response.error : undefined,
        t("chat:pendingReply.dismissFailed"),
      ),
    );
  };

  return (
    <li
      tabIndex={-1}
      data-pending-inbox-card={eventId}
      data-pending-inbox-group-item={groupId}
      data-needs-you-kind="waiting_reply"
      data-inbox-expanded={expanded ? "true" : "false"}
      className={classNames(
        "outline-none transition-colors",
        expanded ? "bg-[var(--glass-tab-bg)]/30" : "hover:bg-[var(--glass-tab-bg)]/40",
      )}
    >
      <div className="px-2 py-3 sm:px-3">
        <div className="flex items-start gap-3">
          <span
            aria-hidden="true"
            className="mt-[7px] h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-accent-primary)]"
          />
          <div className="min-w-0 flex-1">
            <button
              type="button"
              onClick={toggleExpand}
              aria-expanded={canReplyInline ? expanded : undefined}
              className="block w-full text-left text-[14px] font-medium leading-snug text-[var(--color-text-primary)] break-words line-clamp-2"
            >
              {summaryText}
            </button>
            <div className="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
              <button
                type="button"
                onClick={() => onOpenGroup(groupId)}
                className="max-w-[180px] truncate text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] hover:underline"
              >
                {groupTitle}
              </button>
              {senderName ? (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="max-w-[140px] truncate">{senderName}</span>
                </>
              ) : null}
              {timeText ? (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="shrink-0 tabular-nums">{timeText}</span>
                </>
              ) : null}
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5 self-start pt-0.5">
            {isWithdrawn ? (
              <span
                role="status"
                data-needs-you-withdrawn={eventId}
                className="text-xs text-[var(--color-text-tertiary)]"
              >
                {t("chat:pendingReply.withdrawn")}
              </span>
            ) : (
              <>
                {canDismissInline && !expanded ? (
                  <button
                    type="button"
                    disabled={dismissing}
                    title={t("chat:pendingReply.dismissHint")}
                    data-needs-you-dismiss={eventId}
                    onClick={() => void handleDismiss()}
                    className="h-7 rounded-md px-2 text-xs text-[var(--color-text-tertiary)] transition-colors hover:bg-rose-500/[0.08] hover:text-rose-600 disabled:opacity-50 dark:hover:text-rose-400"
                  >
                    {t(dismissing ? "chat:pendingReply.dismissing" : "chat:pendingReply.dismiss")}
                  </button>
                ) : null}
                {canReplyInline ? (
                  <button
                    type="button"
                    disabled={dismissing}
                    aria-expanded={expanded}
                    data-needs-you-reply-toggle={eventId}
                    onClick={() => setManualExpanded((prev) => !prev)}
                    className={classNames(
                      "h-7 rounded-md px-2.5 text-xs font-medium transition-colors disabled:opacity-50",
                      expanded
                        ? "text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
                        : "border border-[var(--glass-border-subtle)] bg-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]",
                    )}
                  >
                    {expanded ? t("needsYou.collapse") : t("needsYou.reply")}
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={dismissing}
                    aria-label={t("needsYou.viewInChat")}
                    onClick={() => {
                      if (eventId) onOpenMessage(groupId, eventId);
                    }}
                    className="inline-flex h-7 w-7 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
                  >
                    <ChevronRightIcon size={14} />
                  </button>
                )}
              </>
            )}
          </div>
        </div>

        {dismissError ? (
          <p
            role="alert"
            data-needs-you-dismiss-error={eventId}
            className="mt-1.5 pl-[18px] text-xs text-[var(--destructive)]"
          >
            {dismissError}
          </p>
        ) : null}

        <SmoothDisclosure open={expanded}>
          <div ref={disclosureRef} className="mt-3 pl-[18px]">
            {expandedBodyText ? (
              <div className="mb-3 min-w-0 text-[13.5px] leading-relaxed text-[var(--color-text-secondary)]">
                <LazyMarkdownRenderer content={expandedBodyText} isDark={isDark} />
              </div>
            ) : null}

            {attachments.length > 0 ? (
              <div className="mb-3">
                <MessageAttachments
                  compact
                  attachments={attachments}
                  blobGroupId={String(event.group_id || "").trim() || groupId}
                  panelGroupId={groupId}
                  sender={senderName}
                  sentAt={event.ts}
                  isUserMessage={false}
                  isDark={isDark}
                  attachmentKeyPrefix={eventId}
                  sourceEventId={eventId}
                  downloadTitle={(name) => t("chat:download", { name })}
                />
              </div>
            ) : null}

            <PendingReplySlot compact groupId={groupId} event={event} readOnly={readOnly} />

            <div className="mt-2 flex items-center justify-end">
              <button
                type="button"
                data-needs-you-open-chat={eventId}
                onClick={() => {
                  if (eventId) onOpenMessage(groupId, eventId);
                }}
                className="text-xs text-[var(--color-text-tertiary)] underline-offset-2 transition-colors hover:text-[var(--color-text-primary)] hover:underline"
              >
                {t("needsYou.viewInChat")}
              </button>
            </div>
          </div>
        </SmoothDisclosure>
      </div>
    </li>
  );
}
