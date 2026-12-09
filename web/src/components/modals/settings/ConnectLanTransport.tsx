import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { apiJson } from "../../../services/api/base";
import { SettingsSwitch } from "./SettingsKit";

export type ConnectLanStatus = {
  enabled: boolean;
  port: number | null;
  port_fixed: boolean;
  available: boolean;
  listening: boolean;
  addresses: string[];
  error: string | null;
  routes: Record<string, { route: "lan" | "http"; observed_at: string | null }>;
};

/** Connect LAN peer transport: off by default; HTTP stays the fallback. */
export function ConnectLanTransport() {
  const { t } = useTranslation("settings");
  const labelId = useId();
  const [status, setStatus] = useState<ConnectLanStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const load = useCallback(async (signal?: AbortSignal) => {
    const response = await apiJson<ConnectLanStatus>("/api/v1/connect/lan", {
      signal: signal ?? AbortSignal.timeout(5000),
    });
    if (response.ok) setStatus(response.result);
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  const toggle = async (enabled: boolean) => {
    setBusy(true);
    setError("");
    const response = await apiJson<{ configured: boolean }>("/api/v1/connect/lan", {
      method: "POST",
      body: JSON.stringify({ enabled }),
      signal: AbortSignal.timeout(5000),
    });
    setBusy(false);
    if (!response.ok) {
      setError(response.error.message);
      return;
    }
    setStatus((previous) => (previous ? { ...previous, enabled } : previous));
    // The daemon converges the listener within a few seconds; read it once it has.
    window.setTimeout(() => void load(), 3000);
  };

  if (!status || !status.available) return null;
  const lanPeers = Object.values(status.routes).filter((peer) => peer.route === "lan").length;
  const state = !status.enabled
    ? null
    : status.error
      ? t("account.connect.lan.error", { error: status.error })
      : status.listening
        ? t("account.connect.lan.listening", { port: status.port, count: lanPeers })
        : t("account.connect.lan.starting");
  return (
    <div className="mt-3 space-y-1.5" data-testid="connect-lan-transport">
      <div className="flex items-center justify-between gap-3">
        <span id={labelId} className="text-xs font-medium text-[var(--color-text-secondary)]">
          {t("account.connect.lan.title")}
        </span>
        <SettingsSwitch
          checked={status.enabled}
          onChange={(enabled) => void toggle(enabled)}
          labelledBy={labelId}
          busy={busy}
        />
      </div>
      <p className="text-xs text-[var(--color-text-muted)]">{t("account.connect.lan.hint")}</p>
      {state ? (
        <p className="text-xs text-[var(--color-text-secondary)]" role="status">
          {state}
        </p>
      ) : null}
      {error ? (
        <p role="alert" data-status-tone="error" className="text-xs text-red-500">
          {error}
        </p>
      ) : null}
    </div>
  );
}
