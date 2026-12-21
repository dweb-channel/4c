import { LockKeyhole, Users } from "lucide-react";

/**
 * Marks a sidebar row as a shared Group: one whose members are on other
 * computers (CCCC_SHARED_GROUP_V1). The label names who owns it.
 */
export function SharedGroupBadge({
  label,
  readOnlyLabel,
  sourceLabel = "",
  collapsed = false,
}: {
  label: string;
  readOnlyLabel: string;
  /** 同名组展开态下展示的短来源标签；无来源或未重名时为空。 */
  sourceLabel?: string;
  collapsed?: boolean;
}) {
  if (!label) return null;
  if (collapsed) {
    return readOnlyLabel ? (
      <LockKeyhole
        aria-hidden="true"
        className="absolute left-1 top-1 h-3 w-3 text-[var(--color-text-secondary)]"
      />
    ) : null;
  }
  const badgeText = [sourceLabel, readOnlyLabel].filter(Boolean).join(" · ");
  return (
    <span
      data-shared-group-badge=""
      role="img"
      aria-label={label}
      title={label}
      className="inline-flex min-w-0 shrink-0 items-center text-[var(--color-text-muted)]"
    >
      {badgeText ? (
        <span className="inline-flex max-w-[8.5rem] items-center gap-1 rounded bg-[var(--glass-tab-bg)] px-1.5 py-0.5 text-[11px] font-medium leading-none text-[var(--color-text-secondary)]">
          {sourceLabel && <Users aria-hidden="true" className="h-3 w-3 shrink-0" />}
          <span className="truncate">{badgeText}</span>
        </span>
      ) : (
        <Users aria-hidden="true" className="h-3.5 w-3.5" />
      )}
    </span>
  );
}
