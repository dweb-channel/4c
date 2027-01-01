import { InfoIcon } from "../../Icons";
import { InfoPopover } from "./InfoPopover";
import { SettingsNotice } from "./SettingsKit";
import { WebAccessSections } from "./WebAccessSections";
import { CreateAccessTokenDialog, RestartRequiredDialog } from "./WebAccessDialogs";
import { WebAccessTokensCard } from "./WebAccessTokensCard";
import { WebAccessReachabilityPanel } from "./WebAccessReachabilityPanel";
import { useWebAccessController } from "./useWebAccessController";
import { lcdStatusTone, statusChipClass, statusDotTone } from "./webAccessTabHelpers";
import {
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceSectionClass,
  settingsWorkspaceShellClass,
} from "./types";

interface WebAccessTabProps {
  isDark: boolean;
  isActive?: boolean;
  focusReach?: boolean;
  onOpenAccount: () => void;
}

export function WebAccessTab({
  isDark,
  isActive = true,
  focusReach = false,
  onOpenAccount,
}: WebAccessTabProps) {
  const c = useWebAccessController(isActive);
  const { t } = c;

  return (
    <div className="space-y-5">
      <div className={settingsWorkspaceShellClass(isDark)}>
        <div className={settingsWorkspaceHeaderClass(isDark)}>
          <div>
            <div className="flex items-center gap-2">
              <h3
                className="text-sm font-semibold text-[var(--color-text-primary)]"
                data-settings-page-title
              >
                {t("webAccess.title")}
              </h3>
              <InfoPopover
                isDark={isDark}
                title={t("webAccess.howItWorksTitle")}
                content={
                  <ul className="space-y-1">
                    <li>• {t("webAccess.howItWorksActivateLogin")}</li>
                    <li>• {t("webAccess.howItWorksAutoLogin")}</li>
                    <li>• {t("webAccess.howItWorksRemotePolicy")}</li>
                  </ul>
                }
                placement="bottom-start"
                maxWidth={320}
              >
                {(getReferenceProps, setReference) => (
                  <button
                    type="button"
                    ref={setReference as never}
                    {...getReferenceProps()}
                    className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] transition-colors"
                    aria-label={t("webAccess.howItWorksTitle")}
                  >
                    <InfoIcon size={14} />
                  </button>
                )}
              </InfoPopover>
            </div>
            <p className="mt-1 text-xs text-[var(--color-text-muted)]">
              {t("webAccess.description")}
            </p>
          </div>
          <button
            type="button"
            onClick={() => void Promise.all([c.load(), c.refreshMembership()])}
            disabled={
              c.busy ||
              c.saveBusy ||
              c.startBusy ||
              c.stopBusy ||
              c.reachBusy ||
              c.createBusy ||
              c.editBusy
            }
            className={secondaryButtonClass("sm")}
          >
            {c.busy ? t("common:loading") : t("webAccess.refresh")}
          </button>
        </div>

        {!window.isSecureContext && (
          <div className={settingsWorkspaceBodyClass}>
            <SettingsNotice tone="warning" role={null} className="break-words">
              {t("webAccess.pwaInsecure")}
            </SettingsNotice>
          </div>
        )}

        {(c.error || c.hint) && (
          <div className={settingsWorkspaceBodyClass}>
            <SettingsNotice
              tone={c.error ? "error" : "info"}
              role={c.error ? "alert" : "status"}
              className="break-words"
            >
              {c.error || c.hint}
            </SettingsNotice>
          </div>
        )}
      </div>

      <WebAccessSections
        isActive={isActive}
        focusReach={focusReach}
        reachSectionRef={c.reachSectionRef}
        tokens={
          <WebAccessTokensCard
            isDark={isDark}
            accessSummary={c.accessSummary}
            canAccessGlobalSettings={c.canAccessGlobalSettings}
            knownAccessTokenCount={c.knownAccessTokenCount}
            busy={c.busy}
            accessTokens={c.accessTokens}
            groups={c.groups}
            editingTokenId={c.editingTokenId}
            editGroups={c.editGroups}
            editBusy={c.editBusy}
            pendingDeleteTokenId={c.pendingDeleteTokenId}
            deleteBusyTokenId={c.deleteBusyTokenId}
            copiedTokenId={c.copiedTokenId}
            onOpenCreateDialog={c.openCreateDialog}
            onStartEdit={c.startEdit}
            onCancelEdit={c.cancelEdit}
            onToggleEditGroup={c.toggleEditGroup}
            onSaveEdit={() => void c.saveEdit()}
            onRevealAndCopy={(tokenId) => void c.revealAndCopy(tokenId)}
            onTogglePendingDelete={c.togglePendingDelete}
            onCancelPendingDelete={() => c.setPendingDeleteTokenId(null)}
            onConfirmDelete={(tokenId) => void c.handleDeleteAccessToken(tokenId)}
          />
        }
      >
        <div className="grid gap-4 lg:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
          <div className={settingsWorkspacePanelClass(isDark)}>
            <div className="text-xs uppercase tracking-wide text-[var(--color-text-muted)]">
              {t("webAccess.cards.reachability")}
            </div>
            <div className="mt-2 inline-flex items-center gap-1 text-xs" data-status-label>
              {statusDotTone(c.reachabilitySummary.tone) ? (
                <span
                  aria-hidden="true"
                  data-status-dot={statusDotTone(c.reachabilitySummary.tone)}
                  className="h-1.5 w-1.5 flex-none rounded-full"
                />
              ) : null}
              {c.reachabilitySummary.label}
            </div>
            <div className="mt-3 text-sm leading-6 text-[var(--color-text-secondary)]">
              {c.reachabilitySummary.detail}
            </div>
          </div>

          <div className={settingsWorkspacePanelClass(isDark)}>
            <div className="text-xs uppercase tracking-wide text-[var(--color-text-muted)]">
              {t("webAccess.cards.accessControl")}
            </div>
            <div className="mt-2 inline-flex items-center gap-1 text-xs" data-status-label>
              {statusDotTone(c.accessSummary.tone) ? (
                <span
                  aria-hidden="true"
                  data-status-dot={statusDotTone(c.accessSummary.tone)}
                  className="h-1.5 w-1.5 flex-none rounded-full"
                />
              ) : null}
              {c.accessSummary.label}
            </div>
            <div className="mt-3 text-sm leading-6 text-[var(--color-text-secondary)]">
              {c.accessSummary.detail}
            </div>

            <div className={`mt-4 ${settingsWorkspaceSectionClass}`}>
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="text-xs uppercase tracking-wide text-[var(--color-text-muted)]">
                    {t("webAccess.currentBrowserTitle")}
                  </div>
                  <div className="mt-1 text-sm font-medium text-[var(--color-text-primary)]">
                    {c.currentBrowserSummary.label}
                  </div>
                  <div className="mt-1 text-xs leading-5 text-[var(--color-text-muted)]">
                    {c.currentBrowserSummary.detail}
                  </div>
                </div>
                {c.loginActive || c.canSignOutCurrentBrowser ? (
                  <InfoPopover
                    isDark={isDark}
                    title={t("webAccess.currentBrowserTitle")}
                    content={
                      <div className="space-y-2">
                        {c.loginActive ? (
                          <div>{t("webAccess.currentBrowserVerifyHint")}</div>
                        ) : null}
                        {c.canSignOutCurrentBrowser ? (
                          <div>{t("webAccess.signOutHint")}</div>
                        ) : null}
                      </div>
                    }
                  >
                    {(getReferenceProps, setReference) => (
                      <button
                        type="button"
                        ref={setReference as never}
                        {...getReferenceProps()}
                        className={`inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full border transition-colors ${statusChipClass(isDark, c.currentBrowserSummary.tone)}`}
                        aria-label={t("webAccess.currentBrowserTitle")}
                        data-status-tone={lcdStatusTone(c.currentBrowserSummary.tone)}
                      >
                        <InfoIcon size={12} />
                      </button>
                    )}
                  </InfoPopover>
                ) : null}
              </div>
              {c.canSignOutCurrentBrowser ? (
                <div className="mt-3 flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => void c.handleSignOut()}
                    disabled={c.signOutBusy}
                    className={secondaryButtonClass()}
                  >
                    {c.signOutBusy ? t("common:loading") : t("webAccess.signOut")}
                  </button>
                </div>
              ) : null}
            </div>
          </div>
        </div>

        <WebAccessReachabilityPanel
          isDark={isDark}
          reachSectionRef={c.reachSectionRef}
          advancedDisclosureRef={c.advancedDisclosureRef}
          membership={c.membership}
          membershipBusy={c.membershipBusy}
          membershipError={c.membershipError}
          membershipPollReady={c.membershipPollReady}
          hasAdminToken={c.hasAdminToken}
          session={c.session}
          reachBusy={c.reachBusy}
          reachAction={c.reachAction}
          reachChecking={c.reachChecking}
          reachCheckExpired={c.reachCheckExpired}
          reachOwned={c.reachOwned}
          accessGoal={c.accessGoal}
          savedAccessGoal={c.savedAccessGoal}
          remoteMethodValue={c.remoteMethodValue}
          publicAccessTokenConfigured={c.publicAccessTokenConfigured}
          webPort={c.webPort}
          webHost={c.webHost}
          webPublicUrl={c.webPublicUrl}
          runningInWsl={c.runningInWsl}
          primaryReachabilityAction={c.primaryReachabilityAction}
          actionHintKey={c.actionHintKey}
          saveBusy={c.saveBusy}
          applyBusy={c.applyBusy}
          startBusy={c.startBusy}
          stopBusy={c.stopBusy}
          showAdvanced={c.showAdvanced}
          isTailscaleProvider={c.isTailscaleProvider}
          lastApplyError={c.lastApplyError}
          remoteState={c.remoteState}
          exposureClass={c.exposureClass}
          effectiveRequireAccessToken={c.effectiveRequireAccessToken}
          savedWebHost={c.savedWebHost}
          savedWebPort={c.savedWebPort}
          liveBindingLabel={c.liveBindingLabel}
          restartRequired={c.restartRequired}
          liveRuntimePresent={c.liveRuntimePresent}
          desiredLocalUrl={c.desiredLocalUrl}
          desiredRemoteUrl={c.desiredRemoteUrl}
          liveLocalUrl={c.liveLocalUrl}
          liveRemoteUrl={c.liveRemoteUrl}
          onCheckReach={c.checkReach}
          onConnectAccount={() => void c.connectMembership()}
          onPollAccount={() => void c.pollMembership().then(() => c.load())}
          onOpenAccount={onOpenAccount}
          onCreateAdminToken={c.openCreateDialog}
          onCreateWebLogin={c.createReachWebLogin}
          onReachOn={() => {
            void c.startReach().then((changed) => {
              if (changed) void c.load();
            });
          }}
          onReachOff={() => {
            void c.stopReach().then((changed) => {
              if (changed) void c.load();
            });
          }}
          onCopied={() => c.pushHint(t("webAccess.copied"))}
          onCopyFailed={() => c.setError(t("common:copyFailed"))}
          onSelectAccessGoal={c.applyAccessGoal}
          onSelectRemoteMethod={(next) => c.setProvider(next)}
          onWebPortChange={c.setWebPort}
          onWebPublicUrlChange={c.handleWebPublicUrlChange}
          onWebHostChange={c.handleWebHostChange}
          onSaveReachability={() => void c.handleSaveReachability()}
          onApplyReachability={() => void c.handleApplyReachability()}
          onToggleAdvanced={c.toggleAdvanced}
          onStartTailscale={() => void c.handleStart()}
          onStopTailscale={() => void c.handleStop()}
        />
      </WebAccessSections>

      <CreateAccessTokenDialog
        open={c.createDialogShown}
        newToken={c.newToken}
        newTokenAutoBound={c.newTokenAutoBound}
        copiedNewToken={c.copiedNewToken}
        userId={c.userId}
        customToken={c.customToken}
        bootstrapToken={c.bootstrapToken}
        isAdmin={c.isAdmin}
        hasAdminToken={c.hasAdminToken}
        knownAccessTokenCount={c.knownAccessTokenCount}
        session={c.session}
        groups={c.groups}
        selectedGroups={c.selectedGroups}
        createBusy={c.createBusy}
        createError={c.createError}
        onClose={c.closeCreateDialog}
        onCopyNewToken={() => void c.copyNewToken()}
        onUserIdChange={c.setUserId}
        onCustomTokenChange={c.setCustomToken}
        onBootstrapTokenChange={c.setBootstrapToken}
        onIsAdminChange={c.setIsAdmin}
        onToggleGroup={c.toggleSelectedGroup}
        onSubmit={() => void c.handleCreateAccessToken()}
      />
      <RestartRequiredDialog
        dialog={c.restartDialog}
        onClose={c.closeRestartDialog}
        onCopied={() => c.pushHint(t("webAccess.copied"))}
      />
    </div>
  );
}
