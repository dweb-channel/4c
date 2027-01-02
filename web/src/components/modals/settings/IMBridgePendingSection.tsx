import { useTranslation } from "react-i18next";
import type { IMPendingRequest } from "../../../services/api";
import {
  dangerButtonClass,
  secondaryButtonClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceSoftPanelClass,
} from "./types";

function maskKey(value: string) {
  const key = String(value || "");
  if (key.length <= 8) return key;
  return `${key.slice(0, 4)}...${key.slice(-3)}`;
}

interface IMBridgePendingSectionProps {
  isDark: boolean;
  pendingRequests: IMPendingRequest[];
  pendingLoading: boolean;
  authLoading: boolean;
  pendingError: string;
  pendingActionKey: string | null;
  onRefresh: () => void;
  onApprove: (request: IMPendingRequest) => void;
  onReject: (request: IMPendingRequest) => void;
}

export function IMBridgePendingSection({
  isDark,
  pendingRequests,
  pendingLoading,
  authLoading,
  pendingError,
  pendingActionKey,
  onRefresh,
  onApprove,
  onReject,
}: IMBridgePendingSectionProps) {
  const { t } = useTranslation("settings");
  const sectionTitleClass = "text-sm font-semibold text-[var(--color-text-primary)]";
  const compactSecondaryButtonClass = secondaryButtonClass("sm");
  const compactDangerButtonClass = dangerButtonClass("sm");

  return (
    <div className={settingsWorkspacePanelClass(isDark)}>
      <div className="flex items-center justify-between">
        <h3 className={sectionTitleClass}>{t("imBridge.pendingRequests", "Pending Requests")}</h3>
        <div className="flex items-center gap-1">
          <button
            onClick={onRefresh}
            disabled={pendingLoading || authLoading}
            className={compactSecondaryButtonClass}
          >
            {pendingLoading || authLoading ? "..." : "↻"}
          </button>
        </div>
      </div>

      {pendingError && (
        <p className="text-xs text-red-500" data-status-tone="error">
          {pendingError}
        </p>
      )}

      {!pendingLoading && pendingRequests.length === 0 && !pendingError && (
        <p className="text-xs text-[var(--color-text-muted)]">
          {t("imBridge.noPendingRequests", "No pending requests.")}
        </p>
      )}

      {pendingRequests.length > 0 && (
        <div
          className={`${settingsWorkspaceSoftPanelClass(isDark)} mt-3 space-y-0 divide-y divide-[var(--glass-border-subtle)]`}
        >
          {pendingRequests.map((request) => {
            const approveKey = `approve:${request.key}`;
            const rejectKey = `reject:${request.key}`;
            const actionBusy = pendingActionKey === approveKey || pendingActionKey === rejectKey;
            return (
              <div
                key={request.key}
                className="flex items-center justify-between py-2 first:pt-0 last:pb-0 gap-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="text-sm truncate text-[var(--color-text-secondary)]">
                    {request.chat_id}
                    {request.thread_id ? ` (thread: ${request.thread_id})` : ""}
                  </div>
                  <div className="text-xs text-[var(--color-text-muted)]">
                    {request.platform}
                    {` • `}
                    {t("imBridge.pendingKey", "key")}: {maskKey(request.key)}
                    {` • `}
                    {t("imBridge.expiresIn", {
                      seconds: Math.max(0, Math.floor(request.expires_in_seconds || 0)),
                      defaultValue: "expires in {{seconds}}s",
                    })}
                  </div>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    onClick={() => onApprove(request)}
                    disabled={actionBusy}
                    className="inline-flex items-center justify-center rounded-lg border border-emerald-500/25 bg-emerald-500/12 px-3 py-1.5 text-xs font-medium text-emerald-700 transition-colors hover:bg-emerald-500/18 dark:text-emerald-300 disabled:opacity-50"
                    data-status-tone="ok"
                  >
                    {pendingActionKey === approveKey ? "..." : t("imBridge.approve", "Approve")}
                  </button>
                  <button
                    onClick={() => onReject(request)}
                    disabled={actionBusy}
                    className={compactDangerButtonClass}
                  >
                    {pendingActionKey === rejectKey ? "..." : t("imBridge.rejectPending", "Reject")}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
