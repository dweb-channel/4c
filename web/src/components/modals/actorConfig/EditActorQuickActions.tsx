import { useTranslation } from "react-i18next";
import { PlayIcon, RefreshIcon, StopIcon, TrashIcon } from "../../Icons";
import { Button } from "../../ui/button";
import { isRetiredRuntime, type Actor } from "../../../types";

export function EditActorQuickActions({
  actor,
  isRunning,
  runtime,
  disabled,
  onToggleEnabled,
  onRelaunch,
  onRemove,
}: {
  actor?: Actor;
  isRunning: boolean;
  runtime: string;
  disabled: boolean;
  onToggleEnabled?: () => void;
  onRelaunch?: () => void;
  onRemove?: () => void;
}) {
  const { t } = useTranslation(["actors", "common"]);
  const retired = Boolean(actor?.runtime_retired) || isRetiredRuntime(actor?.runtime ?? runtime);
  const showToggle = Boolean(
    onToggleEnabled && (isRunning || (!retired && !actor?.fallback_switching)),
  );
  const showRelaunch = Boolean(onRelaunch && isRunning && !retired);
  const showRemove = Boolean(onRemove);

  if (!showToggle && !showRelaunch && !showRemove) return null;

  return (
    <div
      data-actor-drawer-quick-actions
      className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 py-2.5"
    >
      <div className="flex min-w-0 items-center gap-2 text-xs text-[var(--color-text-secondary)]">
        <span
          aria-hidden="true"
          className={
            isRunning
              ? "h-2 w-2 shrink-0 rounded-full bg-emerald-500 dark:bg-emerald-400"
              : "h-2 w-2 shrink-0 rounded-full bg-[var(--color-text-tertiary)]/55"
          }
        />
        <span className="font-medium text-[var(--color-text-primary)]">
          {isRunning ? t("actors:running") : t("actors:stopped")}
        </span>
        {runtime ? (
          <>
            <span aria-hidden="true" className="opacity-45">
              ·
            </span>
            <span className="truncate font-mono text-[11px]">{runtime}</span>
          </>
        ) : null}
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        {showToggle ? (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={disabled}
            data-actor-drawer-action={isRunning ? "stop" : "launch"}
            onClick={onToggleEnabled}
            className="h-8 gap-1.5 px-2.5 text-xs"
          >
            {isRunning ? (
              <StopIcon size={13} strokeWidth={1.8} aria-hidden="true" />
            ) : (
              <PlayIcon size={13} strokeWidth={1.8} aria-hidden="true" />
            )}
            <span>{isRunning ? t("actors:quit") : t("actors:launch")}</span>
          </Button>
        ) : null}
        {showRelaunch ? (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={disabled}
            data-actor-drawer-action="relaunch"
            onClick={onRelaunch}
            className="h-8 gap-1.5 px-2.5 text-xs"
          >
            <RefreshIcon size={13} strokeWidth={1.8} aria-hidden="true" />
            <span>{t("actors:relaunch")}</span>
          </Button>
        ) : null}
        {showRemove ? (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={disabled}
            data-actor-drawer-action="remove"
            onClick={onRemove}
            className="h-8 gap-1 px-2 text-xs text-rose-600 hover:bg-rose-500/10 hover:text-rose-700 dark:text-rose-400 dark:hover:bg-rose-400/10 dark:hover:text-rose-300"
          >
            <TrashIcon size={13} strokeWidth={1.8} aria-hidden="true" />
            <span>{t("common:remove")}</span>
          </Button>
        ) : null}
      </div>
    </div>
  );
}
