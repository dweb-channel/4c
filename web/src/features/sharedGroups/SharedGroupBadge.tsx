import { Users } from "lucide-react";

/**
 * Marks a sidebar row as a shared Group: one whose members are on other
 * computers (CCCC_SHARED_GROUP_V1). The label names who owns it.
 */
export function SharedGroupBadge({ label }: { label: string }) {
  if (!label) return null;
  return (
    <span
      data-shared-group-badge=""
      role="img"
      aria-label={label}
      title={label}
      className="inline-flex shrink-0 items-center text-[var(--color-text-muted)]"
    >
      <Users aria-hidden="true" className="h-3.5 w-3.5" />
    </span>
  );
}
