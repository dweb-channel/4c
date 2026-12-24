import { useMemo } from "react";
import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { SelectCombobox } from "../../components/SelectCombobox";
import { Button } from "../../components/ui/button";
import {
  runtimeProfileRuntimeLabel,
  runtimeProfileScopeLabel,
} from "../../components/modals/runtimeProfileControlsModel";
import type { Actor, ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import {
  fallbackProfileCandidates,
  isActorCurrentlyWorking,
  runtimeDisplayLabel,
} from "./fallbackSwitch";

/**
 * 添加 / 编辑智能体弹窗中的「备用配置（可选）」行：
 * - 自动排除与当前主配置相同 runtime 的 Profile，避免同运行时会话冲突；
 * - 平时未配置时保持安静的一行；备用激活时禁用编辑。
 */
export function FallbackProfileField({
  value,
  primaryRuntime,
  profiles,
  busy,
  error,
  onRetry,
  disabled,
  fallbackActive = false,
  onChange,
}: {
  value: string;
  primaryRuntime: string;
  profiles: ActorProfile[];
  busy: boolean;
  /** Profile 列表加载失败时仅在备用字段内提示并允许重试，不打扰主表单编辑。 */
  error?: string;
  onRetry?: () => void;
  disabled?: boolean;
  fallbackActive?: boolean;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation("actors");
  const candidates = useMemo(
    () => fallbackProfileCandidates(profiles, primaryRuntime),
    [primaryRuntime, profiles],
  );
  // 若已选备用在当前主运行时切换后已不在候选中，保留只读占位让用户感知，不会悄悄丢失。
  const selectedProfile = useMemo(
    () => profiles.find((profile) => actorProfileIdentityKey(profile) === value) || null,
    [profiles, value],
  );
  const sameRuntimeConflict = Boolean(
    !fallbackActive &&
    selectedProfile &&
    primaryRuntime &&
    String(selectedProfile.runtime || "").toLowerCase() === primaryRuntime.toLowerCase(),
  );

  const items = useMemo(() => {
    const base = [
      { value: "", label: busy ? t("loadingProfiles") : t("fallback.noneOption") },
      ...candidates.map((profile) => ({
        value: actorProfileIdentityKey(profile),
        label: `${profile.name || profile.id} · ${runtimeProfileScopeLabel(profile, t)} · ${runtimeProfileRuntimeLabel(profile)}`,
      })),
    ];
    if (
      value &&
      !candidates.some((profile) => actorProfileIdentityKey(profile) === value) &&
      selectedProfile
    ) {
      base.push({
        value,
        label: `${selectedProfile.name || selectedProfile.id} · ${runtimeProfileRuntimeLabel(selectedProfile)}`,
      });
    }
    return base;
  }, [busy, candidates, selectedProfile, t, value]);

  const trimmedError = String(error || "").trim();

  return (
    <div className="space-y-1.5" data-fallback-profile-field>
      <div className="flex items-center justify-between gap-2">
        <label className="text-xs font-medium text-[var(--color-text-muted)]">
          {t("fallback.fieldLabel")}
        </label>
        {!busy && !trimmedError && candidates.length === 0 && !value ? (
          <span className="text-[11px] text-[var(--color-text-tertiary)]">
            {t("fallback.noEligibleProfiles")}
          </span>
        ) : null}
      </div>
      <SelectCombobox
        className="w-full min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-lg border px-3 py-2 text-sm glass-input text-[var(--color-text-primary)]"
        value={value}
        onChange={onChange}
        disabled={busy || disabled || fallbackActive}
        ariaLabel={t("fallback.fieldLabel")}
        items={items}
        searchable
      />
      {!busy && trimmedError && !fallbackActive ? (
        <div
          role="alert"
          data-fallback-profiles-error
          className="flex flex-wrap items-center justify-between gap-2 text-xs text-amber-700 dark:text-amber-300"
        >
          <span className="min-w-0 flex-1">{trimmedError}</span>
          {onRetry ? (
            <button
              type="button"
              data-fallback-profiles-retry
              onClick={onRetry}
              className="shrink-0 font-medium underline underline-offset-2 hover:opacity-80"
            >
              {t("fallback.retryStart")}
            </button>
          ) : null}
        </div>
      ) : null}
      {sameRuntimeConflict ? (
        <p
          role="alert"
          data-fallback-same-runtime-warning
          className="text-xs text-amber-700 dark:text-amber-300"
        >
          {t("fallback.errors.sameRuntime")}
        </p>
      ) : null}
    </div>
  );
}

/**
 * 编辑智能体弹窗备用态的运行配置行：
 * 去掉整排灰控件与重复外框，与下方表单标签严格左对齐，只回答两件事：
 * 现在用的是哪个备用配置、点哪里切回主配置。
 */
export function FallbackActiveEditNotice({
  actor,
  fallbackProfileName,
  switching,
  primaryUnavailable = false,
  onRestorePrimary,
  onChooseNewRuntime,
}: {
  actor: Actor;
  fallbackProfileName?: string;
  switching: boolean;
  /** 原主配置 Profile 已不存在时提供永久重选运行配置的逃生出口，避免死路。 */
  primaryUnavailable?: boolean;
  onRestorePrimary: () => void;
  onChooseNewRuntime?: () => void;
}) {
  const { t } = useTranslation("actors");
  if (!actor.fallback_active) return null;
  const primaryLabel = runtimeDisplayLabel(actor.primary_runtime);
  const currentFallbackName =
    String(fallbackProfileName || "").trim() || runtimeDisplayLabel(actor.runtime);
  const working = isActorCurrentlyWorking(actor);

  return (
    <div
      data-fallback-active-notice
      className="flex flex-wrap items-start justify-between gap-3 py-0.5"
    >
      <div className="min-w-0 flex-1 space-y-1">
        <div className="text-sm font-medium text-[var(--color-text-primary)]">
          {t("fallback.usingFallbackNamed", { name: currentFallbackName })}
        </div>
        <div className="text-xs text-[var(--color-text-tertiary)]">
          {primaryUnavailable
            ? t("fallback.errors.primaryUnavailable")
            : t("fallback.activeReadOnlyHint")}
        </div>
      </div>
      <div className="flex shrink-0 flex-col items-end gap-1">
        {primaryUnavailable && onChooseNewRuntime ? (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            data-fallback-rechoose-runtime
            onClick={onChooseNewRuntime}
          >
            {t("fallback.rechooseRuntime")}
          </Button>
        ) : (
          <Button
            type="button"
            variant="secondary"
            size="sm"
            disabled={switching}
            data-fallback-restore-primary
            onClick={onRestorePrimary}
          >
            {switching ? (
              <Loader2 size={13} className="mr-1.5 animate-spin" aria-hidden="true" />
            ) : null}
            {switching
              ? t("fallback.switching")
              : primaryLabel
                ? t("fallback.restorePrimaryNamed", { name: primaryLabel })
                : t("fallback.restorePrimary")}
          </Button>
        )}
        {working && !primaryUnavailable ? (
          <span
            data-fallback-interrupt-hint
            className="text-[11px] text-[var(--color-text-tertiary)]"
          >
            {t("fallback.interruptsCurrentTurn")}
          </span>
        ) : null}
      </div>
    </div>
  );
}
