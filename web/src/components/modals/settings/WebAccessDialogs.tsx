import { useTranslation } from "react-i18next";
import type { GroupMeta, WebAccessSession } from "../../../types";
import { BodyPortal } from "../../ui/BodyPortal";
import { useScrimEntry } from "../../ui/useScrimEntry";
import { useModalA11y } from "../../../hooks/useModalA11y";
import { copyTextToClipboard } from "../../../utils/copy";
import { SettingsNotice } from "./SettingsKit";
import {
  inputClass,
  labelClass,
  preClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsDialogBodyClass,
  settingsDialogFooterClass,
  settingsDialogHeaderClass,
} from "./types";
import type { RestartDialogState } from "./webAccessTabHelpers";

interface CreateAccessTokenDialogProps {
  open: boolean;
  newToken: string | null;
  newTokenAutoBound: boolean;
  copiedNewToken: boolean;
  userId: string;
  customToken: string;
  bootstrapToken: string;
  isAdmin: boolean;
  hasAdminToken: boolean;
  knownAccessTokenCount: number;
  session: WebAccessSession | null;
  groups: GroupMeta[];
  selectedGroups: Set<string>;
  createBusy: boolean;
  createError: string;
  onClose: () => void;
  onCopyNewToken: () => void;
  onUserIdChange: (value: string) => void;
  onCustomTokenChange: (value: string) => void;
  onBootstrapTokenChange: (value: string) => void;
  onIsAdminChange: (value: boolean) => void;
  onToggleGroup: (groupId: string, checked: boolean) => void;
  onSubmit: () => void;
}

export function CreateAccessTokenDialog({
  open,
  newToken,
  newTokenAutoBound,
  copiedNewToken,
  userId,
  customToken,
  bootstrapToken,
  isAdmin,
  hasAdminToken,
  knownAccessTokenCount,
  session,
  groups,
  selectedGroups,
  createBusy,
  createError,
  onClose,
  onCopyNewToken,
  onUserIdChange,
  onCustomTokenChange,
  onBootstrapTokenChange,
  onIsAdminChange,
  onToggleGroup,
  onSubmit,
}: CreateAccessTokenDialogProps) {
  const { t } = useTranslation("settings");
  const { modalRef } = useModalA11y(open, onClose);
  const scrimRef = useScrimEntry<HTMLButtonElement>(open);

  if (!open) return null;

  return (
    <BodyPortal>
      <div className="fixed inset-0 z-[1000] flex items-center justify-center p-4 sm:p-6">
        <button
          ref={scrimRef}
          type="button"
          aria-label={t("webAccess.close")}
          onClick={onClose}
          className="absolute inset-0 glass-overlay"
        />
        <div
          ref={modalRef}
          role="dialog"
          aria-modal="true"
          aria-label={newToken ? t("webAccess.newTokenTitle") : t("webAccess.createAccessToken")}
          className="glass-modal relative z-[1001] flex max-h-[calc(100dvh-2rem)] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] shadow-2xl text-[var(--color-text-primary)]"
        >
          <div className={settingsDialogHeaderClass}>
            <div>
              <h5 className={`text-base font-semibold text-[var(--color-text-primary)]`}>
                {newToken ? t("webAccess.newTokenTitle") : t("webAccess.createAccessToken")}
              </h5>
              <p className={`mt-1 text-xs leading-6 text-[var(--color-text-muted)]`}>
                {newToken ? t("webAccess.newTokenHint") : t("webAccess.accessControlDescription")}
              </p>
            </div>
            <button
              type="button"
              onClick={onClose}
              className={`${secondaryButtonClass("sm")} ml-auto`}
            >
              {t("webAccess.close")}
            </button>
          </div>

          {newToken ? (
            <>
              <div className={`${settingsDialogBodyClass} space-y-5`}>
                <div className="space-y-3">
                  <div
                    className="break-all rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-3 py-3 text-xs font-mono"
                    data-settings-code
                  >
                    {newToken}
                  </div>
                  <SettingsNotice>
                    <div>
                      {newTokenAutoBound
                        ? t("webAccess.newTokenAutoLoginHint")
                        : t("webAccess.newTokenNoAutoLoginHint")}
                    </div>
                    <div>{t("webAccess.newTokenVerifyHint")}</div>
                  </SettingsNotice>
                </div>
              </div>
              <div className={settingsDialogFooterClass}>
                <button
                  type="button"
                  onClick={onCopyNewToken}
                  className={primaryButtonClass(false)}
                >
                  {copiedNewToken ? t("webAccess.copied") : t("webAccess.copyToken")}
                </button>
                <button type="button" onClick={onClose} className={secondaryButtonClass()}>
                  {t("webAccess.close")}
                </button>
              </div>
            </>
          ) : (
            <>
              <div className={`${settingsDialogBodyClass} space-y-4`}>
                <div className="grid gap-3 lg:grid-cols-2">
                  <div className="space-y-3">
                    <div>
                      <label className={labelClass()}>{t("webAccess.userIdLabel")}</label>
                      <input
                        value={userId}
                        onChange={(e) => onUserIdChange(e.target.value)}
                        className={inputClass()}
                        placeholder={t("webAccess.userIdPlaceholder")}
                      />
                    </div>

                    <div>
                      <label className={labelClass()}>{t("webAccess.customTokenLabel")}</label>
                      <input
                        value={customToken}
                        onChange={(e) => onCustomTokenChange(e.target.value)}
                        className={inputClass()}
                        placeholder={t("webAccess.customTokenPlaceholder")}
                      />
                    </div>
                    {session?.principal_kind !== "local" &&
                    (session?.bootstrap_required || knownAccessTokenCount === 0) ? (
                      <div>
                        <label className={labelClass()}>{t("webAccess.bootstrapTokenLabel")}</label>
                        <input
                          value={bootstrapToken}
                          onChange={(e) => onBootstrapTokenChange(e.target.value)}
                          className={inputClass()}
                          placeholder={t("webAccess.bootstrapTokenPlaceholder")}
                          autoComplete="one-time-code"
                        />
                        <div className={`mt-1 text-xs text-[var(--color-text-muted)]`}>
                          {t("webAccess.bootstrapTokenHint")}
                        </div>
                      </div>
                    ) : null}
                  </div>

                  <div className="space-y-3">
                    <label
                      className={`flex items-start gap-3 rounded-lg border px-3 py-3 border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)]`}
                    >
                      <input
                        type="checkbox"
                        checked={!hasAdminToken || isAdmin}
                        onChange={(e) => onIsAdminChange(e.target.checked)}
                        disabled={!hasAdminToken}
                        className="mt-1"
                      />
                      <div>
                        <div className={`text-sm font-medium text-[var(--color-text-primary)]`}>
                          {t("webAccess.adminTokenLabel")}
                        </div>
                        <div className={`mt-1 text-xs text-[var(--color-text-muted)]`}>
                          {!hasAdminToken
                            ? t("webAccess.firstTokenAdminHint")
                            : t("webAccess.adminTokenHint")}
                        </div>
                      </div>
                    </label>
                  </div>
                </div>

                {hasAdminToken && !isAdmin ? (
                  <div
                    className={`mt-4 rounded-lg border p-3 border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)]`}
                  >
                    <div className="flex flex-col gap-1">
                      <div className={`text-sm font-medium text-[var(--color-text-primary)]`}>
                        {t("webAccess.groupScopeTitle")}
                      </div>
                      <div className={`text-xs text-[var(--color-text-muted)]`}>
                        {t("webAccess.scopedTokenGroupsHint")}
                      </div>
                    </div>
                    <div className="mt-3 max-h-44 overflow-y-auto scrollbar-subtle space-y-2 pr-1">
                      {groups.length === 0 ? (
                        <div className={`text-xs text-[var(--color-text-muted)]`}>
                          {t("webAccess.noGroups")}
                        </div>
                      ) : (
                        groups.map((group) => {
                          const groupId = group.group_id;
                          return (
                            <label key={groupId} className="flex items-center gap-2 text-sm">
                              <input
                                type="checkbox"
                                checked={selectedGroups.has(groupId)}
                                onChange={(e) => onToggleGroup(groupId, e.target.checked)}
                              />
                              <span className="text-[var(--color-text-primary)]">
                                {group.title || groupId}
                              </span>
                            </label>
                          );
                        })
                      )}
                    </div>
                  </div>
                ) : null}

                {createError && (
                  <div
                    className={`mt-3 text-xs text-red-600 dark:text-red-400`}
                    data-status-tone="error"
                  >
                    {createError}
                  </div>
                )}
              </div>
              <div className={settingsDialogFooterClass}>
                <button
                  type="button"
                  onClick={onSubmit}
                  disabled={createBusy}
                  className={primaryButtonClass(createBusy)}
                >
                  {createBusy ? t("webAccess.creating") : t("webAccess.createAccessToken")}
                </button>
                <button type="button" onClick={onClose} className={secondaryButtonClass()}>
                  {t("webAccess.cancel")}
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    </BodyPortal>
  );
}

interface RestartRequiredDialogProps {
  dialog: RestartDialogState | null;
  onClose: () => void;
  onCopied: () => void;
}

export function RestartRequiredDialog({ dialog, onClose, onCopied }: RestartRequiredDialogProps) {
  const { t } = useTranslation("settings");
  const { modalRef } = useModalA11y(Boolean(dialog), onClose);
  const scrimRef = useScrimEntry<HTMLButtonElement>(Boolean(dialog));

  if (!dialog) return null;

  return (
    <BodyPortal>
      <div className="fixed inset-0 z-[1000] flex items-center justify-center p-4 sm:p-6">
        <button
          ref={scrimRef}
          type="button"
          aria-label={t("webAccess.close")}
          onClick={onClose}
          className="absolute inset-0 glass-overlay"
        />
        <div
          ref={modalRef}
          role="dialog"
          aria-modal="true"
          aria-label={t("webAccess.restartDialogTitle")}
          className="glass-modal relative z-[1001] flex max-h-[calc(100dvh-2rem)] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] shadow-2xl text-[var(--color-text-primary)]"
        >
          <div className={settingsDialogHeaderClass}>
            <div>
              <h5 className="text-base font-semibold text-[var(--color-text-primary)]">
                {t("webAccess.restartDialogTitle")}
              </h5>
              <p className="mt-1 text-xs leading-6 text-[var(--color-text-muted)]">
                {t("webAccess.restartDialogBody")}
              </p>
            </div>
            <button
              type="button"
              onClick={onClose}
              className={`${secondaryButtonClass("sm")} ml-auto`}
            >
              {t("webAccess.close")}
            </button>
          </div>

          <div className={`${settingsDialogBodyClass} space-y-5`}>
            <SettingsNotice tone="warning">{t("webAccess.restartDialogWhy")}</SettingsNotice>

            <div className="grid gap-3 lg:grid-cols-2">
              <div className="rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-4">
                <div className="text-xs font-semibold uppercase tracking-wide text-[var(--color-text-muted)]">
                  {t("webAccess.restartDialogTargetTitle")}
                </div>
                <div className="mt-3 space-y-3 text-sm text-[var(--color-text-secondary)]">
                  <div>
                    <div className="text-xs font-medium text-[var(--color-text-muted)]">
                      {t("webAccess.restartDialogLocalLabel")}
                    </div>
                    <div className="mt-1 break-all text-[var(--color-text-primary)]">
                      {dialog.localUrl}
                    </div>
                  </div>
                  {dialog.remoteUrl ? (
                    <div>
                      <div className="text-xs font-medium text-[var(--color-text-muted)]">
                        {t("webAccess.restartDialogRemoteLabel")}
                      </div>
                      <div className="mt-1 break-all text-[var(--color-text-primary)]">
                        {dialog.remoteUrl}
                      </div>
                    </div>
                  ) : null}
                </div>
                <div className="mt-3 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.restartDialogLoginHint")}
                </div>
              </div>

              <div className="rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-4">
                <div className="text-xs font-semibold uppercase tracking-wide text-[var(--color-text-muted)]">
                  {t("webAccess.restartDialogCommandsTitle")}
                </div>
                <div className="mt-3 space-y-3">
                  <div>
                    <div className="mb-2 text-xs font-medium text-[var(--color-text-muted)]">
                      {t("webAccess.restartDialogCommandMainLabel")}
                    </div>
                    <pre className={preClass()}>{dialog.restartCommand}</pre>
                    <button
                      type="button"
                      onClick={async () => {
                        const ok = await copyTextToClipboard(dialog.restartCommand);
                        if (ok) onCopied();
                      }}
                      className={`${secondaryButtonClass("sm")} mt-2`}
                    >
                      {t("webAccess.copyCommand")}
                    </button>
                  </div>
                  <div>
                    <div className="mb-2 text-xs font-medium text-[var(--color-text-muted)]">
                      {t("webAccess.restartDialogCommandStandaloneLabel")}
                    </div>
                    <pre className={preClass()}>{dialog.standaloneCommand}</pre>
                    <button
                      type="button"
                      onClick={async () => {
                        const ok = await copyTextToClipboard(dialog.standaloneCommand);
                        if (ok) onCopied();
                      }}
                      className={`${secondaryButtonClass("sm")} mt-2`}
                    >
                      {t("webAccess.copyCommand")}
                    </button>
                  </div>
                </div>
                <div className="mt-3 text-xs leading-6 text-[var(--color-text-muted)]">
                  {t("webAccess.restartDialogSupervisorHint")}
                </div>
              </div>
            </div>
          </div>

          <div className={settingsDialogFooterClass}>
            {dialog.remoteUrl ? (
              <button
                type="button"
                onClick={async () => {
                  const ok = await copyTextToClipboard(dialog.remoteUrl || "");
                  if (ok) onCopied();
                }}
                className={secondaryButtonClass()}
              >
                {t("webAccess.copyEndpoint")}
              </button>
            ) : null}
            <button type="button" onClick={onClose} className={primaryButtonClass(false)}>
              {t("webAccess.restartDialogDone")}
            </button>
          </div>
        </div>
      </div>
    </BodyPortal>
  );
}
