import { useEffect, useState } from "react";
import { ArrowLeftRight, Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import type { Actor } from "../../types";
import { classNames } from "../../utils/classNames";
import {
  actorHasFallbackProfile,
  describeFallbackHeaderStatus,
  hasReachedUsageLimit,
  isActorCurrentlyWorking,
  runtimeDisplayLabel,
} from "./fallbackSwitch";

/**
 * 成员处于备用运行时展示的轻标记（终端展开顶栏 / 紧凑顶栏共用）。
 */
export function ActorFallbackBadge({
  actor,
  className,
}: {
  actor: Pick<
    Actor,
    | "fallback_active"
    | "primary_runtime"
    | "fallback_trigger"
    | "fallback_reason"
    | "fallback_resets_at"
    | "fallback_primary_recovered"
  >;
  className?: string;
}) {
  const { t, i18n } = useTranslation("actors");
  if (!actor.fallback_active) return null;
  const primaryLabel = runtimeDisplayLabel(actor.primary_runtime);
  const status = describeFallbackHeaderStatus(actor, (key, params) => t(key, params), {
    locale: i18n?.resolvedLanguage || i18n?.language,
  });
  const title =
    status?.text ||
    (primaryLabel
      ? t("fallback.activeBadgeTooltip", { primary: primaryLabel })
      : t("fallback.activeBadge"));
  const recovered = Boolean(status?.recovered);
  return (
    <span
      data-actor-fallback-badge
      title={title}
      className={classNames(
        "inline-flex shrink-0 items-center rounded-md border px-1.5 py-0.5 text-[10px] font-medium leading-4 transition-colors duration-200 motion-reduce:transition-none",
        recovered
          ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-700 dark:border-emerald-400/30 dark:bg-emerald-400/14 dark:text-emerald-300"
          : "border-sky-500/30 bg-sky-500/12 text-sky-700 dark:border-sky-400/30 dark:bg-sky-400/14 dark:text-sky-300",
        className,
      )}
    >
      {t("fallback.activeBadge")}
    </span>
  );
}

/**
 * 自动切换备用后的原因与恢复状态轻提示：
 * - 仅自动切换或主配置已恢复时展示（手动切换不显示额度原因）；
 * - 恢复后在同一位置平滑切换为可切回提醒，不弹窗、不跳高。
 */
export function ActorFallbackStatusPill({
  actor,
  compact = false,
  className,
}: {
  actor: Pick<
    Actor,
    | "fallback_active"
    | "primary_runtime"
    | "fallback_trigger"
    | "fallback_reason"
    | "fallback_resets_at"
    | "fallback_primary_recovered"
  >;
  compact?: boolean;
  className?: string;
}) {
  const { t, i18n } = useTranslation("actors");
  const status = describeFallbackHeaderStatus(actor, (key, params) => t(key, params), {
    locale: i18n?.resolvedLanguage || i18n?.language,
  });
  if (!status) return null;

  const toneClass =
    status.tone === "emerald"
      ? "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/25 dark:bg-emerald-400/12 dark:text-emerald-300"
      : status.tone === "amber"
        ? "border-amber-500/25 bg-amber-500/10 text-amber-800 dark:border-amber-400/25 dark:bg-amber-400/12 dark:text-amber-200"
        : "border-sky-500/25 bg-sky-500/8 text-sky-700 dark:border-sky-400/25 dark:bg-sky-400/10 dark:text-sky-300";

  return (
    <span
      data-actor-fallback-status={status.recovered ? "recovered" : "auto"}
      title={status.text}
      className={classNames(
        "fallback-settle inline-flex items-center rounded-md border font-medium transition-colors duration-200 motion-reduce:transition-none",
        compact
          ? "shrink-0 whitespace-nowrap px-1.5 py-0.5 text-[10px] leading-4"
          : "min-w-0 max-w-full truncate px-2.5 py-1 text-xs leading-4",
        toneClass,
        className,
      )}
    >
      <span className={compact ? "whitespace-nowrap" : "truncate"}>
        {compact ? status.compactText : status.text}
      </span>
    </span>
  );
}

/**
 * 终端顶栏的一键备用切换轻按钮：
 * - 备用运行中：宽顶栏常显「切回主配置」，主配置额度已恢复时窄顶栏与手机端也外露「切回」；
 * - 主配置运行中且额度触顶（reached）：宽顶栏、窄顶栏与手机端均外露琥珀色「切至备用」按钮；
 * - 切换进行中（手动点击或后端 fallback_switching）展示明确过程文案（如「正在换成 AGY…」）；
 * - 成员正在工作（working）时明确提示「会中断当前这一轮」，不弹危险确认框。
 */
export function ActorFallbackActionButton({
  actor,
  fallbackProfileName,
  busy,
  switchingLabel,
  readOnly,
  alwaysShowWhenConfigured = false,
  compact = false,
  onSwitch,
  className,
}: {
  actor: Actor;
  fallbackProfileName?: string;
  busy: boolean;
  /** 切换进行中的具体过程文案（如「正在换成 AGY…」）。 */
  switchingLabel?: string;
  readOnly?: boolean;
  /** 默认在备用态或额度触顶时外露；也可按需在宽顶栏常显。 */
  alwaysShowWhenConfigured?: boolean;
  /** 紧凑模式（用于窄分屏与手机端顶栏，在额度触顶、已恢复或切换中时直达操作且不挤占标题区）。 */
  compact?: boolean;
  onSwitch: (active: boolean) => void;
  className?: string;
}) {
  const { t } = useTranslation("actors");
  if (readOnly) return null;
  const active = Boolean(actor.fallback_active);
  const switching = busy || Boolean(actor.fallback_switching);
  const configured = actorHasFallbackProfile(actor);
  const limitReached = !active && configured && hasReachedUsageLimit(actor);
  const recovered =
    active &&
    Boolean(actor.fallback_primary_recovered) &&
    actor.fallback_reason !== "billing_error";
  if (!active && !limitReached && !switching && !(alwaysShowWhenConfigured && configured)) {
    return null;
  }
  // 紧凑顶栏只在主配置额度触顶、主配置额度已恢复可切回、或正在切换中时外露直达按钮，其余收进快捷菜单。
  if (compact && !limitReached && !recovered && !switching) return null;

  const working = isActorCurrentlyWorking(actor);
  const primaryLabel = runtimeDisplayLabel(actor.primary_runtime);
  const targetLabel = compact
    ? active
      ? t("fallback.restoreShort")
      : t("fallback.switchToFallback")
    : active
      ? primaryLabel
        ? t("fallback.restorePrimaryNamed", { name: primaryLabel })
        : t("fallback.restorePrimary")
      : fallbackProfileName
        ? t("fallback.switchToFallbackNamed", { name: fallbackProfileName })
        : t("fallback.switchToFallback");
  const busyText = compact
    ? t("fallback.switching")
    : switchingLabel ||
      (active
        ? primaryLabel
          ? t("fallback.restoringPrimary", { name: primaryLabel })
          : t("fallback.switching")
        : fallbackProfileName
          ? t("fallback.switchingTo", { name: fallbackProfileName })
          : t("fallback.switchingToFallback"));
  const title = switching
    ? busyText
    : working
      ? `${targetLabel} · ${t("fallback.interruptsCurrentTurn")}`
      : targetLabel;

  return (
    <div
      className={classNames("inline-flex shrink-0 items-center gap-1.5", className)}
      data-actor-fallback-action
    >
      <button
        type="button"
        disabled={switching}
        data-lcd-key
        data-actor-fallback-trigger={active ? "restore" : "activate"}
        title={title}
        aria-label={title}
        onClick={() => onSwitch(!active)}
        className={classNames(
          "inline-flex h-7 shrink-0 items-center gap-1 rounded-md border text-xs font-medium transition-[background-color,border-color,color,opacity] duration-200 ease-out motion-reduce:transition-none disabled:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-border-focus)]",
          compact ? "px-2" : "gap-1.5 px-2.5",
          recovered
            ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-800 hover:bg-emerald-500/20 dark:border-emerald-400/35 dark:bg-emerald-400/14 dark:text-emerald-200"
            : active
              ? "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg-hover)]"
              : limitReached
                ? "border-amber-500/35 bg-amber-500/12 text-amber-800 hover:bg-amber-500/20 dark:text-amber-200"
                : "border-[var(--glass-border-subtle)] bg-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
        )}
      >
        {switching ? (
          <Loader2 size={13} aria-hidden="true" className="shrink-0 animate-spin" />
        ) : (
          <ArrowLeftRight size={13} aria-hidden="true" className="shrink-0" />
        )}
        <span className={compact ? "whitespace-nowrap" : "truncate max-w-[12rem]"}>
          {switching ? busyText : targetLabel}
        </span>
      </button>
      {!compact && working && !switching ? (
        <span
          data-fallback-interrupt-hint
          className="hidden whitespace-nowrap text-[11px] text-[var(--color-text-tertiary)] md:inline"
        >
          {t("fallback.interruptsCurrentTurn")}
        </span>
      ) : null}
    </div>
  );
}

/** 终端顶栏下方的备用切换失败/启动异常提示条（紧贴当事成员，可附带恢复/重试、原始详情与关闭）。 */
export function ActorFallbackErrorBanner({
  error,
  detail,
  tone = "error",
  actionLabel,
  onAction,
  onDismiss,
}: {
  error: string;
  /** 可选原始错误详情，默认折叠，点「查看详情」后展开，保持主行简短说人话。 */
  detail?: string;
  tone?: "error" | "warning";
  actionLabel?: string;
  onAction?: () => void;
  onDismiss?: () => void;
}) {
  const { t } = useTranslation(["actors", "common"]);
  const [detailsOpen, setDetailsOpen] = useState(false);

  useEffect(() => {
    setDetailsOpen(false);
  }, [error, detail]);

  if (!error) return null;
  const trimmedDetail = String(detail || "").trim();
  return (
    <div
      data-actor-fallback-error
      className="fallback-banner-enter shrink-0 border-b border-[var(--glass-border-subtle)] px-4 py-2"
    >
      <SettingsNotice tone={tone} role="alert">
        <div className="w-full min-w-0 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="min-w-0 flex-1">{error}</span>
            <div className="flex shrink-0 items-center gap-2">
              {actionLabel && onAction ? (
                <button
                  type="button"
                  data-actor-fallback-error-action
                  onClick={onAction}
                  className="inline-flex h-6 items-center rounded-md border border-current/25 px-2 text-xs font-medium transition-opacity hover:opacity-85"
                >
                  {actionLabel}
                </button>
              ) : null}
              {trimmedDetail ? (
                <button
                  type="button"
                  data-actor-fallback-error-details-toggle
                  aria-expanded={detailsOpen}
                  onClick={() => setDetailsOpen((open) => !open)}
                  className="inline-flex h-6 items-center rounded-md px-1.5 text-xs opacity-80 transition-opacity hover:opacity-100"
                >
                  {detailsOpen
                    ? t("actors:fallback.hideDetails")
                    : t("actors:fallback.viewDetails")}
                </button>
              ) : null}
              {onDismiss ? (
                <button
                  type="button"
                  onClick={onDismiss}
                  aria-label={t("common:close")}
                  className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded opacity-70 transition-opacity hover:opacity-100"
                >
                  <X size={13} aria-hidden="true" />
                </button>
              ) : null}
            </div>
          </div>
          {trimmedDetail && detailsOpen ? (
            <pre
              data-actor-fallback-error-detail
              className="fallback-banner-enter max-h-28 overflow-auto whitespace-pre-wrap break-words rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-2.5 py-2 font-mono text-[11px] leading-relaxed text-[var(--color-text-secondary)]"
            >
              {trimmedDetail}
            </pre>
          ) : null}
        </div>
      </SettingsNotice>
    </div>
  );
}

/**
 * 终端主区在备用切换/自动切换进行中的过程态占位：
 * 成员切换中途会短暂停止，避免闪出「智能体未运行 / 启动智能体」误导用户点击启动。
 */
export function ActorFallbackTransitionPanel({
  label,
  compact = false,
}: {
  label: string;
  compact?: boolean;
}) {
  return (
    <div
      role="status"
      aria-live="polite"
      data-actor-fallback-transition-panel
      className={classNames(
        "fallback-settle flex h-full w-full flex-col items-center justify-center text-center text-[var(--color-text-secondary)]",
        compact ? "gap-2 p-4 text-xs" : "gap-3 p-8 text-sm",
      )}
    >
      <Loader2
        size={compact ? 20 : 28}
        aria-hidden="true"
        className="animate-spin text-sky-600 motion-reduce:animate-none dark:text-sky-400"
      />
      <div className="font-medium text-[var(--color-text-primary)]">{label}</div>
    </div>
  );
}
