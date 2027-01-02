import { useTranslation } from "react-i18next";
import type { GroupMeta } from "../../../types";
import type { AccessTokenEntry } from "../../../services/api";
import { SettingsNotice } from "./SettingsKit";
import { WebAccessTokenPages } from "./WebAccessTokenPages";
import {
  dangerButtonClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceShellClass,
  settingsWorkspaceSoftPanelClass,
} from "./types";
import { statusDotTone, type StatusTone } from "./webAccessTabHelpers";

interface WebAccessTokensCardProps {
  isDark: boolean;
  accessSummary: { label: string; detail: string; tone: StatusTone };
  canAccessGlobalSettings: boolean;
  knownAccessTokenCount: number;
  busy: boolean;
  accessTokens: AccessTokenEntry[];
  groups: GroupMeta[];
  editingTokenId: string | null;
  editGroups: Set<string>;
  editBusy: boolean;
  pendingDeleteTokenId: string | null;
  deleteBusyTokenId: string | null;
  copiedTokenId: string | null;
  onOpenCreateDialog: () => void;
  onStartEdit: (entry: AccessTokenEntry) => void;
  onCancelEdit: () => void;
  onToggleEditGroup: (groupId: string, checked: boolean) => void;
  onSaveEdit: () => void;
  onRevealAndCopy: (tokenId: string) => void;
  onTogglePendingDelete: (tokenId: string) => void;
  onCancelPendingDelete: () => void;
  onConfirmDelete: (tokenId: string) => void;
}

export function WebAccessTokensCard({
  isDark,
  accessSummary,
  canAccessGlobalSettings,
  knownAccessTokenCount,
  busy,
  accessTokens,
  groups,
  editingTokenId,
  editGroups,
  editBusy,
  pendingDeleteTokenId,
  deleteBusyTokenId,
  copiedTokenId,
  onOpenCreateDialog,
  onStartEdit,
  onCancelEdit,
  onToggleEditGroup,
  onSaveEdit,
  onRevealAndCopy,
  onTogglePendingDelete,
  onCancelPendingDelete,
  onConfirmDelete,
}: WebAccessTokensCardProps) {
  const { t } = useTranslation("settings");

  return (
    <section className={settingsWorkspaceShellClass(isDark)}>
      <div className={settingsWorkspaceHeaderClass(isDark)}>
        <div className="min-w-0">
          <h4 className="text-sm font-semibold text-[var(--color-text-primary)]">
            {t("webAccess.accessControlTitle")}
          </h4>
          <p className="mt-1 text-xs text-[var(--color-text-muted)]">
            {t("webAccess.accessControlDescription")}
          </p>
        </div>
        <span className="flex shrink-0 items-center gap-2">
          <span className="inline-flex items-center gap-1 text-xs" data-status-label>
            {statusDotTone(accessSummary.tone) ? (
              <span
                aria-hidden="true"
                data-status-dot={statusDotTone(accessSummary.tone)}
                className="h-1.5 w-1.5 flex-none rounded-full"
              />
            ) : null}
            {accessSummary.label}
          </span>
        </span>
      </div>

      <div className={settingsWorkspaceBodyClass}>
        <div className="space-y-3">
          {canAccessGlobalSettings && knownAccessTokenCount > 0 ? (
            <div className="flex justify-end">
              <button
                type="button"
                onClick={onOpenCreateDialog}
                className={primaryButtonClass(false)}
              >
                {t("common:create")}
              </button>
            </div>
          ) : null}
          {!canAccessGlobalSettings ? (
            <SettingsNotice tone="warning">
              <div className="font-medium">{t("webAccess.managementLockedTitle")}</div>
              <div className="mt-1">{t("webAccess.managementLockedHint")}</div>
            </SettingsNotice>
          ) : busy && accessTokens.length === 0 ? (
            <p role="status" className="py-4 text-sm text-[var(--color-text-muted)]">
              {t("common:loading")}
            </p>
          ) : accessTokens.length === 0 ? (
            <div className="rounded-xl border border-dashed border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-6 text-[var(--color-text-secondary)]">
              <div className="text-sm font-medium">{t("webAccess.noAccessTokens")}</div>
              <div className="mt-2 text-xs leading-6 text-[var(--color-text-muted)]">
                {t("webAccess.firstTokenAdminHint")}
              </div>
              <button
                type="button"
                onClick={onOpenCreateDialog}
                className={`mt-4 ${primaryButtonClass(false)}`}
              >
                {t("common:create")}
              </button>
            </div>
          ) : (
            <WebAccessTokenPages entries={accessTokens}>
              {(token) => {
                const tokenId = token.token_id || "";
                const isEditing = editingTokenId === tokenId;
                return (
                  <div
                    key={tokenId || token.user_id}
                    className={settingsWorkspacePanelClass(isDark)}
                  >
                    <div className="flex flex-col gap-3 lg:flex-row lg:items-start lg:justify-between">
                      <div>
                        <div className="flex items-center gap-2 flex-wrap">
                          <div className="text-sm font-semibold text-[var(--color-text-primary)]">
                            {token.user_id}
                          </div>
                          <span className="text-xs" data-status-label>
                            {token.is_admin
                              ? t("webAccess.adminBadge")
                              : t("webAccess.scopedBadge")}
                          </span>
                          <span className="font-mono text-xs text-[var(--color-text-muted)]">
                            {token.token_preview || "****"}
                          </span>
                        </div>
                        <div className="mt-1 text-xs text-[var(--color-text-muted)]">
                          {token.is_admin
                            ? t("webAccess.allGroupsAccess")
                            : (token.allowed_groups || []).length > 0
                              ? t("webAccess.scopedGroupsHint", {
                                  count: token.allowed_groups.length,
                                })
                              : t("webAccess.noGroupsAssigned")}
                        </div>
                      </div>
                      <div className="flex flex-wrap gap-2">
                        {!token.is_admin ? (
                          <button
                            type="button"
                            onClick={() => {
                              if (!tokenId) return;
                              onStartEdit(token);
                            }}
                            disabled={!tokenId || deleteBusyTokenId === tokenId}
                            className={secondaryButtonClass("sm")}
                          >
                            {t("webAccess.edit")}
                          </button>
                        ) : null}
                        <button
                          type="button"
                          onClick={() => onRevealAndCopy(tokenId)}
                          disabled={!tokenId || deleteBusyTokenId === tokenId}
                          className={secondaryButtonClass("sm")}
                        >
                          {copiedTokenId === tokenId
                            ? t("webAccess.copied")
                            : t("webAccess.copyToken")}
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            if (!tokenId) return;
                            onTogglePendingDelete(tokenId);
                          }}
                          disabled={!tokenId || deleteBusyTokenId === tokenId}
                          className={dangerButtonClass("sm")}
                          data-status-tone="error"
                        >
                          {t("webAccess.delete")}
                        </button>
                      </div>
                    </div>

                    {pendingDeleteTokenId === tokenId && (
                      <div className="mt-3 rounded-lg border border-[var(--glass-border-subtle)] p-3">
                        <SettingsNotice tone="error" role={null}>
                          {t("webAccess.deleteConfirm")}
                        </SettingsNotice>
                        <div className="mt-3 flex flex-wrap gap-2">
                          <button
                            type="button"
                            onClick={() => onConfirmDelete(tokenId)}
                            disabled={deleteBusyTokenId === tokenId}
                            className={dangerButtonClass("sm")}
                            data-status-tone="error"
                          >
                            {deleteBusyTokenId === tokenId
                              ? t("common:loading")
                              : t("webAccess.delete")}
                          </button>
                          <button
                            type="button"
                            onClick={onCancelPendingDelete}
                            disabled={deleteBusyTokenId === tokenId}
                            className={secondaryButtonClass("sm")}
                          >
                            {t("webAccess.cancel")}
                          </button>
                        </div>
                      </div>
                    )}

                    {isEditing && (
                      <div className={`mt-3 ${settingsWorkspaceSoftPanelClass(isDark)}`}>
                        <div className="text-xs font-medium text-[var(--color-text-secondary)]">
                          {t("webAccess.editScopeTitle")}
                        </div>
                        <div className="mt-2 max-h-44 overflow-y-auto space-y-2 pr-1">
                          {groups.length === 0 ? (
                            <div className="text-xs text-[var(--color-text-muted)]">
                              {t("webAccess.noGroups")}
                            </div>
                          ) : (
                            groups.map((group) => {
                              const groupId = group.group_id;
                              return (
                                <label key={groupId} className="flex items-center gap-2 text-sm">
                                  <input
                                    type="checkbox"
                                    checked={editGroups.has(groupId)}
                                    onChange={(e) => onToggleEditGroup(groupId, e.target.checked)}
                                  />
                                  <span className="text-[var(--color-text-primary)]">
                                    {group.title || groupId}
                                  </span>
                                </label>
                              );
                            })
                          )}
                        </div>
                        <div className="mt-3 flex gap-2">
                          <button
                            type="button"
                            onClick={onSaveEdit}
                            disabled={editBusy}
                            className={primaryButtonClass(editBusy)}
                          >
                            {editBusy ? t("webAccess.saving") : t("webAccess.save")}
                          </button>
                          <button
                            type="button"
                            onClick={onCancelEdit}
                            className={secondaryButtonClass("sm")}
                          >
                            {t("webAccess.cancel")}
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                );
              }}
            </WebAccessTokenPages>
          )}
        </div>
      </div>
    </section>
  );
}
