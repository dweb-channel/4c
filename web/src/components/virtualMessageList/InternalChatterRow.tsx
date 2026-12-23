import { useTranslation } from "react-i18next";
import { ChevronDownIcon, ChevronUpIcon } from "../Icons";
import type {
  InternalChatterExpandedHeader,
  InternalChatterGroupMeta,
} from "../../hooks/chat/chatInternalChatter";

function formatActorLabel(id: string, displayNameMap: Map<string, string>): string {
  const clean = String(id || "").trim();
  if (!clean) return "";
  return displayNameMap.get(clean) || clean;
}

function formatParticipantSummary(
  senders: readonly string[],
  recipients: readonly string[],
  count: number,
  displayNameMap: Map<string, string>,
): string {
  const senderLabels = senders.map((id) => formatActorLabel(id, displayNameMap)).filter(Boolean);
  if (count === 1 && senderLabels.length === 1 && recipients.length === 1) {
    const target = formatActorLabel(recipients[0], displayNameMap);
    if (target) return `${senderLabels[0]} → ${target}`;
  }
  if (senderLabels.length <= 3) {
    return senderLabels.join("、");
  }
  return `${senderLabels.slice(0, 3).join("、")} +${senderLabels.length - 3}`;
}

/** 折叠态：将连续的 Agent 内部协作收成一行极轻的横条，点击即可原地展开。 */
export function InternalChatterCollapsedRow({
  group,
  displayNameMap,
  onExpand,
}: {
  group: InternalChatterGroupMeta;
  displayNameMap: Map<string, string>;
  onExpand: (groupId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const participants = formatParticipantSummary(
    group.senders,
    group.recipients,
    group.events.length,
    displayNameMap,
  );
  const summary = t("internalChatter.collapsed", { participants, count: group.events.length });

  return (
    <div className="my-1 flex items-center gap-2.5" data-internal-chatter-group={group.groupId}>
      <span aria-hidden="true" className="h-px flex-1 bg-[var(--glass-border-subtle)]/80" />
      <button
        type="button"
        data-internal-chatter-expand={group.groupId}
        onClick={() => onExpand(group.groupId)}
        className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-1 text-xs text-[var(--color-text-tertiary)] transition-colors hover:border-[var(--color-border-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-border-focus)]"
        aria-expanded="false"
      >
        <span className="truncate">{summary}</span>
        <ChevronDownIcon size={13} className="shrink-0 opacity-75" aria-hidden="true" />
      </button>
      <span aria-hidden="true" className="h-px flex-1 bg-[var(--glass-border-subtle)]/80" />
    </div>
  );
}

/** 展开态首条消息上方的极轻收起行，方便阅读后一键折回。 */
export function InternalChatterCollapseBar({
  header,
  onCollapse,
}: {
  header: InternalChatterExpandedHeader;
  onCollapse: (groupId: string) => void;
}) {
  const { t } = useTranslation("chat");
  return (
    <div className="mb-1.5 flex items-center gap-2" data-internal-chatter-expanded={header.groupId}>
      <span aria-hidden="true" className="h-px flex-1 bg-[var(--glass-border-subtle)]/70" />
      <button
        type="button"
        data-internal-chatter-collapse={header.groupId}
        onClick={() => onCollapse(header.groupId)}
        className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
        aria-expanded="true"
      >
        <span>{t("internalChatter.collapse", { count: header.count })}</span>
        <ChevronUpIcon size={12} aria-hidden="true" />
      </button>
      <span aria-hidden="true" className="h-px flex-1 bg-[var(--glass-border-subtle)]/70" />
    </div>
  );
}
