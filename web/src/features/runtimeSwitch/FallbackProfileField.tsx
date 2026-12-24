import { useMemo } from "react";
import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { SelectCombobox, type SelectComboboxItem } from "../../components/SelectCombobox";
import { Button } from "../../components/ui/button";
import {
  runtimeProfileRuntimeLabel,
  runtimeProfileScopeLabel,
} from "../../components/modals/runtimeProfileControlsModel";
import type { Actor, ActorProfile, RuntimeInfo } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import {
  encodeFallbackRuntimeValue,
  fallbackEligibleRuntimes,
  findReusableDefaultFallbackProfile,
  resolveFallbackSelectionRuntime,
} from "./fallbackDefaultProfile";
import {
  fallbackProfileCandidates,
  isActorCurrentlyWorking,
  runtimeDisplayLabel,
} from "./fallbackSwitch";

/**
 * 添加 / 编辑智能体弹窗中的「额度用完时改用」栏：
 * - 直接列出本机已安装且不同于主配置的运行时（保存时自动创建或复用默认 Profile）；
 * - 下方列出已有的其他运行时 Profile，避免重复项；
 * - 无可用项时说清原因和下一步；备用为 AGY 且目录未信任时给出就地提醒与确认入口。
 */
export function FallbackProfileField({
  value,
  primaryRuntime,
  profiles,
  runtimes = [],
  busy,
  error,
  onRetry,
  workspaceTrust,
  onOpenTrustConfirmation,
  trustActionBusy = false,
  onOpenProfilesSettings,
  disabled,
  fallbackActive = false,
  onChange,
}: {
  value: string;
  primaryRuntime: string;
  profiles: ActorProfile[];
  runtimes?: readonly RuntimeInfo[];
  busy: boolean;
  /** Profile 列表加载失败时仅在备用字段内提示并允许重试，不打扰主表单编辑。 */
  error?: string;
  onRetry?: () => void;
  /** 后端只读投影的 AGY 目录信任状态。 */
  workspaceTrust?: Actor["fallback_workspace_trust"];
  /** 已保存成员且目录未信任时，提供直接去终端确认信任的入口。 */
  onOpenTrustConfirmation?: () => void;
  trustActionBusy?: boolean;
  /** 没有可用运行时与 Profile 时，提供前往 Runtime Profile 配置库的直达入口。 */
  onOpenProfilesSettings?: () => void;
  disabled?: boolean;
  fallbackActive?: boolean;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation(["actors", "common"]);
  const eligibleRuntimes = useMemo(
    () => fallbackEligibleRuntimes(runtimes, primaryRuntime),
    [primaryRuntime, runtimes],
  );
  const candidates = useMemo(
    () => fallbackProfileCandidates(profiles, primaryRuntime),
    [primaryRuntime, profiles],
  );
  const selectedProfile = useMemo(
    () => profiles.find((profile) => actorProfileIdentityKey(profile) === value) || null,
    [profiles, value],
  );
  const selectedTargetRuntime = useMemo(
    () => resolveFallbackSelectionRuntime(value, profiles),
    [profiles, value],
  );
  const sameRuntimeConflict = Boolean(
    !fallbackActive &&
    selectedTargetRuntime &&
    primaryRuntime &&
    selectedTargetRuntime === String(primaryRuntime).trim().toLowerCase(),
  );

  // 将每个本机已安装运行时映射到「已存在的可复用默认 Profile」或「保存时创建」项，
  // 并在已有 Profile 分区中去重，避免同一个默认 Profile 出现两次。
  const { items, hasAnyOption } = useMemo(() => {
    const mergedDefaultProfileKeys = new Set<string>();
    const runtimeItems: SelectComboboxItem[] = eligibleRuntimes.map((rt) => {
      const rtName = String(rt.name || "")
        .trim()
        .toLowerCase();
      const label = String(rt.display_name || "").trim() || runtimeDisplayLabel(rtName) || rt.name;
      const reusable = findReusableDefaultFallbackProfile(profiles, rtName);
      if (reusable) {
        const key = actorProfileIdentityKey(reusable);
        mergedDefaultProfileKeys.add(key);
        const customName = String(reusable.name || "").trim();
        return {
          value: key,
          label: customName || label,
          group: t("fallback.groupInstalledRuntimes"),
          groupKey: "installed-runtimes",
          keywords: [rtName, label, customName].filter(Boolean),
        };
      }
      return {
        value: encodeFallbackRuntimeValue(rtName),
        label,
        group: t("fallback.groupInstalledRuntimes"),
        groupKey: "installed-runtimes",
        keywords: [rtName, label].filter(Boolean),
      };
    });

    const profileItems: SelectComboboxItem[] = candidates
      .filter((profile) => !mergedDefaultProfileKeys.has(actorProfileIdentityKey(profile)))
      .map((profile) => ({
        value: actorProfileIdentityKey(profile),
        label: profile.name || profile.id,
        description: `${runtimeProfileScopeLabel(profile, t)} · ${runtimeProfileRuntimeLabel(profile)}`,
        group: t("fallback.groupExistingProfiles"),
        groupKey: "existing-profiles",
        keywords: [profile.id, profile.name || "", profile.runtime].filter(Boolean),
      }));

    const base: SelectComboboxItem[] = [
      { value: "", label: busy ? t("loadingProfiles") : t("fallback.noneOption") },
      ...runtimeItems,
      ...profileItems,
    ];

    // 若已选备用在当前主运行时切换后不在候选中，保留占位让用户感知，不会悄悄丢失。
    if (value && !base.some((item) => item.value === value) && selectedProfile) {
      base.push({
        value,
        label: selectedProfile.name || selectedProfile.id,
        description: runtimeProfileRuntimeLabel(selectedProfile),
      });
    }

    return { items: base, hasAnyOption: runtimeItems.length > 0 || profileItems.length > 0 };
  }, [busy, candidates, eligibleRuntimes, profiles, selectedProfile, t, value]);

  const primaryRuntimeKey = String(primaryRuntime || "")
    .trim()
    .toLowerCase();
  const primaryRuntimeInfo = useMemo(
    () =>
      runtimes.find(
        (item) =>
          String(item.name || "")
            .trim()
            .toLowerCase() === primaryRuntimeKey,
      ) || null,
    [primaryRuntimeKey, runtimes],
  );
  const primaryAutoFallbackUnsupported = Boolean(
    !fallbackActive &&
    Boolean(String(value || "").trim()) &&
    primaryRuntimeKey &&
    runtimes.length > 0 &&
    primaryRuntimeInfo?.supports_auto_fallback !== true,
  );
  const primaryRuntimeLabel =
    String(primaryRuntimeInfo?.display_name || "").trim() ||
    runtimeDisplayLabel(primaryRuntimeKey) ||
    primaryRuntime;

  const trimmedError = String(error || "").trim();
  const showEmptyGuidance = !busy && !trimmedError && !hasAnyOption && !value && !fallbackActive;
  const showAgyUntrusted =
    !fallbackActive &&
    !sameRuntimeConflict &&
    selectedTargetRuntime === "antigravity" &&
    workspaceTrust === "untrusted";

  return (
    <div className="space-y-1.5" data-fallback-profile-field>
      <div className="flex items-center justify-between gap-2">
        <label className="text-xs font-medium text-[var(--color-text-muted)]">
          {t("fallback.fieldLabel")}
        </label>
      </div>
      <SelectCombobox
        className="w-full min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-lg border px-3 py-2 text-sm glass-input text-[var(--color-text-primary)]"
        value={value}
        onChange={onChange}
        disabled={busy || disabled || fallbackActive}
        ariaLabel={t("fallback.fieldLabel")}
        searchPlaceholder={t("common:search")}
        items={items}
        searchable
      />
      {primaryAutoFallbackUnsupported && !showEmptyGuidance ? (
        <p data-fallback-manual-only-hint className="text-xs text-[var(--color-text-tertiary)]">
          {t("fallback.manualOnlyHint", { runtime: primaryRuntimeLabel })}
        </p>
      ) : null}
      {showEmptyGuidance ? (
        <div
          data-fallback-empty-guidance
          className="flex flex-wrap items-center justify-between gap-2 text-xs text-[var(--color-text-tertiary)]"
        >
          <span className="min-w-0 flex-1">{t("fallback.noEligibleProfiles")}</span>
          {onOpenProfilesSettings ? (
            <button
              type="button"
              data-fallback-open-profiles
              onClick={onOpenProfilesSettings}
              className="shrink-0 font-medium text-[var(--color-text-secondary)] underline underline-offset-2 hover:text-[var(--color-text-primary)]"
            >
              {t("fallback.openProfilesSettings")}
            </button>
          ) : null}
        </div>
      ) : null}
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
      {showAgyUntrusted ? (
        <div
          data-fallback-agy-untrusted
          className="flex flex-wrap items-center justify-between gap-2 text-xs text-amber-700 dark:text-amber-300"
        >
          <span className="min-w-0 flex-1">
            {t("fallback.agyUntrustedHint")}
            {!onOpenTrustConfirmation ? ` ${t("fallback.agyUntrustedSaveFirstHint")}` : ""}
          </span>
          {onOpenTrustConfirmation ? (
            <button
              type="button"
              disabled={trustActionBusy}
              data-fallback-agy-trust-action
              onClick={onOpenTrustConfirmation}
              className="shrink-0 font-medium underline underline-offset-2 hover:opacity-80 disabled:opacity-50"
            >
              {trustActionBusy ? t("fallback.switching") : t("fallback.agyUntrustedAction")}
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
  const { t } = useTranslation(["actors", "common"]);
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
