import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Switch } from "../../components/ui/switch";
import { classNames } from "../../utils/classNames";
import { formatFullTime, formatUntil } from "../../utils/time";

export type Timer = {
  name: string;
  /** When it runs and what it does. */
  detail: string;
  enabled: boolean;
  /** Milliseconds since the epoch, on this page's clock; null when it will not run. */
  nextAt: number | null;
  /** Why an enabled timer does not run now. */
  held?: string;
  error?: string;
};

export function TimerRow({
  timer,
  disabled,
  onToggle,
  onOpen,
  expanded,
  controls,
}: {
  timer: Timer;
  disabled?: boolean;
  onToggle(enabled: boolean): void;
  onOpen(): void;
  /** Set when opening shows the settings right below instead of elsewhere. */
  expanded?: boolean;
  controls?: string;
}) {
  const { t, i18n } = useTranslation("chat");
  const { name, detail, enabled, nextAt, held, error } = timer;
  const next = !enabled
    ? t("timers.off")
    : held ||
      (nextAt === null ? "" : formatUntil(nextAt - Date.now(), i18n?.language) || t("timers.soon"));
  return (
    <li
      className="flex min-w-0 items-center gap-2 rounded-lg pr-2 transition-colors hover:bg-[var(--color-sidebar-item-hover)]"
      data-timer={name}
    >
      <button
        type="button"
        onClick={onOpen}
        aria-label={t("timers.edit", { name })}
        aria-expanded={expanded}
        aria-controls={controls}
        className={classNames(
          "min-w-0 flex-1 rounded-lg px-2.5 py-2 text-left text-xs focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-border-focus)]",
          !enabled && "opacity-60",
        )}
      >
        <span className="flex min-w-0 items-baseline gap-2">
          <span className="flex min-w-0 flex-1 items-center gap-1 text-[13px] text-[var(--color-text-primary)]">
            <span className="truncate">{name}</span>
            {expanded === undefined ? null : (
              <ChevronRight
                size={13}
                aria-hidden="true"
                className={classNames(
                  "shrink-0 text-[var(--color-text-tertiary)] transition-transform motion-reduce:transition-none",
                  expanded && "rotate-90",
                )}
              />
            )}
          </span>
          <span
            className="shrink-0 tabular-nums text-[var(--color-text-secondary)]"
            title={
              enabled && !held && nextAt !== null
                ? formatFullTime(new Date(nextAt).toISOString())
                : undefined
            }
          >
            {next}
          </span>
        </span>
        <span className="mt-0.5 block truncate text-[var(--color-text-tertiary)]" title={detail}>
          {detail}
        </span>
        {error ? (
          <span
            data-status-tone="error"
            className="mt-0.5 line-clamp-2 break-words text-rose-600 dark:text-rose-300"
          >
            {error}
          </span>
        ) : null}
      </button>
      <Switch
        checked={enabled}
        disabled={disabled}
        aria-label={t("timers.toggle", { name })}
        onChange={(event) => onToggle(event.target.checked)}
        className="scale-75 -mx-1"
      />
    </li>
  );
}
