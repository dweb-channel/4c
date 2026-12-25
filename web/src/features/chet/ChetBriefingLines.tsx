import { Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ChetBriefing } from "../../services/api/chetPersonal";

/** One report: what needs the user first, then what got done. */
export function ChetBriefingLines({
  briefing,
  onOpenGroup,
}: {
  briefing: ChetBriefing;
  onOpenGroup?: (groupId: string) => void;
}) {
  const { t } = useTranslation("modals");
  return (
    <ul className="space-y-1" data-chet-briefing>
      {briefing.items.map((item) => (
        <li key={`${item.group_id}:${item.task_id}`} className="flex gap-2">
          <span
            aria-hidden="true"
            className="flex h-6 w-3.5 flex-none items-center justify-center text-[var(--color-text-muted)]"
          >
            {item.kind === "done" ? (
              <Check size={14} />
            ) : (
              <span data-status-dot="attention" className="h-1.5 w-1.5 rounded-full bg-amber-500" />
            )}
          </span>
          <span className="min-w-0 break-words">
            {item.title || item.task_id}
            <span className="text-xs text-[var(--color-text-muted)]">
              {" "}
              {t(`chet.personal.${item.kind}`, { member: item.member })}
              {" · "}
              {onOpenGroup ? (
                <button
                  type="button"
                  onClick={() => onOpenGroup(item.group_id)}
                  className="rounded-sm underline decoration-[var(--color-border-secondary)] underline-offset-2 hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                >
                  {item.group_title || item.group_id}
                </button>
              ) : (
                item.group_title || item.group_id
              )}
            </span>
          </span>
        </li>
      ))}
      {briefing.more ? (
        <li className="pl-[1.375rem] text-xs text-[var(--color-text-muted)]">
          {t("chet.personal.more", { count: briefing.more })}
        </li>
      ) : null}
    </ul>
  );
}
