import { LockKeyhole, Users } from "lucide-react";

/**
 * Marks a sidebar row as a shared Group: one whose members are on other
 * computers (CCCC_SHARED_GROUP_V1). The label names who owns it.
 */
export function SharedGroupBadge({
  label,
  readOnlyLabel,
  collapsed = false,
}: {
  label: string;
  readOnlyLabel: string;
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
  return (
    <span
      data-shared-group-badge=""
      role="img"
      aria-label={label}
      title={label}
      className="inline-flex shrink-0 items-center text-[var(--color-text-muted)]"
    >
      {readOnlyLabel ? (
        <span className="whitespace-nowrap rounded bg-[var(--glass-tab-bg)] px-1 py-0.5 text-[11px] font-medium leading-none text-[var(--color-text-secondary)]">
          {readOnlyLabel}
        </span>
      ) : (
        <Users aria-hidden="true" className="h-3.5 w-3.5" />
      )}
    </span>
  );
}
