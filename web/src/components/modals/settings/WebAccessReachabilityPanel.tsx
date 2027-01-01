import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { MembershipState, RemoteAccessState, WebAccessSession } from "../../../types";
import { SelectCombobox } from "../../SelectCombobox";
import { copyTextToClipboard } from "../../../utils/copy";
import { SettingsNotice } from "./SettingsKit";
import { ReachMembershipSection } from "./ReachMembershipSection";
import { WebAccessReachabilityActions } from "./WebAccessReachabilityActions";
import type { AccessGoal, ReachabilityAction } from "./webAccessReachabilityModel";
import {
  inputClass,
  labelClass,
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceShellClass,
} from "./types";

interface WebAccessReachabilityPanelProps {
  isDark: boolean;
  reachSectionRef: RefObject<HTMLElement | null>;
  advancedDisclosureRef: RefObject<HTMLDivElement | null>;
  membership: MembershipState | null;
  membershipBusy: boolean;
  membershipError: string;
  membershipPollReady: boolean;
  hasAdminToken: boolean;
  session: WebAccessSession | null;
  reachBusy: boolean;
  reachAction: "starting" | "stopping" | null;
  reachChecking: boolean;
  reachCheckExpired: boolean;
  reachOwned: boolean;
  accessGoal: AccessGoal;
  savedAccessGoal: AccessGoal;
  remoteMethodValue: "manual" | "tailscale";
  publicAccessTokenConfigured: boolean;
  webPort: string;
  webHost: string;
  webPublicUrl: string;
  runningInWsl: boolean;
  primaryReachabilityAction: ReachabilityAction;
  actionHintKey: string;
  saveBusy: boolean;
  applyBusy: boolean;
  startBusy: boolean;
  stopBusy: boolean;
  showAdvanced: boolean;
  isTailscaleProvider: boolean;
  lastApplyError: string | null;
  remoteState: RemoteAccessState | null;
  exposureClass: "local" | "private" | "public";
  effectiveRequireAccessToken: boolean;
  savedWebHost: string;
  savedWebPort: string;
  liveBindingLabel: string | null;
  restartRequired: boolean;
  liveRuntimePresent: boolean;
  desiredLocalUrl: string;
  desiredRemoteUrl: string | null;
  liveLocalUrl: string | null;
  liveRemoteUrl: string | null;
  onCheckReach: () => void;
  onConnectAccount: () => void;
  onPollAccount: () => void;
  onOpenAccount: () => void;
  onCreateAdminToken: () => void;
  onCreateWebLogin: () => Promise<string>;
  onReachOn: () => void;
  onReachOff: () => void;
  onCopied: () => void;
  onCopyFailed: () => void;
  onSelectAccessGoal: (goal: AccessGoal) => void;
  onSelectRemoteMethod: (provider: "manual" | "tailscale") => void;
  onWebPortChange: (value: string) => void;
  onWebPublicUrlChange: (value: string) => void;
  onWebHostChange: (value: string) => void;
  onSaveReachability: () => void;
  onApplyReachability: () => void;
  onToggleAdvanced: () => void;
  onStartTailscale: () => void;
  onStopTailscale: () => void;
}

export function WebAccessReachabilityPanel({
  isDark,
  reachSectionRef,
  advancedDisclosureRef,
  membership,
  membershipBusy,
  membershipError,
  membershipPollReady,
  hasAdminToken,
  session,
  reachBusy,
  reachAction,
  reachChecking,
  reachCheckExpired,
  reachOwned,
  accessGoal,
  savedAccessGoal,
  remoteMethodValue,
  publicAccessTokenConfigured,
  webPort,
  webHost,
  webPublicUrl,
  runningInWsl,
  primaryReachabilityAction,
  actionHintKey,
  saveBusy,
  applyBusy,
  startBusy,
  stopBusy,
  showAdvanced,
  isTailscaleProvider,
  lastApplyError,
  remoteState,
  exposureClass,
  effectiveRequireAccessToken,
  savedWebHost,
  savedWebPort,
  liveBindingLabel,
  restartRequired,
  liveRuntimePresent,
  desiredLocalUrl,
  desiredRemoteUrl,
  liveLocalUrl,
  liveRemoteUrl,
  onCheckReach,
  onConnectAccount,
  onPollAccount,
  onOpenAccount,
  onCreateAdminToken,
  onCreateWebLogin,
  onReachOn,
  onReachOff,
  onCopied,
  onCopyFailed,
  onSelectAccessGoal,
  onSelectRemoteMethod,
  onWebPortChange,
  onWebPublicUrlChange,
  onWebHostChange,
  onSaveReachability,
  onApplyReachability,
  onToggleAdvanced,
  onStartTailscale,
  onStopTailscale,
}: WebAccessReachabilityPanelProps) {
  const { t } = useTranslation("settings");

  return (
    <section ref={reachSectionRef} className={settingsWorkspaceShellClass(isDark)}>
      <div className={settingsWorkspaceHeaderClass(isDark)}>
        <div>
          <h4 className="text-sm font-semibold text-[var(--color-text-primary)]">
            {t("webAccess.reachabilityTitle")}
          </h4>
          <p className="mt-1 text-xs text-[var(--color-text-muted)]">
            {t("webAccess.reachabilityDescription")}
          </p>
        </div>
      </div>

      <div className={settingsWorkspaceBodyClass}>
        <ReachMembershipSection
          membership={membership}
          membershipBusy={membershipBusy}
          membershipError={membershipError}
          membershipPollReady={membershipPollReady}
          hasAdminToken={hasAdminToken || session?.principal_kind === "local"}
          reachBusy={reachBusy}
          reachAction={reachAction}
          reachChecking={reachChecking}
          reachCheckExpired={reachCheckExpired}
          onCheckReach={onCheckReach}
          onConnectAccount={onConnectAccount}
          onPollAccount={onPollAccount}
          onOpenAccount={onOpenAccount}
          onCreateAdminToken={onCreateAdminToken}
          onCreateWebLogin={onCreateWebLogin}
          onReachOn={onReachOn}
          onReachOff={onReachOff}
          onCopied={onCopied}
          onCopyFailed={onCopyFailed}
        />

        <div className={reachOwned ? "hidden" : settingsWorkspacePanelClass(isDark)}>
          <div className="text-xs font-semibold uppercase tracking-wide text-[var(--color-text-muted)]">
            {t("webAccess.accessGoalTitle")}
          </div>
          <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
            {t("webAccess.accessGoalDescription")}
          </div>
          <div className="mt-3 grid gap-2 xl:grid-cols-3">
            {(["local", "lan", "public"] as const).map((goal) => {
              const active = accessGoal === goal;
              const current = savedAccessGoal === goal;
              return (
                <button
                  key={goal}
                  type="button"
                  onClick={() => onSelectAccessGoal(goal)}
                  aria-pressed={active}
                  data-settings-choice={active ? "active" : "inactive"}
                  className={`rounded-xl border px-3 py-3 text-left transition-colors ${
                    active
                      ? "border-emerald-500/35 bg-emerald-500/12"
                      : "border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] hover:bg-[var(--glass-bg-hover)]"
                  }`}
                >
                  <div className="flex items-start justify-between gap-3">
                    <div
                      className="text-sm font-medium text-[var(--color-text-primary)]"
                      data-settings-choice-title
                    >
                      {t(`webAccess.goals.${goal}.title`)}
                    </div>
                    {current ? (
                      <span
                        className="inline-flex rounded-full border border-emerald-500/30 bg-emerald-500/12 px-2 py-0.5 text-xs font-medium text-emerald-600 dark:text-emerald-400"
                        data-settings-choice-saved
                        data-status-tone="ok"
                      >
                        {t("webAccess.goalSelected")}
                      </span>
                    ) : null}
                  </div>
                  <div
                    className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]"
                    data-settings-choice-hint
                  >
                    {t(`webAccess.goals.${goal}.hint`)}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        <div className={reachOwned ? "hidden" : settingsWorkspacePanelClass(isDark)}>
          <div className="flex flex-col gap-2 sm:flex-row sm:items-start sm:justify-between">
            <div>
              <div className="text-xs font-semibold uppercase tracking-wide text-[var(--color-text-muted)]">
                {t("webAccess.selectedGoalTitle")}
              </div>
              <div className="mt-1 text-sm font-medium text-[var(--color-text-primary)]">
                {t(`webAccess.goals.${accessGoal}.title`)}
              </div>
              <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                {t(`webAccess.goals.${accessGoal}.editorHint`)}
              </div>
            </div>
            <div className="inline-flex items-center gap-1 text-xs" data-status-label>
              {accessGoal === "public" && !publicAccessTokenConfigured ? (
                <span
                  aria-hidden="true"
                  data-status-dot="attention"
                  className="h-1.5 w-1.5 flex-none rounded-full"
                />
              ) : null}
              {accessGoal === "public"
                ? publicAccessTokenConfigured
                  ? t("webAccess.publicTokenProtectedBadge")
                  : t("webAccess.publicTokenRequiredBadge")
                : accessGoal === "lan"
                  ? t("webAccess.lanGoalBadge")
                  : t("webAccess.localGoalBadge")}
            </div>
          </div>

          {accessGoal === "local" ? (
            <div className="mt-4 max-w-sm">
              <label className={labelClass()}>{t("webAccess.webPortLabel")}</label>
              <input
                value={webPort}
                onChange={(e) => onWebPortChange(e.target.value)}
                className={inputClass()}
                inputMode="numeric"
                placeholder="8848"
              />
              <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                {t("webAccess.goalPortHintLocal")}
              </div>
            </div>
          ) : null}

          {accessGoal === "lan" ? (
            <>
              <div className="mt-4 grid gap-3 lg:grid-cols-[minmax(0,240px)_minmax(0,240px)]">
                <div>
                  <label className={labelClass()}>{t("webAccess.providerLabel")}</label>
                  <SelectCombobox
                    items={[
                      { value: "manual", label: t("webAccess.providers.manual") },
                      { value: "tailscale", label: t("webAccess.providers.tailscale") },
                    ]}
                    value={remoteMethodValue}
                    onChange={(value) => {
                      onSelectRemoteMethod((value as "manual" | "tailscale") || "manual");
                    }}
                    ariaLabel={t("webAccess.providerLabel")}
                    className={inputClass()}
                  />
                  <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                    {remoteMethodValue === "tailscale"
                      ? t("webAccess.modeHintTailscale")
                      : t("webAccess.remoteMethodLanHint")}
                  </div>
                </div>
                <div>
                  <label className={labelClass()}>{t("webAccess.webPortLabel")}</label>
                  <input
                    value={webPort}
                    onChange={(e) => onWebPortChange(e.target.value)}
                    className={inputClass()}
                    inputMode="numeric"
                    placeholder="8848"
                  />
                  <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                    {t("webAccess.goalPortHintLan")}
                  </div>
                </div>
              </div>
              {remoteMethodValue === "tailscale" ? (
                <div className="mt-3 rounded-lg border border-black/10 bg-[rgb(245,245,245)] px-3 py-3 text-xs leading-6 text-[rgb(35,36,37)] dark:border-white/12 dark:bg-white/[0.08] dark:text-white">
                  <div className="font-medium">{t("webAccess.privateMethodTailscaleTitle")}</div>
                  <div className="mt-1">{t("webAccess.privateMethodTailscaleHint")}</div>
                </div>
              ) : null}
              {runningInWsl ? (
                <SettingsNotice tone="warning" className="mt-3">
                  <div className="font-medium">{t("webAccess.wslHintTitle")}</div>
                  <div className="mt-1">{t("webAccess.wslHintBody")}</div>
                </SettingsNotice>
              ) : null}
            </>
          ) : null}

          {accessGoal === "public" ? (
            <>
              <div className="mt-4">
                <label className={labelClass()}>{t("webAccess.webPublicUrlLabel")}</label>
                <input
                  value={webPublicUrl}
                  onChange={(e) => onWebPublicUrlChange(e.target.value)}
                  className={inputClass()}
                  placeholder="https://example.com/ui/"
                />
                <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.goalPublicUrlHint")}
                </div>
              </div>
              <SettingsNotice
                tone={publicAccessTokenConfigured ? "info" : "warning"}
                className="mt-3"
              >
                <div className="font-medium">
                  {publicAccessTokenConfigured
                    ? t("webAccess.publicTokenProtectedTitle")
                    : t("webAccess.publicTokenRequiredTitle")}
                </div>
                <div className="mt-1">
                  {publicAccessTokenConfigured
                    ? t("webAccess.publicTokenProtectedHint")
                    : t("webAccess.publicTokenRequiredHint")}
                </div>
              </SettingsNotice>
            </>
          ) : null}
        </div>

        {!reachOwned ? (
          <WebAccessReachabilityActions
            action={primaryReachabilityAction}
            actionHint={
              primaryReachabilityAction === "save"
                ? t("webAccess.primaryActionSaveHint")
                : t(actionHintKey)
            }
            draftGoal={accessGoal}
            savedGoal={savedAccessGoal}
            hasAdminToken={hasAdminToken}
            saveBusy={saveBusy}
            applyBusy={applyBusy}
            endpoint={reachOwned ? null : remoteState?.endpoint || null}
            onSave={onSaveReachability}
            onApply={onApplyReachability}
            onCopyEndpoint={async () => {
              const ok = await copyTextToClipboard(remoteState?.endpoint || "");
              if (ok) onCopied();
            }}
          />
        ) : null}

        <div ref={advancedDisclosureRef} className={reachOwned ? "hidden" : "mt-4"}>
          <button
            type="button"
            onClick={onToggleAdvanced}
            className="w-full rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-4 py-3 text-left transition-colors hover:bg-[var(--glass-bg-hover)]"
            aria-expanded={showAdvanced}
          >
            <div className="flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
              <div className="min-w-0">
                <div className="text-sm font-medium text-[var(--color-text-primary)]">
                  {t("webAccess.advancedDisclosureTitle")}
                </div>
                <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.advancedDisclosureHint")}
                </div>
              </div>
              <div className="inline-flex shrink-0 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2.5 py-1 text-xs text-[var(--color-text-secondary)]">
                {showAdvanced ? t("webAccess.hideAdvanced") : t("webAccess.showAdvanced")}
              </div>
            </div>
          </button>
        </div>

        {showAdvanced && !reachOwned ? (
          <div className={settingsWorkspacePanelClass(isDark)}>
            <div>
              <div className="text-xs font-semibold uppercase tracking-wide text-[var(--color-text-muted)]">
                {t("webAccess.advancedTitle")}
              </div>
              <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                {t("webAccess.advancedDescription")}
              </div>
            </div>

            <div className="mt-4 grid gap-3 md:grid-cols-2">
              <div>
                <label className={labelClass()}>{t("webAccess.webHostLabel")}</label>
                <input
                  value={webHost}
                  onChange={(e) => onWebHostChange(e.target.value)}
                  className={inputClass()}
                  placeholder="127.0.0.1"
                />
                <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.webHostHint")}
                </div>
              </div>
              {accessGoal === "public" ? (
                <div>
                  <label className={labelClass()}>{t("webAccess.webPortLabel")}</label>
                  <input
                    value={webPort}
                    onChange={(e) => onWebPortChange(e.target.value)}
                    className={inputClass()}
                    inputMode="numeric"
                    placeholder="8848"
                  />
                  <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                    {t("webAccess.goalPortHintAdvanced")}
                  </div>
                </div>
              ) : null}
            </div>

            {accessGoal === "lan" && isTailscaleProvider ? (
              <div className="mt-4 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 py-3">
                <div className="text-sm font-medium text-[var(--color-text-primary)]">
                  {t("webAccess.tailscaleTitle")}
                </div>
                <div className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.tailscaleDescription")}
                </div>
                <div className="mt-3 flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={onStartTailscale}
                    disabled={startBusy}
                    className={secondaryButtonClass()}
                  >
                    {startBusy ? t("common:loading") : t("webAccess.startTailscale")}
                  </button>
                  <button
                    type="button"
                    onClick={onStopTailscale}
                    disabled={stopBusy || remoteState?.enabled !== true}
                    className={secondaryButtonClass()}
                  >
                    {stopBusy ? t("common:loading") : t("webAccess.stopTailscale")}
                  </button>
                </div>
              </div>
            ) : null}

            {lastApplyError ? (
              <SettingsNotice tone="warning" className="mt-4">
                <div className="font-medium">{t("webAccess.lastApplyErrorTitle")}</div>
                <div className="mt-1 break-words">{lastApplyError}</div>
              </SettingsNotice>
            ) : null}

            <div className="mt-4 grid gap-3 lg:grid-cols-[minmax(0,1fr)_300px]">
              <div className="rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-3">
                <div className="text-xs font-medium text-[var(--color-text-secondary)]">
                  {t("webAccess.reachabilityStatusTitle")}
                </div>
                <div className="mt-2 text-sm text-[var(--color-text-primary)]">
                  {remoteState?.endpoint || t("webAccess.noEndpoint")}
                </div>
                <dl className="mt-3 grid gap-2 text-xs sm:grid-cols-2">
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.requirementLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">
                      {exposureClass === "local"
                        ? t("webAccess.localOnlyPolicy")
                        : effectiveRequireAccessToken
                          ? t("webAccess.required")
                          : t("webAccess.optional")}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.accessTokenPresenceLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">
                      {remoteState?.config?.access_token_configured
                        ? t("webAccess.configured")
                        : t("webAccess.notConfigured")}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.savedBindingLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">{`${savedWebHost}:${savedWebPort}`}</dd>
                  </div>
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.liveBindingLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">
                      {liveBindingLabel || t("webAccess.notReported")}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.applyStateLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">
                      {restartRequired
                        ? t("webAccess.applyStatePending")
                        : liveRuntimePresent
                          ? t("webAccess.applyStateLive")
                          : t("webAccess.notReported")}
                    </dd>
                  </div>
                  <div>
                    <dt className="text-[var(--color-text-muted)]">
                      {t("webAccess.updatedAtLabel")}
                    </dt>
                    <dd className="text-[var(--color-text-primary)]">
                      {remoteState?.updated_at || "-"}
                    </dd>
                  </div>
                </dl>
                <div className="mt-3 grid gap-2 text-xs sm:grid-cols-2">
                  <div>
                    <div className="text-[var(--color-text-muted)]">
                      {t("webAccess.localEntryLabel")}
                    </div>
                    <div className="mt-1 break-all text-[var(--color-text-primary)]">
                      {desiredLocalUrl}
                    </div>
                  </div>
                  {desiredRemoteUrl ? (
                    <div>
                      <div className="text-[var(--color-text-muted)]">
                        {t("webAccess.remoteEntryLabel")}
                      </div>
                      <div className="mt-1 break-all text-[var(--color-text-primary)]">
                        {desiredRemoteUrl}
                      </div>
                    </div>
                  ) : null}
                  {liveLocalUrl ? (
                    <div>
                      <div className="text-[var(--color-text-muted)]">
                        {t("webAccess.liveLocalEntryLabel")}
                      </div>
                      <div className="mt-1 break-all text-[var(--color-text-primary)]">
                        {liveLocalUrl}
                      </div>
                    </div>
                  ) : null}
                  {liveRemoteUrl ? (
                    <div>
                      <div className="text-[var(--color-text-muted)]">
                        {t("webAccess.liveRemoteEntryLabel")}
                      </div>
                      <div className="mt-1 break-all text-[var(--color-text-primary)]">
                        {liveRemoteUrl}
                      </div>
                    </div>
                  ) : null}
                </div>
              </div>

              <div className="rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-3">
                <div className="text-xs font-medium text-[var(--color-text-secondary)]">
                  {t("webAccess.nextStepsTitle")}
                </div>
                <ul className="mt-2 space-y-2 text-xs text-[var(--color-text-secondary)]">
                  {(remoteState?.next_steps || []).length > 0 ? (
                    (remoteState?.next_steps || []).map((step) => <li key={step}>• {step}</li>)
                  ) : (
                    <li>• {t("webAccess.noNextSteps")}</li>
                  )}
                </ul>
              </div>
            </div>
          </div>
        ) : null}
      </div>
    </section>
  );
}
