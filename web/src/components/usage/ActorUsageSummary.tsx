import { useTranslation } from "react-i18next";
import type { ActorUsageLimits, ActorUsageWindow } from "../../types";
import { useMinuteClock } from "../../hooks/useMinuteClock";
import { ClockIcon } from "../Icons";
import {
  formatDurationUntil,
  isUsageWindowStale,
  usageBarPercent,
  usageWindowLabel,
} from "../../utils/actorUsageLimits";
import { classNames } from "../../utils/classNames";
import { formatMessageTimestamp, formatTime } from "../../utils/time";

type Variant = "full" | "compact";

/**
 * An Actor's subscription limits as its runtime last reported them. Driven only by the
 * daemon's normalized fields, so every runtime with a provider looks the same; one without
 * a report says so instead of showing an estimate.
 */
export function ActorUsageSummary({
  usage,
  variant = "full",
  className,
}: {
  usage: ActorUsageLimits | null | undefined;
  variant?: Variant;
  className?: string;
}) {
  const { t, i18n } = useTranslation("actors");
  useMinuteClock();
  const now = Date.now();
  const windows = usage?.windows ?? [];
  if (!usage || windows.length === 0) {
    return (
      <p
        data-usage-empty
        className={classNames("text-xs italic text-[var(--color-text-muted)]", className)}
      >
        {t("usageNoData", { defaultValue: "No usage data for this runtime yet" })}
      </p>
    );
  }
  const source = usage.source
    ? t(`usageSource.${usage.source}`, { defaultValue: usage.source })
    : "";
  const formattedTime = formatTime(usage.updated_at, i18n?.language);
  const updated = t("usageUpdated", {
    time: formattedTime,
    defaultValue: `Last reported · ${formattedTime}`,
  });
  const meta = [source, usage.plan].filter(Boolean).join(" · ");
  return (
    <div
      data-usage-summary={variant}
      className={classNames(
        "min-w-0",
        variant === "compact" ? "flex flex-col gap-1.5" : "flex flex-col gap-2.5",
        className,
      )}
    >
      <ul
        className={classNames(
          "min-w-0",
          variant === "compact" ? "flex flex-wrap items-center gap-x-4 gap-y-1.5" : "space-y-2.5",
        )}
      >
        {windows.map((window) => (
          <UsageWindowRow key={window.id} window={window} variant={variant} now={now} />
        ))}
      </ul>
      <div
        data-usage-freshness
        className={classNames(
          "flex flex-wrap items-center gap-x-2 gap-y-1",
          variant === "full" && "justify-between border-t border-[var(--glass-border-subtle)] pt-2",
        )}
        title={meta || undefined}
      >
        <span className="inline-flex items-center gap-1 whitespace-nowrap rounded-md bg-[var(--glass-tab-bg)] px-1.5 py-0.5 text-[0.6875rem] font-medium leading-4 tabular-nums text-[var(--color-text-secondary)]">
          <ClockIcon size={11} aria-hidden="true" className="shrink-0 opacity-80" />
          {updated}
        </span>
        {variant === "full" && meta ? (
          <span className="min-w-0 truncate text-[0.6875rem] leading-4 text-[var(--color-text-tertiary)]">
            {meta}
          </span>
        ) : null}
      </div>
    </div>
  );
}

function UsageWindowRow({
  window,
  variant,
  now,
}: {
  window: ActorUsageWindow;
  variant: Variant;
  now: number;
}) {
  const { t } = useTranslation("actors");
  const label = usageWindowLabel(window);
  const name =
    window.display_label?.trim() || t(label.key, { ...label.values, defaultValue: window.id });
  const stale = isUsageWindowStale(window, now);

  if (stale) {
    const resetLabel = t("usageWindowEnded", { defaultValue: "Reset · waiting for data" });
    if (variant === "compact") {
      return (
        <li
          data-usage-window={window.id}
          data-usage-tone="stale"
          className="flex min-w-0 max-w-full flex-[0_1_auto] items-center gap-1.5 text-xs"
          title={`${name} · ${resetLabel}`}
        >
          <span className="shrink-0 whitespace-nowrap text-[var(--color-text-secondary)]">
            {name}
          </span>
          <span
            data-usage-stale
            className="min-w-0 truncate rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2 py-0.5 text-[0.6875rem] leading-4 text-[var(--color-text-tertiary)]"
          >
            {resetLabel}
          </span>
        </li>
      );
    }
    return (
      <li data-usage-window={window.id} data-usage-tone="stale" className="min-w-0">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="shrink-0 font-medium text-[var(--color-text-primary)]">{name}</span>
          <span
            data-usage-stale
            className="min-w-0 truncate rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2 py-0.5 text-[0.6875rem] leading-4 text-[var(--color-text-tertiary)]"
            title={resetLabel}
          >
            {resetLabel}
          </span>
        </div>
      </li>
    );
  }

  const percent = Math.round(window.used_percent);
  const until = formatDurationUntil(window.resets_at, now);
  const reset =
    window.resets_at && until
      ? t("usageResets", {
          time: formatMessageTimestamp(window.resets_at),
          duration: until,
          defaultValue: `resets ${formatMessageTimestamp(window.resets_at)} (in ${until})`,
        })
      : "";
  const tone = window.reached ? "reached" : percent >= 80 ? "high" : "ok";
  const bar = (
    <span
      className="relative block h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-[var(--glass-tab-bg-hover)]"
      role="meter"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={usageBarPercent(window)}
      aria-label={name}
    >
      <span
        data-usage-bar
        className={classNames(
          "absolute inset-y-0 left-0 rounded-full",
          tone === "reached" && "bg-rose-500 dark:bg-rose-400",
          tone === "high" && "bg-amber-500 dark:bg-amber-300",
          tone === "ok" && "bg-[var(--color-text-secondary)]",
        )}
        style={{ width: `${usageBarPercent(window)}%` }}
      />
    </span>
  );
  const reached = window.reached ? (
    <span
      data-usage-reached
      className="shrink-0 rounded-full bg-rose-500/15 px-1.5 text-[0.6875rem] font-semibold leading-4 text-rose-600 dark:text-rose-300"
    >
      {t("usageLimitReached", { defaultValue: "Limit reached" })}
    </span>
  ) : null;

  if (variant === "compact") {
    const reachedLabel = t("usageLimitReached", { defaultValue: "Limit reached" });
    // One line per window: a reached limit is the red bar and a red, labelled percentage,
    // so the bar keeps its room beside the name.
    return (
      <li
        data-usage-window={window.id}
        data-usage-tone={tone}
        className="flex min-w-[9.5rem] max-w-[16rem] flex-1 items-center gap-2 text-xs"
        title={[name, `${percent}%`, window.reached ? reachedLabel : "", reset]
          .filter(Boolean)
          .join(" · ")}
      >
        <span className="shrink-0 whitespace-nowrap text-[var(--color-text-secondary)]">
          {name}
        </span>
        <span className="flex min-w-[3rem] flex-1 items-center">{bar}</span>
        <span
          data-usage-reached={window.reached || undefined}
          aria-label={window.reached ? `${percent}% · ${reachedLabel}` : undefined}
          className={classNames(
            "shrink-0 font-medium tabular-nums",
            window.reached
              ? "font-semibold text-rose-600 dark:text-rose-300"
              : "text-[var(--color-text-primary)]",
          )}
        >
          {percent}%
        </span>
      </li>
    );
  }
  return (
    <li data-usage-window={window.id} data-usage-tone={tone} className="min-w-0">
      <div className="flex items-baseline justify-between gap-2 text-xs">
        <span className="font-medium text-[var(--color-text-primary)]">{name}</span>
        <span className="flex items-center gap-1.5">
          {reached}
          <span className="font-semibold tabular-nums text-[var(--color-text-primary)]">
            {percent}%
          </span>
        </span>
      </div>
      <div className="mt-1 flex items-center">{bar}</div>
      {reset ? (
        <div className="mt-0.5 text-[0.6875rem] leading-4 text-[var(--color-text-tertiary)]">
          {reset}
        </div>
      ) : null}
    </li>
  );
}
