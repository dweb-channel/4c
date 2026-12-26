import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  fetchCompanionDevices,
  isCompanionRouteUnsupported,
  revokeCompanionDevice,
  type PairedDeviceView,
} from "../../../services/api/companion";
import { formatTime } from "../../../utils/time";
import { buttonVariants } from "../../ui/button-variants";
import { cn } from "../../../lib/utils";
import { CompanionPairingDialog } from "./CompanionPairingDialog";
import { SettingsNotice } from "./SettingsKit";
import {
  dangerButtonClass,
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspaceShellClass,
} from "./types";

function sortDevices(devices: readonly PairedDeviceView[]): PairedDeviceView[] {
  return [...devices].sort((left, right) => {
    const leftRevoked = Boolean(left.revoked_at);
    const rightRevoked = Boolean(right.revoked_at);
    if (leftRevoked !== rightRevoked) return leftRevoked ? 1 : -1;
    return right.paired_at.localeCompare(left.paired_at);
  });
}

export function CompanionDevicesSection({
  isDark,
  active,
  adminAllowed,
  defaultBaseUrl,
}: {
  isDark: boolean;
  active: boolean;
  adminAllowed: boolean;
  defaultBaseUrl?: string;
}) {
  const { t, i18n } = useTranslation(["settings", "common"]);
  const tRef = useRef(t);
  tRef.current = t;
  const [devices, setDevices] = useState<PairedDeviceView[]>([]);
  const [loading, setLoading] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [unsupported, setUnsupported] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [pairDialogOpen, setPairDialogOpen] = useState(false);
  const [confirmRevokeId, setConfirmRevokeId] = useState<string | null>(null);
  const [revokingId, setRevokingId] = useState<string | null>(null);

  const loadDevices = useCallback(async () => {
    if (!adminAllowed) return;
    setLoading(true);
    setError("");
    try {
      const resp = await fetchCompanionDevices();
      if (resp.ok && Array.isArray(resp.result?.devices)) {
        setUnsupported(false);
        setDevices(resp.result.devices);
        setLoaded(true);
      } else if (isCompanionRouteUnsupported(resp)) {
        setUnsupported(true);
        setDevices([]);
        setLoaded(true);
      } else {
        setError(
          (!resp.ok && resp.error?.message) || tRef.current("webAccess.companion.loadFailed"),
        );
      }
    } catch {
      setError(tRef.current("webAccess.companion.loadFailed"));
    } finally {
      setLoading(false);
    }
  }, [adminAllowed]);

  useEffect(() => {
    if (!active || !adminAllowed) return;
    void loadDevices();
  }, [active, adminAllowed, loadDevices]);

  const handleRevoke = useCallback(
    async (device: PairedDeviceView) => {
      if (revokingId) return;
      setRevokingId(device.device_id);
      setError("");
      setNotice("");
      try {
        const resp = await revokeCompanionDevice(device.device_id);
        if (!resp.ok) {
          setError(resp.error.message || t("webAccess.companion.revokeFailed"));
          return;
        }
        setConfirmRevokeId(null);
        setNotice(
          t("webAccess.companion.revokedNotice", { name: device.device_name || device.device_id }),
        );
        await loadDevices();
      } catch {
        setError(t("webAccess.companion.revokeFailed"));
      } finally {
        setRevokingId(null);
      }
    },
    [loadDevices, revokingId, t],
  );

  const handleClosePairDialog = useCallback(() => setPairDialogOpen(false), []);
  const handlePairCompleted = useCallback(() => {
    void loadDevices();
  }, [loadDevices]);

  const ordered = useMemo(() => sortDevices(devices), [devices]);
  const activeCount = useMemo(() => ordered.filter((item) => !item.revoked_at).length, [ordered]);

  return (
    <section className={settingsWorkspaceShellClass(isDark)} data-companion-devices-section>
      <div className={settingsWorkspaceHeaderClass(isDark)}>
        <div className="min-w-0">
          <h4 className="text-sm font-semibold text-[var(--color-text-primary)]">
            {t("webAccess.companion.title")}
          </h4>
          <p className="mt-1 text-xs text-[var(--color-text-muted)]">
            {t("webAccess.companion.description")}
          </p>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void loadDevices()}
            disabled={loading || !adminAllowed}
            className={secondaryButtonClass("sm")}
          >
            {t("webAccess.refresh")}
          </button>
          <button
            type="button"
            onClick={() => {
              setNotice("");
              setPairDialogOpen(true);
            }}
            disabled={!adminAllowed || unsupported}
            className={cn(
              buttonVariants({ variant: "default", size: "sm" }),
              "min-w-0 whitespace-normal disabled:pointer-events-auto",
            )}
          >
            {t("webAccess.companion.pairNew")}
          </button>
        </div>
      </div>

      <div className={settingsWorkspaceBodyClass}>
        {!adminAllowed ? (
          <SettingsNotice tone="info" role="status">
            {t("webAccess.companion.bootstrapRequired")}
          </SettingsNotice>
        ) : unsupported ? (
          <SettingsNotice tone="warning" role="status">
            {t("webAccess.companion.unsupported")}
          </SettingsNotice>
        ) : (
          <>
            {error ? (
              <SettingsNotice tone="error" role="alert">
                {error}
              </SettingsNotice>
            ) : null}
            {notice ? (
              <SettingsNotice tone="info" role="status">
                {notice}
              </SettingsNotice>
            ) : null}

            {!loaded && loading ? (
              <p className="py-6 text-center text-xs text-[var(--color-text-muted)]">
                {t("common:loading")}
              </p>
            ) : ordered.length === 0 ? (
              <div className="flex flex-col items-center justify-center gap-3 py-8 text-center">
                <p className="text-sm text-[var(--color-text-secondary)]">
                  {t("webAccess.companion.empty")}
                </p>
                <button
                  type="button"
                  onClick={() => setPairDialogOpen(true)}
                  className={secondaryButtonClass("sm")}
                >
                  {t("webAccess.companion.pairNew")}
                </button>
              </div>
            ) : (
              <div>
                <div className="mb-2 text-xs text-[var(--color-text-tertiary)]">
                  {t("webAccess.companion.activeSummary", {
                    active: activeCount,
                    total: ordered.length,
                  })}
                </div>
                <ul className="divide-y divide-[var(--glass-border-subtle)] border-y border-[var(--glass-border-subtle)]">
                  {ordered.map((device) => {
                    const revoked = Boolean(device.revoked_at);
                    const confirming = confirmRevokeId === device.device_id;
                    const busy = revokingId === device.device_id;
                    const pairedTime = formatTime(device.paired_at, i18n.language);
                    const lastSeenTime = device.last_seen_at
                      ? formatTime(device.last_seen_at, i18n.language)
                      : "";
                    return (
                      <li
                        key={device.device_id}
                        data-companion-device-row={device.device_id}
                        className="flex flex-col gap-2.5 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span
                              aria-hidden="true"
                              className={`h-2 w-2 shrink-0 rounded-full ${
                                revoked
                                  ? "bg-[var(--color-text-tertiary)]/50"
                                  : "bg-emerald-500 dark:bg-emerald-400"
                              }`}
                            />
                            <span
                              className={`truncate text-sm font-medium ${
                                revoked
                                  ? "text-[var(--color-text-tertiary)] line-through"
                                  : "text-[var(--color-text-primary)]"
                              }`}
                            >
                              {device.device_name || device.device_id}
                            </span>
                            <span
                              className={`rounded-full px-2 py-0.5 text-[11px] font-medium ${
                                revoked
                                  ? "bg-[var(--glass-tab-bg)] text-[var(--color-text-tertiary)]"
                                  : "bg-emerald-500/12 text-emerald-700 dark:text-emerald-300"
                              }`}
                            >
                              {revoked
                                ? t("webAccess.companion.statusRevoked")
                                : t("webAccess.companion.statusActive")}
                            </span>
                          </div>

                          <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                            {device.scopes.map((scope) => (
                              <span
                                key={scope}
                                className="rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)]"
                              >
                                {t(`webAccess.companion.scopes.${scope}.short`)}
                              </span>
                            ))}
                            {pairedTime ? (
                              <span className="ml-1 text-xs text-[var(--color-text-muted)]">
                                {t("webAccess.companion.pairedAt", { time: pairedTime })}
                              </span>
                            ) : null}
                            {lastSeenTime && !revoked ? (
                              <span className="text-xs text-[var(--color-text-muted)]">
                                · {t("webAccess.companion.lastSeen", { time: lastSeenTime })}
                              </span>
                            ) : null}
                          </div>
                        </div>

                        {!revoked ? (
                          <div className="flex shrink-0 items-center gap-2 self-end sm:self-center">
                            {confirming ? (
                              <>
                                <button
                                  type="button"
                                  disabled={busy}
                                  onClick={() => setConfirmRevokeId(null)}
                                  className={secondaryButtonClass("sm")}
                                >
                                  {t("common:cancel")}
                                </button>
                                <button
                                  type="button"
                                  disabled={busy}
                                  onClick={() => void handleRevoke(device)}
                                  className={dangerButtonClass("sm")}
                                >
                                  {busy
                                    ? t("webAccess.companion.revoking")
                                    : t("webAccess.companion.confirmRevoke")}
                                </button>
                              </>
                            ) : (
                              <button
                                type="button"
                                disabled={Boolean(revokingId)}
                                onClick={() => setConfirmRevokeId(device.device_id)}
                                className={secondaryButtonClass("sm")}
                              >
                                {t("webAccess.companion.revoke")}
                              </button>
                            )}
                          </div>
                        ) : null}
                      </li>
                    );
                  })}
                </ul>
              </div>
            )}
          </>
        )}
      </div>

      <CompanionPairingDialog
        open={pairDialogOpen}
        isDark={isDark}
        defaultBaseUrl={defaultBaseUrl}
        onClose={handleClosePairDialog}
        onCompleted={handlePairCompleted}
      />
    </section>
  );
}
