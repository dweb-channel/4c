import { useState } from "react";
import { useTranslation } from "react-i18next";
import { SelectMenu } from "../../components/ui/select-menu";
import { useUIStore } from "../../stores";
import { useChetName } from "../chet/chetScope";
import type { ChetPersonalState } from "../chet/useChetPersonal";

const INTERVALS = [15, 30, 60, 120, 240];
const REMINDERS = [0, 1, 2, 3, 5];

const withCurrent = (choices: number[], current: number) =>
  choices.includes(current) ? choices : [...choices, current].sort((a, b) => a - b);

/** How often Chet checks by itself and how many reminders it sends. */
export function ChetFollowUpSettings({ personal }: { personal: ChetPersonalState }) {
  const { t } = useTranslation("modals");
  const name = useChetName();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [failed, setFailed] = useState(false);
  const settings = personal.data?.proactive;
  if (!settings) return null;
  const save = (change: { interval_minutes?: number; max_nudges?: number }) =>
    void personal.setProactive(change).then((error) => setFailed(Boolean(error)));
  const interval = (minutes: number) =>
    minutes % 60
      ? t("chet.personal.everyMinutes", { count: minutes })
      : t("chet.personal.everyHours", { count: minutes / 60 });
  const row = "flex min-h-8 items-center justify-between gap-3";
  return (
    <div
      className="space-y-2 px-2.5 pt-1 pb-2 text-xs text-[var(--color-text-secondary)]"
      data-chet-follow-up
    >
      <p className="leading-5 text-[var(--color-text-tertiary)]">
        {t("chet.personal.proactiveHint", { name })}
      </p>
      <div className={row}>
        {t("chet.personal.interval")}
        <SelectMenu
          value={settings.interval_minutes}
          options={withCurrent(INTERVALS, settings.interval_minutes).map((value) => ({
            value,
            label: interval(value),
          }))}
          disabled={readOnly || personal.busy}
          ariaLabel={t("chet.personal.interval")}
          onChange={(value) => save({ interval_minutes: value })}
        />
      </div>
      <div className={row}>
        {t("chet.personal.reminders")}
        <SelectMenu
          value={settings.max_nudges}
          options={withCurrent(REMINDERS, settings.max_nudges).map((value) => ({
            value,
            label: value
              ? t("chet.personal.times", { count: value })
              : t("chet.personal.noReminders"),
          }))}
          disabled={readOnly || personal.busy}
          ariaLabel={t("chet.personal.reminders")}
          onChange={(value) => save({ max_nudges: value })}
        />
      </div>
      {failed ? (
        <p role="alert" className="text-rose-600 dark:text-rose-300">
          {t("chet.personal.saveFailed")}
        </p>
      ) : null}
    </div>
  );
}
