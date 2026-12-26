import { useTranslation } from "react-i18next";
import { AlertIcon, RefreshIcon } from "../../components/Icons";
import { ClaudeLogo } from "../../components/runtimeLogos/ClaudeLogo";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import { ActorUsageSummary } from "../../components/usage/ActorUsageSummary";
import { useMinuteClock } from "../../hooks/useMinuteClock";
import { primaryUsageReading } from "../../utils/actorUsageLimits";
import { classNames } from "../../utils/classNames";
import { getRuntimeLogoSrc } from "../../utils/runtimeLogos";
import {
  refreshGlobalUsageLimits,
  useGlobalUsageLimits,
  type GlobalUsageProvider,
} from "./useGlobalUsageLimits";

/**
 * 全局各 Runtime 额度条：
 * - statusbar：桌面端 24px 细底栏最左侧横向紧凑展示（已用 + 图标 + 百分比 + 刷新）
 * - sidebar：移动端侧栏抽屉底部紧凑一行展示
 */
export function GlobalUsageBar({
  enabled,
  variant = "statusbar",
}: {
  enabled: boolean;
  variant?: "statusbar" | "sidebar";
}) {
  const { t } = useTranslation("layout");
  const state = useGlobalUsageLimits(enabled);
  useMinuteClock();

  if (!enabled || state.unavailable) return null;
  if (state.providers.length === 0 && !state.refreshing) return null;

  const now = Date.now();
  const isStatusbar = variant === "statusbar";

  return (
    <div
      data-global-usage-bar={variant}
      className={classNames(
        isStatusbar
          ? "inline-flex h-full min-w-0 shrink-0 items-center gap-1.5 text-[11px] leading-none tabular-nums text-[var(--color-text-tertiary)]"
          : "flex w-full shrink-0 flex-wrap items-center gap-x-2.5 gap-y-1 border-t border-[var(--glass-border-subtle)] px-4 py-1.5 text-xs leading-5 tabular-nums text-[var(--color-text-tertiary)]",
      )}
    >
      <span className="shrink-0 opacity-75">{t("usageBar.used")}</span>
      <div className="flex min-w-0 items-center gap-1">
        {state.providers.map((provider) => (
          <ProviderUsagePill
            key={provider.runtime}
            provider={provider}
            now={now}
            compact={isStatusbar}
            refreshing={state.refreshing}
          />
        ))}
      </div>
      <button
        type="button"
        data-global-usage-refresh
        disabled={state.refreshing}
        onClick={() => refreshGlobalUsageLimits()}
        title={t("usageBar.refresh")}
        aria-label={t("usageBar.refresh")}
        className={classNames(
          "inline-flex shrink-0 items-center justify-center rounded transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)] disabled:opacity-50",
          isStatusbar ? "h-4 w-4" : "ml-auto h-5 w-5",
        )}
      >
        <RefreshIcon
          size={isStatusbar ? 11 : 12}
          className={state.refreshing ? "animate-spin" : undefined}
        />
      </button>
    </div>
  );
}

function ProviderUsagePill({
  provider,
  now,
  compact,
  refreshing,
}: {
  provider: GlobalUsageProvider;
  now: number;
  compact: boolean;
  refreshing: boolean;
}) {
  const { t } = useTranslation("layout");
  const reading = primaryUsageReading(provider.usage, now);
  const valueText = provider.error && !reading ? null : reading ? `${reading.percent}%` : "—";
  const toneClass =
    provider.error && !reading
      ? "text-amber-500 dark:text-amber-300"
      : reading?.tone === "reached"
        ? "font-medium text-rose-600 dark:text-rose-300"
        : reading?.tone === "high"
          ? "text-amber-600 dark:text-amber-300"
          : "text-[var(--color-text-secondary)]";

  return (
    <Popover>
      <PopoverTrigger asChild>
        <button
          type="button"
          data-usage-provider={provider.runtime}
          data-usage-tone={reading?.tone ?? (provider.error ? "error" : "stale")}
          aria-label={t("usageBar.itemAria", {
            name: provider.displayName,
            value: valueText ?? t("usageBar.error"),
          })}
          className={classNames(
            "inline-flex shrink-0 items-center gap-1 rounded transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)]",
            compact ? "h-5 px-1" : "px-1.5 py-0.5",
          )}
        >
          <ProviderLogo runtime={provider.runtime} size={compact ? 12 : 14} />
          {valueText !== null ? (
            <span className={toneClass}>{valueText}</span>
          ) : (
            <AlertIcon size={compact ? 11 : 12} className={toneClass} />
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        side="top"
        className="w-[min(18rem,calc(100vw-1rem))] space-y-2 p-3 text-xs leading-5"
        data-usage-provider-details={provider.runtime}
      >
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex min-w-0 items-center gap-1.5 font-semibold text-[var(--color-text-primary)]">
            <ProviderLogo runtime={provider.runtime} size={14} />
            <span className="truncate">{provider.displayName}</span>
          </span>
          <button
            type="button"
            disabled={refreshing}
            onClick={() => refreshGlobalUsageLimits()}
            className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
          >
            <RefreshIcon size={11} className={refreshing ? "animate-spin" : undefined} />
            <span>{t("usageBar.refresh")}</span>
          </button>
        </div>
        {provider.error ? (
          <p className="text-[11px] text-amber-600 dark:text-amber-300">{provider.error}</p>
        ) : null}
        <ActorUsageSummary usage={provider.usage} />
      </PopoverContent>
    </Popover>
  );
}

function ProviderLogo({ runtime, size }: { runtime: string; size: number }) {
  const key = runtime.trim().toLowerCase();
  const dim = { width: size, height: size };
  if (key === "claude") {
    return (
      <ClaudeLogo className={classNames("shrink-0", size <= 12 ? "h-3 w-3" : "h-3.5 w-3.5")} />
    );
  }
  const src = getRuntimeLogoSrc(key);
  if (!src) return null;
  return (
    <img
      src={src}
      alt=""
      aria-hidden="true"
      style={dim}
      className={classNames(
        "shrink-0 object-contain",
        // Codex 为纯黑单色图标，深色主题下反色为浅色线条以融入暗底栏。
        key === "codex" && "dark:invert dark:opacity-90",
      )}
    />
  );
}
