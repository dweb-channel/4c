import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { SidePanelHeader } from "../../components/layout/SidePanelHeader";
import { useUIStore } from "../../stores";
import { useChetName } from "../chet/chetScope";
import type { ChetPersonalState } from "../chet/useChetPersonal";
import { GroupTimers } from "./GroupTimers";
import { TimerRow } from "./TimerRow";
import { useGroupTimers } from "./useGroupTimers";

/** What runs on a schedule for Chet: its own checks, then its Groups' timers. */
export function ChetTimersPanel({
  id,
  groups,
  personal,
  onOpenChecks,
  onOpenGroupTimers,
  onClose,
}: {
  id: string;
  groups: readonly { group_id: string; title?: string }[];
  personal: ChetPersonalState;
  onOpenChecks(): void;
  onOpenGroupTimers(groupId: string): void;
  /** Absent where a tab closes it. */
  onClose?(): void;
}) {
  const { t } = useTranslation(["chat", "modals", "settings"]);
  const name = useChetName();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const shown = useMemo(
    () => groups.map((group) => ({ id: group.group_id, title: group.title || group.group_id })),
    [groups],
  );
  const timers = useGroupTimers(shown.map((group) => group.id));
  const [switchFailed, setSwitchFailed] = useState(false);
  const proactive = personal.data?.proactive;
  const checkedAt = Date.parse(personal.data?.checked_at ?? "");

  return (
    <section
      id={id}
      aria-label={t("chat:timers.title")}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--color-bg-secondary)]"
      data-chet-timers
    >
      {onClose ? (
        <SidePanelHeader
          title={t("chat:timers.title")}
          onClose={onClose}
          closeLabel={t("chat:timers.close")}
        />
      ) : null}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-2">
        {proactive ? (
          <ul className="mb-3">
            <TimerRow
              timer={{
                name: t("modals:chet.personal.proactive"),
                detail: [
                  name,
                  t("settings:ruleList.scheduleEveryMinutes", {
                    count: proactive.interval_minutes,
                  }),
                ].join(" · "),
                enabled: personal.following,
                nextAt: Number.isNaN(checkedAt)
                  ? Date.now()
                  : checkedAt + proactive.interval_minutes * 60_000,
                error: switchFailed ? t("chat:timers.saveFailed") : undefined,
              }}
              disabled={personal.busy || readOnly}
              onToggle={(enabled) => {
                setSwitchFailed(false);
                void personal
                  .setProactive({ enabled })
                  .then((error) => setSwitchFailed(Boolean(error)));
              }}
              onOpen={onOpenChecks}
            />
          </ul>
        ) : null}
        <h3 className="px-2.5 pb-1 text-xs font-medium text-[var(--color-text-tertiary)]">
          {t("chat:timers.groups")}
        </h3>
        <GroupTimers
          groups={shown}
          timers={timers}
          readOnly={readOnly}
          emptyText={t("chat:timers.emptyGroups")}
          onOpen={onOpenGroupTimers}
        />
      </div>
    </section>
  );
}
