import { useEffect, useState, type ComponentProps, type ReactNode } from "react";
import { Check, Copy } from "lucide-react";
import { useTranslation } from "react-i18next";

import {
  ChevronDownIcon,
  FileIcon,
  ImageIcon,
  MessageSquareQuoteIcon,
  VoiceWaveformIcon,
} from "../../components/Icons";
import { LazyMarkdownRenderer } from "../../components/LazyMarkdownRenderer";
import { StreamingMarkdownBody } from "../../components/messageBubble/StreamingMarkdownBody";
import { Button } from "../../components/ui/button";
import type { ChetTextRequest } from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { classNames } from "../../utils/classNames";
import { copyTextToClipboard } from "../../utils/copy";
import { formatFullTime, formatMessageTimestamp } from "../../utils/time";
import { ChetGroupMessageText } from "./ChetGroupMessageText";
import { ChetHead } from "./ChetHead";
import { useChetName } from "./chetScope";
import { chetRefusalText, formatAttachmentSize, formatImPlatformLabel } from "./chetText";
import type { ChetRequestItem, ChetRequestState, ChetTranscriptItem } from "./chetTimeline";
import { ChetRequestAttachments, ChetRequestGroupChips } from "./ChetUserAttachments";
import type { ChetSendProblem } from "./useChetConversation";

/** What a request entry can do; each acts on that request alone. */
export type ChetRequestActions = {
  problems: ReadonlyMap<string, ChetSendProblem>;
  storageAvailable: boolean;
  /** Another unknown send exists, so a new one must wait. */
  sendAgainDisabled: boolean;
  resentIds: ReadonlySet<string>;
  onSendAgain(sourceId: string, request: ChetTextRequest): void;
  onRetry(id: string): void;
  onPutBack(id: string): void;
  onDismiss(id: string): void;
  onReviewRecovery(owners: ProcessRecoveryOwner[]): void;
};

/** Opens a Group message in its Group. */
export type OpenGroupMessage = (groupId: string, eventId: string) => void;

type DotState = "active" | "neutral" | "attention" | "failed" | "inactive";

const RHYTHM_BAR_HEIGHTS = [5, 9, 12, 8, 10, 5];

const STATE_DOT: Record<ChetRequestState, DotState> = {
  sending: "active",
  send_unknown: "attention",
  send_conflict: "failed",
  preparing: "active",
  queued: "active",
  working: "active",
  checking: "inactive",
  waiting: "active",
  completed: "neutral",
  failed: "failed",
  cancelled: "inactive",
  too_large: "attention",
  ended: "inactive",
  not_started: "attention",
  received_unconfirmed: "attention",
  unconfirmed: "attention",
};

const DOT_CLASS: Record<DotState, string> = {
  active: "bg-emerald-400",
  neutral: "bg-[var(--color-text-secondary)]",
  attention: "bg-amber-500",
  failed: "bg-rose-500",
  inactive: "bg-[var(--color-text-tertiary)]",
};

function isLiveRhythmState(state: ChetRequestState): boolean {
  return (
    state === "queued" ||
    state === "sending" ||
    state === "preparing" ||
    state === "working" ||
    state === "waiting"
  );
}

function formatLiveElapsed(createdAt: string, nowMs: number): string {
  const startMs = Date.parse(String(createdAt || ""));
  if (!Number.isFinite(startMs)) return "";
  const elapsedSec = Math.max(0, Math.floor((nowMs - startMs) / 1000));
  if (elapsedSec < 60) return `${elapsedSec}s`;
  const mins = Math.floor(elapsedSec / 60);
  const secs = elapsedSec % 60;
  return `${mins}m ${secs}s`;
}

export function Time({ value }: { value: string }) {
  if (!value) return null;
  return (
    <time dateTime={value} title={formatFullTime(value)} className="lcd-row-time tabular-nums">
      {formatMessageTimestamp(value)}
    </time>
  );
}

/** Chet 20px 圆底像素头像，与工作组 ActorAvatar (.lcd-tile h-5 w-5) 保持完全同几何。 */
function ChetAvatarTile({ working = false }: { working?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className="lcd-tile inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[var(--glass-tab-bg)] ring-1 ring-black/[0.06] dark:ring-white/[0.08]"
    >
      <ChetHead size={16} working={working} className="h-3.5 w-3.5" />
    </span>
  );
}

function CopyTextButton({ text }: { text: string }) {
  const { t } = useTranslation("common");
  const [copied, setCopied] = useState(false);
  if (!text.trim()) return null;
  return (
    <button
      type="button"
      aria-label={copied ? t("copied", { defaultValue: "Copied" }) : t("copy")}
      title={copied ? t("copied", { defaultValue: "Copied" }) : t("copy")}
      onClick={async () => {
        if (await copyTextToClipboard(text)) {
          setCopied(true);
          window.setTimeout(() => setCopied(false), 1600);
        }
      }}
      className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-tertiary)] opacity-0 transition-opacity hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:opacity-100 group-hover:opacity-100 pointer-coarse:opacity-70"
    >
      {copied ? (
        <Check className="h-3.5 w-3.5 text-emerald-500" strokeWidth={2} />
      ) : (
        <Copy className="h-3.5 w-3.5" strokeWidth={1.75} />
      )}
    </button>
  );
}

/** 1:1 对齐工作组 MessageBubble 右侧用户胶囊气泡：外置紧凑元数据行 + 圆润胶囊正文。 */
export function UserBlock({
  meta,
  text,
  note,
  children,
}: {
  meta: ReactNode;
  text: string;
  note?: string;
  children?: ReactNode;
}) {
  return (
    <div
      className="message-row lcd-row group"
      data-lcd-row
      data-lcd-user="true"
      data-chet-side="to-chet"
    >
      <div className="lcd-row-head">{meta}</div>
      <div className="lcd-row-body">
        <div className="lcd-row-content">
          {text ? (
            <div className="whitespace-pre-wrap break-words text-[0.875rem] leading-[1.65] text-[var(--color-text-primary)]">
              {text}
            </div>
          ) : null}
          {children}
          {note ? (
            <p className="mt-1.5 text-[11px] text-amber-700 dark:text-amber-300">{note}</p>
          ) : null}
        </div>
      </div>
    </div>
  );
}

/**
 * 1:1 对齐工作组 .lcd-row 回复行：左侧 20px ChetHead 头像 + 名称 + 时间戳，
 * 正文统一 2rem 左缩进与去框文档阅读宽度。
 */
export function ChetBlock({
  meta,
  copyText,
  resultIds,
  children,
}: {
  meta: ReactNode;
  copyText?: string;
  resultIds?: string[];
  children: ReactNode;
}) {
  const viewable = resultIds?.length ? resultIds : null;
  return (
    <div
      className="message-row lcd-row group"
      data-lcd-row
      data-chet-side="from-chet"
      data-chet-answer
      data-chet-viewable={viewable ? "true" : undefined}
      data-chet-result-ids={viewable ? viewable.join(" ") : undefined}
    >
      <div className="lcd-row-head">
        <span className="lcd-row-who">
          <ChetAvatarTile />
          {meta}
        </span>
        {copyText ? <CopyTextButton text={copyText} /> : null}
      </div>
      <div className="lcd-row-body">
        <div className="lcd-row-content">{children}</div>
      </div>
    </div>
  );
}

/** 语音口述字幕：沿用 2rem 正文缩进列，视觉上比正式回复更轻柔。 */
export function SpokenBlock({ meta, children }: { meta: ReactNode; children: ReactNode }) {
  return (
    <div
      className="message-row lcd-row group"
      data-lcd-row
      data-chet-side="from-chet"
      data-chet-spoken
    >
      <div className="lcd-row-head">
        <span className="lcd-row-who">
          <ChetAvatarTile />
          {meta}
        </span>
      </div>
      <div className="lcd-row-body">
        <div className="lcd-row-content text-sm leading-6 text-[var(--color-text-muted)]">
          {children}
        </div>
      </div>
    </div>
  );
}

function ActionButton({ children, ...props }: ComponentProps<typeof Button>) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="sm"
      data-lcd-key
      className="!min-h-7 !px-2"
      {...props}
    >
      {children}
    </Button>
  );
}

function Chevron({ expanded }: { expanded: boolean }) {
  return (
    <ChevronDownIcon
      size={12}
      aria-hidden="true"
      className={classNames("flex-none self-center", !expanded && "-rotate-90")}
    />
  );
}

/** Marks what came from a call in place of a word; the tooltip names or explains it. */
export function VoiceMark({ label, hint = label }: { label: string; hint?: string }) {
  return (
    <span role="img" aria-label={label} title={hint} className="inline-flex flex-none self-center">
      <VoiceWaveformIcon size={12} aria-hidden="true" />
    </span>
  );
}

/** Inline in a meta line, so it adds no height. */
function MetaLink({ children, ...props }: ComponentProps<"button">) {
  return (
    <button
      type="button"
      className="rounded-sm underline-offset-2 hover:text-[var(--color-text-secondary)] hover:underline focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
      {...props}
    >
      {children}
    </button>
  );
}

function GroupMessageBlock({ item, onOpen }: { item: ChetRequestItem; onOpen?: OpenGroupMessage }) {
  const { t } = useTranslation("modals");
  if (!item.group) return null;
  const { input, message } = item.group;
  const shown = message?.status === "available" ? message : null;
  const sender =
    input.sender.kind === "user" ? t("chet.you") : shown?.sender_title || input.sender.actor_id;
  const notes = shown
    ? [
        shown.copy ? t("chet.groupMessageCopy") : "",
        shown.truncated ? t("chet.groupMessageTruncated") : "",
        shown.has_attachments ? t("chet.groupMessageAttachments") : "",
      ].filter(Boolean)
    : [];
  return (
    <div
      className="message-row lcd-row group"
      data-lcd-row
      data-lcd-user="true"
      data-chet-side="to-chet"
      data-chet-group-message={shown ? "available" : "unavailable"}
    >
      <div className="lcd-row-head">
        <span className="lcd-row-name max-w-full truncate font-semibold text-[var(--color-text-primary)]">
          {sender}
        </span>
        {shown ? (
          <span className="max-w-full truncate" title={shown.group_title}>
            · {shown.group_title}
          </span>
        ) : null}
        <Time value={shown?.sent_at || item.createdAt} />
        {shown && onOpen ? (
          <MetaLink onClick={() => onOpen(input.group_id, input.event_id)}>
            {t("chet.openInGroup")}
          </MetaLink>
        ) : null}
      </div>
      <div className="lcd-row-body">
        <div className="lcd-row-content">
          {shown ? (
            <ChetGroupMessageText text={shown.text} />
          ) : (
            <p className="text-xs text-[var(--color-text-muted)]">
              {t("chet.groupMessageUnavailable")}
            </p>
          )}
          {notes.length ? (
            <p className="mt-1 text-[11px] text-[var(--color-text-muted)]">{notes.join(" · ")}</p>
          ) : null}
        </div>
      </div>
    </div>
  );
}

function GroupReplyLine({ item, onOpen }: { item: ChetRequestItem; onOpen?: OpenGroupMessage }) {
  const { t } = useTranslation("modals");
  const message = item.group?.message;
  if (!item.group || message?.status !== "available") return null;
  const replyId = message.reply_event_id;
  if (replyId) {
    const { group_id: groupId } = item.group.input;
    return (
      <p className="ml-8 flex flex-wrap items-baseline gap-x-2 text-xs text-[var(--color-text-muted)]">
        <span>{t("chet.repliedInGroup")}</span>
        {onOpen ? (
          <MetaLink onClick={() => onOpen(groupId, replyId)}>{t("chet.openReply")}</MetaLink>
        ) : null}
      </p>
    );
  }
  return item.state === "completed" ? (
    <p className="ml-8 text-xs text-[var(--color-text-muted)]">{t("chet.noGroupReply")}</p>
  ) : null;
}

function ImMessageBlock({ item }: { item: ChetRequestItem }) {
  const { t } = useTranslation("modals");
  if (!item.im) return null;
  const { input } = item.im;
  const sender = input.sender_name.trim() || t("chet.you");
  const initial = Array.from(sender)[0]?.toUpperCase() || "?";
  const platformLabel = formatImPlatformLabel(input.platform, t);
  const attachments = input.attachments ?? [];
  const attachmentsFailed = input.attachments_failed ?? 0;
  const hasText = input.text.trim().length > 0;
  const showLegacyAttachmentNote =
    attachments.length === 0 && attachmentsFailed === 0 && input.has_attachments;
  return (
    <div
      className="message-row lcd-row group"
      data-lcd-row
      data-lcd-user="true"
      data-chet-side="to-chet"
      data-chet-im-message
      data-chet-im-platform={input.platform}
    >
      <div className="lcd-row-head">
        <span className="inline-flex min-w-0 max-w-full items-center gap-1.5">
          <span
            aria-hidden="true"
            className="inline-flex h-4 w-4 flex-none items-center justify-center rounded-full bg-[var(--color-bg-tertiary)] text-[10px] font-semibold text-[var(--color-text-primary)] ring-1 ring-[var(--glass-border-subtle)]"
          >
            {initial}
          </span>
          <span className="min-w-0 truncate font-semibold text-[var(--color-text-primary)]">
            {sender}
          </span>
        </span>
        <span
          data-chet-im-origin-badge
          className="inline-flex max-w-full items-center gap-1 self-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--color-text-secondary)]"
        >
          {t("chet.im.directChannelTitle", {
            platform: platformLabel,
            defaultValue: "{{platform}} Direct",
          })}
        </span>
        <Time value={item.createdAt} />
      </div>
      <div className="lcd-row-body">
        <div className="lcd-row-content">
          {hasText ? (
            <div className="whitespace-pre-wrap break-words text-[0.875rem] leading-[1.65] text-[var(--color-text-primary)]">
              {input.text}
            </div>
          ) : null}
          {attachments.length > 0 ? (
            <div
              data-chet-im-attachments
              className={classNames("flex flex-wrap gap-1.5", hasText ? "mt-2" : "mt-0.5")}
            >
              {attachments.map((attachment, idx) => {
                const isImage =
                  attachment.kind === "image" ||
                  attachment.mime_type.toLowerCase().startsWith("image/");
                const displayName =
                  attachment.title.trim() || attachment.path.split("/").pop() || attachment.kind;
                const sizeLabel = formatAttachmentSize(attachment.bytes);
                return (
                  <span
                    key={`${attachment.sha256 || attachment.path}-${idx}`}
                    data-chet-im-attachment={attachment.kind}
                    title={displayName}
                    className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/70 px-2 py-1 text-[11px] leading-4 text-[var(--color-text-secondary)]"
                  >
                    {isImage ? (
                      <ImageIcon
                        size={12}
                        aria-hidden="true"
                        className="flex-none text-[var(--color-text-muted)]"
                      />
                    ) : (
                      <FileIcon
                        size={12}
                        aria-hidden="true"
                        className="flex-none text-[var(--color-text-muted)]"
                      />
                    )}
                    <span className="max-w-[14rem] truncate text-[var(--color-text-primary)]">
                      {displayName}
                    </span>
                    {sizeLabel ? (
                      <span className="flex-none tabular-nums text-[var(--color-text-muted)]">
                        {sizeLabel}
                      </span>
                    ) : null}
                  </span>
                );
              })}
            </div>
          ) : null}
          {attachmentsFailed > 0 ? (
            <p
              data-chet-im-attachments-failed={attachmentsFailed}
              data-status-tone="warning"
              className="mt-1.5 text-[11px] text-amber-700 dark:text-amber-300"
            >
              {attachments.length > 0
                ? t("chet.im.attachmentsPartiallyFailed", {
                    count: attachmentsFailed,
                    defaultValue:
                      "{{count}} more attachment(s) failed to download and did not reach Chet",
                  })
                : t("chet.im.attachmentsFailed", {
                    count: attachmentsFailed,
                    defaultValue:
                      "{{count}} attachment(s) failed to download and did not reach Chet",
                  })}
            </p>
          ) : null}
          {showLegacyAttachmentNote ? (
            <p className="mt-1 text-[11px] text-[var(--color-text-muted)]">
              {t("chet.groupMessageAttachments")}
            </p>
          ) : null}
        </div>
      </div>
    </div>
  );
}

function ImReplyLine({ item }: { item: ChetRequestItem }) {
  const { t } = useTranslation("modals");
  if (!item.im?.delivery) return null;
  const { delivery, input } = item.im;
  const platformLabel = formatImPlatformLabel(input.platform, t);
  if (delivery.status === "covered") {
    return (
      <p data-chet-im-delivery="covered" className="ml-8 text-xs text-[var(--color-text-muted)]">
        {t("chet.im.deliveryCovered", { defaultValue: "Covered by the stop reply" })}
      </p>
    );
  }
  if (delivery.status === "sent") {
    return (
      <p data-chet-im-delivery="sent" className="ml-8 text-xs text-[var(--color-text-muted)]">
        {item.state === "cancelled"
          ? t("chet.im.stoppedNotifiedInIm", {
              platform: platformLabel,
              defaultValue: "Stopped notice sent to {{platform}}",
            })
          : t("chet.im.repliedInIm", {
              platform: platformLabel,
              defaultValue: "Replied in {{platform}}",
            })}
      </p>
    );
  }
  if (delivery.status === "pending") {
    return (
      <p data-chet-im-delivery="pending" className="ml-8 text-xs text-[var(--color-text-muted)]">
        {t("chet.im.sendingToIm", {
          platform: platformLabel,
          defaultValue: "Sending reply to {{platform}}…",
        })}
      </p>
    );
  }
  return (
    <p
      data-chet-im-delivery="failed"
      data-status-tone="error"
      className="ml-8 break-words text-xs text-rose-600 dark:text-rose-300"
    >
      {delivery.error.trim()
        ? t("chet.im.deliveryFailedWithReason", {
            platform: platformLabel,
            error: delivery.error.trim(),
            defaultValue: "Could not send reply to {{platform}}: {{error}}",
          })
        : t("chet.im.deliveryFailed", {
            platform: platformLabel,
            defaultValue: "Could not send reply to {{platform}}",
          })}
    </p>
  );
}

function VoiceDelegationNote({ item }: { item: ChetRequestItem }) {
  const { t } = useTranslation("modals");
  return (
    <div
      className="ml-8 min-w-0 border-l border-dashed border-[var(--color-text-tertiary)] pl-3"
      title={t("chet.voiceDelegationHint")}
    >
      <div className="flex min-w-0 flex-wrap items-baseline gap-x-1.5 text-[11px] leading-5 text-[var(--color-text-muted)]">
        <span className="font-semibold">{t("chet.voiceDelegation")}</span>
        <Time value={item.createdAt} />
      </div>
      <div className="mt-0.5 whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-text-secondary)]">
        {item.text}
      </div>
    </div>
  );
}

/**
 * 实时态与工作组 InlineLiveTurn 完全一致：
 * - 活跃态（排队/思考/处理中）：左侧 ChetHead + 名称 + 6 根 2px 呼吸声波节奏条 + 柔和微光文案 + 等宽计时；
 * - 异常/未启动态：保持 2rem 左缩进对齐线，保留所有既有重试/恢复操作与 data-* 锚点。
 */
function StateLine({
  item,
  actions,
  resultIds,
}: {
  item: ChetRequestItem;
  actions: ChetRequestActions;
  resultIds?: string;
}) {
  const { t } = useTranslation("modals");
  const chetName = useChetName();
  const state = item.state;
  const liveRhythm = isLiveRhythmState(state);
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!liveRhythm) return undefined;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [liveRhythm]);

  const dot: DotState =
    state === "not_started" && item.notStartedReason === "cancelled"
      ? "inactive"
      : STATE_DOT[state];
  const problem = actions.problems.get(item.id);
  const label =
    state === "not_started"
      ? t(
          item.notStartedReason === "wait_expired"
            ? "chet.state.notStartedWaitExpired"
            : item.notStartedReason === "cancelled"
              ? "chet.state.notStartedCancelled"
              : item.notStartedReason === "assistant_unavailable"
                ? "chet.state.notStartedUnavailable"
                : item.notStartedReason === "source_unavailable"
                  ? "chet.state.notStartedSourceUnavailable"
                  : "chet.state.notStarted",
        )
      : state === "working" && item.source === "im" && item.im
        ? t("chet.im.workingStreaming", {
            platform: formatImPlatformLabel(item.im.input.platform, t),
            defaultValue: "Working and streaming to {{platform}}…",
          })
        : state === "unconfirmed" && item.source === "voice"
          ? t("chet.state.voicePending")
          : state === "completed" && item.outcomeShownLater
            ? t("chet.state.completedLater")
            : t(`chet.state.${state}`);

  if (liveRhythm) {
    const isWorkingMotion = state === "working" || state === "preparing";
    const isWaitingAttention = state === "waiting";
    const elapsed = formatLiveElapsed(item.createdAt, nowMs);
    return (
      <div
        className="message-row lcd-row group"
        role="status"
        data-lcd-row
        data-inline-live-actor="chet"
        data-chet-side="from-chet"
        data-chet-queued-indicator={state === "queued" ? "true" : undefined}
        data-chet-viewable={resultIds ? "true" : undefined}
        data-chet-result-ids={resultIds}
      >
        <div className="lcd-row-head">
          <span className="lcd-row-who">
            <ChetAvatarTile
              working={isWorkingMotion || state === "queued" || state === "sending"}
            />
            <span className="lcd-row-name">{chetName}</span>
          </span>
        </div>
        <div className="lcd-row-body">
          <div className="lcd-row-content">
            <div className="inline-flex min-h-6 max-w-full items-center gap-2 py-0.5 text-[12px] leading-4">
              <span
                aria-hidden="true"
                data-status-dot={dot}
                data-status-motion={isWorkingMotion ? "working" : undefined}
                className={classNames(
                  "inline-flex h-3 shrink-0 items-center gap-[2px]",
                  isWaitingAttention
                    ? "workbench-rhythm-live text-amber-600/85 dark:text-amber-400/85"
                    : "workbench-rhythm-bars workbench-rhythm-live",
                )}
              >
                {RHYTHM_BAR_HEIGHTS.map((h, index) => (
                  <i
                    key={index}
                    className="block w-[2px] rounded-full bg-current"
                    style={{ height: `${h}px` }}
                  />
                ))}
              </span>
              <span
                className={classNames(
                  "min-w-0 truncate",
                  isWaitingAttention
                    ? "font-medium text-amber-700 dark:text-amber-300"
                    : "workbench-live-shimmer font-medium",
                )}
              >
                {label}
              </span>
              {elapsed ? (
                <span
                  className="inline-flex shrink-0 items-center gap-1.5 text-[11.5px] tabular-nums text-[var(--color-text-tertiary)]"
                  data-inline-live-elapsed
                >
                  <span aria-hidden="true" className="opacity-50">
                    ·
                  </span>
                  <span>{elapsed}</span>
                </span>
              ) : null}
            </div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="ml-8 space-y-1">
      <div
        className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs text-[var(--color-text-muted)]"
        data-chet-viewable={resultIds ? "true" : undefined}
        data-chet-result-ids={resultIds}
      >
        <span
          aria-hidden="true"
          data-status-dot={dot}
          className={classNames("h-2 w-2 flex-none rounded-full", DOT_CLASS[dot])}
        />
        <span
          className={classNames(
            "min-w-0 break-words",
            dot === "attention" && "text-amber-700 dark:text-amber-300",
            dot === "failed" && "text-rose-600 dark:text-rose-300",
          )}
          data-status-tone={
            dot === "attention" ? "warning" : dot === "failed" ? "error" : undefined
          }
        >
          {label}
        </span>
        {state === "not_started" && item.source === "text" ? (
          <ActionButton
            disabled={
              actions.sendAgainDisabled || actions.resentIds.has(item.id) || item.sourceMissing
            }
            title={t("chet.sendAgainHint")}
            onClick={() =>
              actions.onSendAgain(item.id, {
                text: item.text,
                context: item.context,
                ...(item.groups?.length ? { groups: item.groups } : {}),
                ...(item.attachments?.length ? { attachments: item.attachments } : {}),
              })
            }
          >
            {t(actions.resentIds.has(item.id) ? "chet.resent" : "chet.sendAgain")}
          </ActionButton>
        ) : null}
        {state === "send_unknown" ? (
          <ActionButton title={t("chet.retryHint")} onClick={() => actions.onRetry(item.id)}>
            {t("chet.retry")}
          </ActionButton>
        ) : null}
        {state === "send_unknown" || state === "send_conflict" ? (
          <>
            <ActionButton onClick={() => actions.onPutBack(item.id)}>
              {t("chet.putBack")}
            </ActionButton>
            <ActionButton title={t("chet.dismissHint")} onClick={() => actions.onDismiss(item.id)}>
              {t("chet.dismiss")}
            </ActionButton>
          </>
        ) : null}
      </div>
      {problem?.kind === "retry_refused" ? (
        <p
          className="flex flex-wrap items-center gap-2 pl-4 text-xs text-rose-600 dark:text-rose-300"
          data-status-tone="error"
        >
          <span>
            {t("chet.retryRefused", { error: chetRefusalText(t, problem.code, problem.message) })}
          </span>
          {problem.recoveryOwners.length ? (
            <ActionButton onClick={() => actions.onReviewRecovery(problem.recoveryOwners)}>
              {t("codexVoiceReviewRecoveryRecords")}
            </ActionButton>
          ) : null}
        </p>
      ) : null}
      {state === "send_unknown" && !actions.storageAvailable ? (
        <p className="pl-4 text-xs text-[var(--color-text-muted)]">{t("chet.notKeptHere")}</p>
      ) : null}
    </div>
  );
}

export function RequestEntry({
  item,
  isDark,
  actions,
  onOpenGroup,
  onOpenGroupMessage,
  onBringToTerminal,
}: {
  item: ChetRequestItem;
  isDark: boolean;
  actions: ChetRequestActions;
  onOpenGroup?: (groupId: string) => void;
  onOpenGroupMessage?: OpenGroupMessage;
  onBringToTerminal?: (command: string) => void;
}) {
  const { t } = useTranslation("modals");
  const chetName = useChetName();
  const [delegationShown, setDelegationShown] = useState(false);
  const outcome = item.outcome && !item.outcomeShownLater ? item.outcome : null;
  const answered = Boolean(outcome && (outcome.text.trim() || outcome.error.trim()));
  const folded = item.source === "voice" && answered;
  const showState = item.state !== "completed" || !answered;
  const stateResultIds =
    item.source === "voice" && !answered && !item.outcomeShownLater
      ? item.shownResultIds?.join(" ") || item.resultId
      : undefined;
  const requestGroups = item.groups ?? [];
  const requestAttachments = item.attachments ?? [];

  return (
    <article className="space-y-1.5" data-chet-request={item.source} data-chet-state={item.state}>
      {item.sourceMissing ? (
        <p className="text-xs text-[var(--color-text-muted)]">{t("chet.sourceMissing")}</p>
      ) : item.source === "text" ? (
        <UserBlock
          text={item.text}
          meta={
            <>
              <span className="lcd-row-name font-semibold text-[var(--color-text-primary)]">
                {t("chet.you")}
              </span>
              {!requestGroups.length && item.context ? (
                onOpenGroup ? (
                  <MetaLink
                    title={item.context.group_title}
                    onClick={() => onOpenGroup(item.context!.group_id)}
                  >
                    · {item.context.group_title}
                  </MetaLink>
                ) : (
                  <span className="max-w-full truncate" title={item.context.group_title}>
                    · {item.context.group_title}
                  </span>
                )
              ) : null}
              <Time value={item.createdAt} />
            </>
          }
        >
          <ChetRequestAttachments
            requestId={item.id}
            attachments={requestAttachments}
            hasText={Boolean(item.text.trim())}
          />
          <ChetRequestGroupChips groups={requestGroups} onOpenGroup={onOpenGroup} />
        </UserBlock>
      ) : item.source === "group" ? (
        <GroupMessageBlock item={item} onOpen={onOpenGroupMessage} />
      ) : item.source === "im" ? (
        <ImMessageBlock item={item} />
      ) : folded ? null : (
        <VoiceDelegationNote item={item} />
      )}

      {outcome && answered ? (
        <ChetBlock
          resultIds={item.shownResultIds}
          copyText={outcome.text}
          meta={
            <>
              <span className="lcd-row-name">{chetName}</span>
              <Time value={item.resultAt} />
              {folded ? (
                <button
                  type="button"
                  aria-expanded={delegationShown}
                  aria-label={t("chet.voiceDelegation")}
                  title={t("chet.voiceDelegationHint")}
                  onClick={() => setDelegationShown((shown) => !shown)}
                  className="-my-0.5 inline-flex h-6 min-w-6 items-center justify-center gap-0.5 self-center rounded-sm px-1 hover:text-[var(--color-text-secondary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                >
                  <Chevron expanded={delegationShown} />
                  <MessageSquareQuoteIcon size={12} aria-hidden="true" className="flex-none" />
                </button>
              ) : null}
            </>
          }
        >
          {folded && delegationShown ? (
            <div className="mb-2">
              <VoiceDelegationNote item={item} />
            </div>
          ) : null}
          {outcome.text.trim() ? (
            item.state === "working" || item.state === "preparing" ? (
              <StreamingMarkdownBody content={outcome.text} isDark={isDark} />
            ) : (
              <LazyMarkdownRenderer
                content={outcome.text}
                isDark={isDark}
                className="max-w-full"
                onBringToTerminal={onBringToTerminal}
                fallback={<div className="whitespace-pre-wrap">{outcome.text}</div>}
              />
            )
          ) : null}
          {item.state === "failed" && outcome.error.trim() ? (
            <p
              className="mt-1 whitespace-pre-wrap text-xs text-rose-600 dark:text-rose-300"
              data-status-tone="error"
            >
              {outcome.error}
            </p>
          ) : null}
        </ChetBlock>
      ) : null}

      {showState ? <StateLine item={item} actions={actions} resultIds={stateResultIds} /> : null}
      {item.source === "group" ? <GroupReplyLine item={item} onOpen={onOpenGroupMessage} /> : null}
      {item.source === "im" ? <ImReplyLine item={item} /> : null}
    </article>
  );
}

export function TranscriptEntry({
  role,
  text,
  meta,
  note,
}: {
  role: "user" | "assistant";
  text: string;
  meta: ReactNode;
  note?: string;
}) {
  return role === "user" ? (
    <UserBlock meta={meta} text={text} note={note} />
  ) : (
    <SpokenBlock meta={meta}>
      <div className="whitespace-pre-wrap">{text}</div>
      {note ? <p className="mt-1 text-[11px] text-amber-700 dark:text-amber-300">{note}</p> : null}
    </SpokenBlock>
  );
}

/** 语音口述轮折叠行：保留 `[data-chet-voice-run] > button` 直接子结构兼容既有单测。 */
export function VoiceRun({
  turns,
  expanded,
  onToggle,
}: {
  turns: readonly ChetTranscriptItem[];
  expanded: boolean;
  onToggle(): void;
}) {
  const { t } = useTranslation("modals");
  const chetName = useChetName();
  const last = turns[turns.length - 1];
  const gap = turns.some((turn) => !turn.final)
    ? "chet.transcriptUnfinished"
    : turns.some((turn) => !turn.complete)
      ? "chet.transcriptIncomplete"
      : null;
  return (
    <div
      data-chet-side="from-chet"
      className="ml-8 min-w-0 max-w-[min(100%-2rem,50rem)]"
      data-chet-voice-run
      data-chet-spoken
    >
      <button
        type="button"
        aria-expanded={expanded}
        title={t("chet.voiceRunHint")}
        onClick={onToggle}
        className="flex w-full min-w-0 flex-wrap items-center gap-x-1.5 rounded-sm py-0.5 text-left text-xs leading-5 text-[var(--color-text-muted)] hover:text-[var(--color-text-secondary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
      >
        <Chevron expanded={expanded} />
        <span className="font-semibold">{chetName}</span>
        <VoiceMark label={t("chet.sourceTranscript")} hint={t("chet.voiceRunHint")} />
        <Time value={last.createdAt} />
        {expanded ? null : <span className="min-w-24 flex-1 basis-0 truncate">{last.text}</span>}
      </button>
      {expanded || !gap ? null : (
        <p className="text-[11px] leading-5 text-amber-700 dark:text-amber-300">{t(gap)}</p>
      )}
      {expanded ? (
        <div className="mt-1 space-y-2 border-l border-[var(--color-border-primary)] pl-3">
          {turns.map((turn) => (
            <div key={turn.id} className="min-w-0">
              <div className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-text-muted)]">
                {turn.text}
              </div>
              {turn.complete ? null : (
                <p className="mt-1 text-[11px] text-amber-700 dark:text-amber-300">
                  {t(turn.final ? "chet.transcriptIncomplete" : "chet.transcriptUnfinished")}
                </p>
              )}
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}
