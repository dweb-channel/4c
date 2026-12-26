import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRightIcon } from "../../Icons";
import { buttonVariants } from "../../ui/button-variants";
import { SmoothDisclosure } from "../../ui/SmoothDisclosure";
import { Switch } from "../../ui/switch";
import { cn } from "../../../lib/utils";
import {
  fetchRelaySettings,
  isCompanionRouteUnsupported,
  updateRelaySettings,
  type RelaySettingsUpdateRequest,
  type RelaySettingsView,
} from "../../../services/api/companion";
import { copyTextToClipboard } from "../../../utils/copy";
import { SettingsNotice } from "./SettingsKit";
import {
  inputClass,
  labelClass,
  secondaryButtonClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspaceShellClass,
} from "./types";

const SELF_HOST_RELAY_CMD = "cccc relay serve --listen 0.0.0.0:8787";

export function RelaySettingsSection({
  isDark,
  active,
  adminAllowed,
}: {
  isDark: boolean;
  active: boolean;
  adminAllowed: boolean;
}) {
  const { t } = useTranslation(["settings", "common"]);
  const tRef = useRef(t);
  tRef.current = t;

  const [saved, setSaved] = useState<RelaySettingsView | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [relayUrl, setRelayUrl] = useState("");
  const [authToken, setAuthToken] = useState("");
  const [clearAuthToken, setClearAuthToken] = useState(false);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [unsupported, setUnsupported] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [guideOpen, setGuideOpen] = useState(false);
  const [copiedCmd, setCopiedCmd] = useState(false);
  const [copiedFp, setCopiedFp] = useState(false);
  const requestSeqRef = useRef(0);

  const applyView = useCallback((view: RelaySettingsView) => {
    setSaved(view);
    setEnabled(view.enabled);
    setRelayUrl(view.relay_url || "");
    setAuthToken("");
    setClearAuthToken(false);
    setUnsupported(false);
  }, []);

  const loadSettings = useCallback(async () => {
    if (!adminAllowed) return;
    const seq = ++requestSeqRef.current;
    setLoading(true);
    setError("");
    try {
      const resp = await fetchRelaySettings();
      if (seq !== requestSeqRef.current) return;
      if (resp.ok && resp.result) {
        applyView(resp.result);
      } else if (isCompanionRouteUnsupported(resp)) {
        setUnsupported(true);
        setSaved(null);
      } else {
        setError((!resp.ok && resp.error?.message) || tRef.current("webAccess.relay.loadFailed"));
      }
    } catch {
      if (seq !== requestSeqRef.current) return;
      setError(tRef.current("webAccess.relay.loadFailed"));
    } finally {
      if (seq === requestSeqRef.current) setLoading(false);
    }
  }, [adminAllowed, applyView]);

  useEffect(() => {
    if (!active || !adminAllowed) return;
    void loadSettings();
  }, [active, adminAllowed, loadSettings]);

  // 保存开启中转后后端异步建连，PUT 往往先返回瞬时 connected=false；
  // 仅在未连上时按 500ms → 1s → 2s → 3s 轻轮询运行态，且绝不覆盖用户编辑中的输入草稿。
  useEffect(() => {
    if (!active || !adminAllowed || unsupported || !saved?.enabled || saved.connected) {
      return undefined;
    }
    let cancelled = false;
    let timer: number | undefined;
    let delayMs = 500;

    const poll = async () => {
      const seq = requestSeqRef.current;
      try {
        const resp = await fetchRelaySettings();
        if (cancelled || seq !== requestSeqRef.current) return;
        if (resp.ok && resp.result) {
          const next = resp.result;
          setSaved((current) =>
            current
              ? {
                  ...current,
                  connected: next.connected,
                  last_error: next.last_error,
                  e2ee_fingerprint: next.e2ee_fingerprint,
                  host_e2ee_public_key: next.host_e2ee_public_key,
                  auth_token_configured: next.auth_token_configured,
                }
              : next,
          );
          if (next.connected || !next.enabled) return;
        }
      } catch {
        // 静默忽略单次探测抖动，按退避间隔继续。
      }
      if (!cancelled) {
        delayMs = Math.min(3000, delayMs * 2);
        timer = window.setTimeout(() => void poll(), delayMs);
      }
    };

    timer = window.setTimeout(() => void poll(), delayMs);
    return () => {
      cancelled = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [active, adminAllowed, saved?.connected, saved?.enabled, unsupported]);

  const handleSave = useCallback(async () => {
    if (saving || !adminAllowed) return;
    const trimmedUrl = relayUrl.trim();
    if (enabled && !trimmedUrl) {
      setError(t("webAccess.relay.urlRequired"));
      return;
    }
    const seq = ++requestSeqRef.current;
    setSaving(true);
    setError("");
    setNotice("");
    const payload: RelaySettingsUpdateRequest = {
      enabled,
      relay_url: trimmedUrl,
      e2ee_enabled: true,
    };
    const trimmedToken = authToken.trim();
    if (clearAuthToken) {
      payload.clear_auth_token = true;
    } else if (trimmedToken) {
      payload.auth_token = trimmedToken;
    }
    try {
      const resp = await updateRelaySettings(payload);
      if (seq !== requestSeqRef.current) return;
      if (!resp.ok || !resp.result) {
        setError((!resp.ok && resp.error?.message) || t("webAccess.relay.saveFailed"));
        return;
      }
      applyView(resp.result);
      setNotice(t("webAccess.relay.savedNotice"));
    } catch {
      if (seq !== requestSeqRef.current) return;
      setError(t("webAccess.relay.saveFailed"));
    } finally {
      if (seq === requestSeqRef.current) setSaving(false);
    }
  }, [adminAllowed, applyView, authToken, clearAuthToken, enabled, relayUrl, saving, t]);

  const handleCopyCommand = useCallback(async () => {
    const ok = await copyTextToClipboard(SELF_HOST_RELAY_CMD);
    if (!ok) return;
    setCopiedCmd(true);
    window.setTimeout(() => setCopiedCmd(false), 1800);
  }, []);

  const handleCopyFingerprint = useCallback(async () => {
    if (!saved?.e2ee_fingerprint) return;
    const ok = await copyTextToClipboard(saved.e2ee_fingerprint);
    if (!ok) return;
    setCopiedFp(true);
    window.setTimeout(() => setCopiedFp(false), 1800);
  }, [saved?.e2ee_fingerprint]);

  // 旧后台不支持该路由或非管理员时静默隐藏，避免多余占位噪音。
  if (!adminAllowed || unsupported) return null;

  const tokenConfigured = Boolean(saved?.auth_token_configured) && !clearAuthToken;
  const dirty = Boolean(
    saved &&
    (enabled !== saved.enabled ||
      relayUrl.trim() !== (saved.relay_url || "").trim() ||
      authToken.trim().length > 0 ||
      (clearAuthToken && saved.auth_token_configured)),
  );
  const canSave = Boolean(saved) && dirty && !saving && (!enabled || relayUrl.trim().length > 0);
  const statusKind: "connected" | "disconnected" | "off" = saved?.enabled
    ? saved.connected
      ? "connected"
      : "disconnected"
    : "off";
  const showFields = enabled || Boolean(saved?.enabled) || dirty;

  return (
    <section className={settingsWorkspaceShellClass(isDark)} data-relay-settings-section>
      <div className={settingsWorkspaceHeaderClass(isDark)}>
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h4 className="text-sm font-semibold text-[var(--color-text-primary)]">
              {t("webAccess.relay.title")}
            </h4>
            {saved ? (
              <span
                className="inline-flex items-center gap-1.5 text-xs text-[var(--color-text-secondary)]"
                data-relay-status={statusKind}
              >
                <span
                  aria-hidden="true"
                  className={cn(
                    "h-1.5 w-1.5 rounded-full",
                    statusKind === "connected"
                      ? "bg-emerald-500 dark:bg-emerald-400"
                      : statusKind === "disconnected"
                        ? "bg-amber-500 dark:bg-amber-400"
                        : "bg-[var(--color-text-tertiary)]/60",
                  )}
                />
                <span>{t(`webAccess.relay.status.${statusKind}`)}</span>
              </span>
            ) : null}
          </div>
          <p className="mt-1 text-xs text-[var(--color-text-muted)]">
            {t("webAccess.relay.description")}
          </p>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          <Switch
            checked={enabled}
            disabled={loading || saving || !saved}
            aria-label={t("webAccess.relay.enableToggle")}
            data-relay-enable-switch
            onChange={(event) => {
              setEnabled(event.target.checked);
              setError("");
              setNotice("");
            }}
          />
        </div>
      </div>

      <div className={settingsWorkspaceBodyClass}>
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
        {saved?.enabled && !saved.connected && saved.last_error ? (
          <SettingsNotice tone="warning" role="status" data-relay-last-error>
            {saved.last_error}
          </SettingsNotice>
        ) : null}

        {loading && !saved ? (
          <p className="py-3 text-xs text-[var(--color-text-muted)]">{t("common:loading")}</p>
        ) : (
          <>
            <SmoothDisclosure open={showFields}>
              <div className="space-y-3.5 pb-1">
                <div>
                  <label htmlFor="relay-server-url" className={labelClass(isDark)}>
                    {t("webAccess.relay.urlLabel")}
                  </label>
                  <input
                    id="relay-server-url"
                    type="url"
                    value={relayUrl}
                    disabled={saving}
                    onChange={(event) => {
                      setRelayUrl(event.target.value);
                      setError("");
                      setNotice("");
                    }}
                    placeholder={t("webAccess.relay.urlPlaceholder")}
                    className={inputClass(isDark)}
                  />
                </div>

                <div>
                  <div className="mb-1 flex items-center justify-between gap-2">
                    <label
                      htmlFor="relay-auth-token"
                      className="text-xs font-medium text-[var(--color-text-secondary)]"
                    >
                      {t("webAccess.relay.tokenLabel")}
                    </label>
                    {tokenConfigured ? (
                      <button
                        type="button"
                        disabled={saving}
                        data-relay-clear-token
                        onClick={() => {
                          setClearAuthToken(true);
                          setAuthToken("");
                          setError("");
                          setNotice("");
                        }}
                        className="text-xs text-[var(--color-text-tertiary)] underline-offset-2 hover:text-[var(--color-text-primary)] hover:underline"
                      >
                        {t("webAccess.relay.clearToken")}
                      </button>
                    ) : clearAuthToken && saved?.auth_token_configured ? (
                      <button
                        type="button"
                        disabled={saving}
                        onClick={() => setClearAuthToken(false)}
                        className="text-xs text-[var(--color-text-tertiary)] underline-offset-2 hover:text-[var(--color-text-primary)] hover:underline"
                      >
                        {t("common:cancel")}
                      </button>
                    ) : null}
                  </div>
                  <input
                    id="relay-auth-token"
                    type="password"
                    autoComplete="new-password"
                    value={authToken}
                    disabled={saving}
                    onChange={(event) => {
                      setAuthToken(event.target.value);
                      if (event.target.value) setClearAuthToken(false);
                      setError("");
                      setNotice("");
                    }}
                    placeholder={
                      clearAuthToken && saved?.auth_token_configured
                        ? t("webAccess.relay.tokenClearedPlaceholder")
                        : tokenConfigured
                          ? t("webAccess.relay.tokenConfiguredPlaceholder")
                          : t("webAccess.relay.tokenPlaceholder")
                    }
                    className={inputClass(isDark)}
                  />
                </div>

                {saved?.e2ee_fingerprint ? (
                  <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5 text-xs">
                    <span className="text-[var(--color-text-muted)]">
                      {t("webAccess.relay.fingerprintLabel")}
                    </span>
                    <div className="flex min-w-0 items-center gap-2">
                      <code
                        data-relay-fingerprint
                        className="truncate font-mono text-[12px] tabular-nums text-[var(--color-text-primary)]"
                      >
                        {saved.e2ee_fingerprint}
                      </code>
                      <button
                        type="button"
                        onClick={() => void handleCopyFingerprint()}
                        className="shrink-0 text-[11px] text-[var(--color-text-tertiary)] underline-offset-2 hover:text-[var(--color-text-primary)] hover:underline"
                      >
                        {copiedFp ? t("webAccess.companion.copied") : t("webAccess.relay.copy")}
                      </button>
                    </div>
                  </div>
                ) : null}

                <div className="flex items-center justify-end pt-1">
                  <button
                    type="button"
                    disabled={!canSave}
                    data-relay-save
                    onClick={() => void handleSave()}
                    className={cn(
                      buttonVariants({ variant: "default", size: "sm" }),
                      "min-w-0 whitespace-nowrap disabled:pointer-events-auto",
                    )}
                  >
                    {saving ? t("webAccess.relay.saving") : t("common:save")}
                  </button>
                </div>
              </div>
            </SmoothDisclosure>

            <div className="border-t border-[var(--glass-border-subtle)]/70 pt-2.5">
              <button
                type="button"
                aria-expanded={guideOpen}
                data-relay-guide-toggle
                onClick={() => setGuideOpen((prev) => !prev)}
                className="flex items-center gap-1.5 text-xs font-medium text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
              >
                <ChevronRightIcon
                  size={13}
                  className={cn("transition-transform duration-150", guideOpen && "rotate-90")}
                />
                <span>{t("webAccess.relay.selfHostTitle")}</span>
              </button>
              <SmoothDisclosure open={guideOpen}>
                <div className="mt-2 flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
                  <code className="min-w-0 flex-1 overflow-x-auto rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-2.5 py-1.5 font-mono text-[11.5px] text-[var(--color-text-primary)]">
                    {SELF_HOST_RELAY_CMD}
                  </code>
                  <button
                    type="button"
                    data-relay-copy-command
                    onClick={() => void handleCopyCommand()}
                    className={`${secondaryButtonClass("sm")} shrink-0`}
                  >
                    {copiedCmd ? t("webAccess.companion.copied") : t("webAccess.relay.copy")}
                  </button>
                </div>
              </SmoothDisclosure>
            </div>
          </>
        )}
      </div>
    </section>
  );
}
