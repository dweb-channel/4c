import { useTranslation } from "react-i18next";
import { destinationChipKey } from "../messageBubbleDelegation";
import { InboxIcon } from "../Icons";

export function MessageRoutingMetadata({
  toLabel,
  isMail,
  hasSource,
  sourceLabel,
  sourceTitle,
  isRemoteSource,
  srcGroupId,
  srcEventId,
  hasDestination,
  destinationLabel,
  dstTo,
  messageText,
  onOpenSource,
}: {
  toLabel: string;
  isMail: boolean;
  hasSource: boolean;
  sourceLabel: string;
  sourceTitle: string;
  isRemoteSource: boolean;
  srcGroupId: string;
  srcEventId: string;
  hasDestination: boolean;
  destinationLabel: string;
  dstTo: string[];
  messageText: string;
  onOpenSource?: (groupId: string, eventId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const recipients = toLabel.trim();
  const normalizeRecipientSet = (raw: string) =>
    raw
      .split(/[,、]/)
      .map((item) => item.trim())
      .filter(Boolean)
      .sort()
      .join("\u0000");
  // 跨群发出行已在「发送至 群名 · 收件人」里列出目标收件人，若本地收件人完全一致则不再重复显示「→ 收件人」。
  const hideRedundantRecipients =
    hasDestination &&
    recipients.length > 0 &&
    dstTo.length > 0 &&
    normalizeRecipientSet(recipients) === normalizeRecipientSet(dstTo.join(","));
  const routeClass =
    "inline-flex min-w-0 max-w-full items-center gap-1 rounded-md px-1 py-0.5 text-xs text-[var(--color-text-secondary)]";
  return (
    <>
      {recipients && !hideRedundantRecipients && (
        <span
          className="min-w-0 max-w-[28ch] truncate text-[var(--color-text-tertiary)]"
          data-message-recipient-label
          title={recipients}
        >
          <span aria-hidden="true">→ </span>
          <span className="sr-only">{t("to")} </span>
          {recipients}
        </span>
      )}
      {isMail && (
        <span
          className="inline-flex shrink-0 items-center gap-1 text-[var(--color-text-tertiary)]"
          title={t("mailMessageHint")}
          aria-label={t("mailMessageHint")}
        >
          <InboxIcon size={11} aria-hidden="true" />
          {t("modeMail")}
        </span>
      )}
      {hasSource && isRemoteSource && sourceLabel && (
        <span className={routeClass} title={sourceTitle}>
          <span aria-hidden="true">↙</span>
          <span className="truncate">{t("relayedFrom", { label: sourceLabel })}</span>
        </span>
      )}
      {hasSource && !isRemoteSource && (
        <button
          type="button"
          className={`${routeClass} underline decoration-[var(--glass-border)] underline-offset-4 hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-2`}
          disabled={!onOpenSource}
          onClick={() => onOpenSource?.(srcGroupId, srcEventId)}
          title={sourceTitle}
        >
          <span aria-hidden="true">↗</span>
          <span className="truncate">{t("relayedFrom", { label: sourceLabel })}</span>
        </button>
      )}
      {hasDestination && (
        <span
          className={routeClass}
          title={t(destinationChipKey(messageText), {
            label: destinationLabel,
            to: dstTo.join(", "),
          })}
        >
          <span aria-hidden="true">↗</span>
          <span className="truncate">
            {t(destinationChipKey(messageText), { label: destinationLabel, to: dstTo.join(", ") })}
          </span>
        </span>
      )}
    </>
  );
}
