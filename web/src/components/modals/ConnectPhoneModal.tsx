import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Globe,
  RefreshCw,
  Smartphone,
  Trash2,
  Wifi,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";

import { useModalA11y } from "../../hooks/useModalA11y";
import { cn } from "../../lib/utils";
import {
  createCompanionPairing,
  fetchCompanionDevices,
  fetchRelaySettings,
  isCompanionRouteUnsupported,
  revokeCompanionDevice,
  revokeCompanionPairings,
  updateRelaySettings,
  type DeviceScope,
  type PairedDeviceView,
  type PairingSessionResponse,
  type RelaySettingsView,
} from "../../services/api/companion";
import {
  applyRemoteAccess,
  createAccessToken,
  fetchMembership,
  fetchRemoteAccessState,
  updateRemoteAccessConfig,
} from "../../services/api/webAccess";
import type { MembershipState, RemoteAccessState } from "../../types";
import { classNames } from "../../utils/classNames";
import { copyTextToClipboard } from "../../utils/copy";
import { BodyPortal } from "../ui/BodyPortal";
import { buttonVariants } from "../ui/button-variants";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";
import { useScrimEntry } from "../ui/useScrimEntry";
import { QrMatrixSvg } from "./settings/QrMatrixSvg";
import {
  buildPairingDeepLink,
  formatPairingCountdown,
  isReachActive,
  isValidPhoneReachableUrl,
  resolveConfiguredReachableUrl,
  secondsUntilIso,
} from "./settings/qrMatrixUtils";

const PAIRING_TTL_SECONDS = 600;
const RELAY_SERVE_COMMAND = "cccc relay serve --listen 0.0.0.0:8787";

type ScopePresetId = "full" | "reply" | "read";

const SCOPE_PRESETS: ReadonlyArray<{ id: ScopePresetId; scopes: DeviceScope[] }> = [
  { id: "full", scopes: ["read", "reply", "approve"] },
  { id: "reply", scopes: ["read", "reply"] },
  { id: "read", scopes: ["read"] },
];

type WizardView = "loading" | "connect" | "scan" | "devices";
type ConnectMethod = "lan" | "relay";

function isLoopbackHost(host: string | undefined | null): boolean {
  const norm = String(host || "")
    .trim()
    .toLowerCase();
  return !norm || norm === "127.0.0.1" || norm === "localhost" || norm === "::1";
}

function isRemoteReachableFromState(
  remote: RemoteAccessState | null,
  relay: RelaySettingsView | null,
  detectedUrl?: string,
): boolean {
  if (relay?.enabled && relay.connected) return true;
  if (detectedUrl) return true;
  if (!remote) return false;
  if (remote.status === "running" && remote.endpoint && !remote.restart_required) {
    return true;
  }
  const exposure = String(remote.diagnostics?.exposure_class || "")
    .trim()
    .toLowerCase();
  if (exposure === "private" || exposure === "public") return true;
  if (remote.diagnostics?.web_host && !isLoopbackHost(remote.diagnostics.web_host)) {
    return true;
  }
  return false;
}

function formatPairedTime(iso: string | null | undefined, locale: string): string {
  if (!iso) return "";
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return "";
  return new Date(ms).toLocaleString(locale, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export interface ConnectPhoneModalProps {
  open: boolean;
  isDark: boolean;
  onClose: () => void;
  onOpenFullSettings?: () => void;
}

/**
 * 一级「连接手机」分步引导弹窗：
 * - 打开自动探测局域网可达性与加密中转状态：已打通直接生成白底高清矢量二维码，未打通则先走第 1 步引导打通；
 * - 敏感配对会话仅驻留内存，关闭弹窗或切换权限档位时严格按序号丢弃过期响应并立即清零。
 */
export function ConnectPhoneModal({
  open,
  isDark,
  onClose,
  onOpenFullSettings,
}: ConnectPhoneModalProps) {
  const { t, i18n } = useTranslation(["modals", "common"]);
  const [view, setView] = useState<WizardView>("loading");
  const [showStepper, setShowStepper] = useState(false);
  const [method, setMethod] = useState<ConnectMethod>("lan");

  const [remoteState, setRemoteState] = useState<RemoteAccessState | null>(null);
  const [membershipState, setMembershipState] = useState<MembershipState | null>(null);
  const [relayState, setRelayState] = useState<RelaySettingsView | null>(null);
  const [autoBaseUrl, setAutoBaseUrl] = useState<string>("");
  const [devices, setDevices] = useState<PairedDeviceView[]>([]);
  const [unsupported, setUnsupported] = useState(false);

  // 第 2 步：二维码配对会话（仅驻留内存）
  const [preset, setPreset] = useState<ScopePresetId>("full");
  const [session, setSession] = useState<PairingSessionResponse | null>(null);
  const [creatingQr, setCreatingQr] = useState(false);
  const [revokingQr, setRevokingQr] = useState(false);
  const [qrRevoked, setQrRevoked] = useState(false);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [copiedLink, setCopiedLink] = useState(false);
  const [copiedCmd, setCopiedCmd] = useState<string | null>(null);
  const [error, setError] = useState("");

  // 第 1 步：局域网 & 加密中转表单状态
  const [lanBusy, setLanBusy] = useState(false);
  const [lanRestartHint, setLanRestartHint] = useState(false);
  const [showManualUrl, setShowManualUrl] = useState(false);
  const [manualBaseUrl, setManualBaseUrl] = useState("");
  const [relayUrl, setRelayUrl] = useState("");
  const [relayToken, setRelayToken] = useState("");
  const [relayBusy, setRelayBusy] = useState(false);
  const [relayPolling, setRelayPolling] = useState(false);
  const [showSelfHostHelp, setShowSelfHostHelp] = useState(false);
  const [revokingId, setRevokingId] = useState<string | null>(null);

  const openRef = useRef(open);
  openRef.current = open;
  const requestSeqRef = useRef(0);
  const pollTimerRef = useRef<number | null>(null);

  const stopRelayPoll = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    setRelayPolling(false);
  }, []);

  const clearState = useCallback(() => {
    requestSeqRef.current += 1;
    stopRelayPoll();
    setView("loading");
    setShowStepper(false);
    setMethod("lan");
    setSession(null);
    setCreatingQr(false);
    setRevokingQr(false);
    setQrRevoked(false);
    setError("");
    setCopiedLink(false);
    setCopiedCmd(null);
    setLanBusy(false);
    setLanRestartHint(false);
    setShowManualUrl(false);
    setManualBaseUrl("");
    setAutoBaseUrl("");
    setMembershipState(null);
    setRelayToken("");
    setRelayBusy(false);
    setShowSelfHostHelp(false);
    setRevokingId(null);
    setUnsupported(false);
  }, [stopRelayPoll]);

  const handleClose = useCallback(() => {
    clearState();
    onClose();
  }, [clearState, onClose]);

  const { modalRef } = useModalA11y<HTMLDivElement>(open, handleClose);
  const scrimRef = useScrimEntry<HTMLDivElement>(open);

  const activeScopes = useMemo(
    () => SCOPE_PRESETS.find((item) => item.id === preset)?.scopes ?? SCOPE_PRESETS[0].scopes,
    [preset],
  );

  const generatePairing = useCallback(
    async (
      scopes: DeviceScope[],
      options?: { baseUrlOverride?: string; fallbackToConnect?: boolean },
    ) => {
      const seq = ++requestSeqRef.current;
      setCreatingQr(true);
      setQrRevoked(false);
      setError("");
      setCopiedLink(false);
      try {
        const resp = await createCompanionPairing({
          label: "",
          scopes,
          ttl_seconds: PAIRING_TTL_SECONDS,
          ...(options?.baseUrlOverride?.trim() ? { base_url: options.baseUrlOverride.trim() } : {}),
        });
        if (!openRef.current || seq !== requestSeqRef.current) return false;
        if (!resp.ok) {
          if (isCompanionRouteUnsupported(resp)) {
            setUnsupported(true);
            setView("connect");
            return false;
          }
          setError(resp.error.message || t("connectPhone.qrFailed"));
          return false;
        }
        const canScan = resp.result.lan_reachable !== false || Boolean(resp.result.relay_reachable);
        if (!canScan && options?.fallbackToConnect) {
          setSession(null);
          setShowStepper(true);
          setView("connect");
          return false;
        }
        setSession(resp.result);
        setNowMs(Date.now());
        setView("scan");
        return true;
      } catch {
        if (!openRef.current || seq !== requestSeqRef.current) return false;
        setError(t("connectPhone.qrFailed"));
        return false;
      } finally {
        if (openRef.current && seq === requestSeqRef.current) {
          setCreatingQr(false);
        }
      }
    },
    [t],
  );

  const probeStatus = useCallback(
    async (autoGenerateIfReady: boolean) => {
      const seq = ++requestSeqRef.current;
      setView("loading");
      setError("");
      setLanRestartHint(false);
      try {
        const [remoteRes, membershipRes, relayRes, devicesRes] = await Promise.allSettled([
          fetchRemoteAccessState(),
          typeof fetchMembership === "function"
            ? fetchMembership()
            : Promise.resolve({ ok: false as const }),
          fetchRelaySettings(),
          fetchCompanionDevices(),
        ]);
        if (!openRef.current || seq !== requestSeqRef.current) return;

        const nextRemote =
          remoteRes.status === "fulfilled" && remoteRes.value.ok
            ? remoteRes.value.result.remote_access
            : null;
        const nextMembership =
          membershipRes.status === "fulfilled" && membershipRes.value.ok
            ? membershipRes.value.result.membership
            : null;
        const nextRelay =
          relayRes.status === "fulfilled" && relayRes.value.ok ? relayRes.value.result : null;
        const nextDevices =
          devicesRes.status === "fulfilled" && devicesRes.value.ok
            ? devicesRes.value.result.devices.filter((d) => !d.revoked_at)
            : [];

        if (
          devicesRes.status === "fulfilled" &&
          !devicesRes.value.ok &&
          isCompanionRouteUnsupported(devicesRes.value)
        ) {
          setUnsupported(true);
        }

        const detectedUrl = resolveConfiguredReachableUrl(nextRemote, nextMembership);
        setRemoteState(nextRemote);
        setMembershipState(nextMembership);
        setRelayState(nextRelay);
        setAutoBaseUrl(detectedUrl || "");
        setDevices(nextDevices);
        if (nextRelay?.relay_url) setRelayUrl(nextRelay.relay_url);

        const ready = isRemoteReachableFromState(nextRemote, nextRelay, detectedUrl);
        if (ready && autoGenerateIfReady) {
          setShowStepper(false);
          await generatePairing(activeScopes, {
            baseUrlOverride: detectedUrl,
            fallbackToConnect: true,
          });
        } else {
          setShowStepper(true);
          setMethod(nextRelay?.enabled && !nextRelay.connected ? "relay" : "lan");
          setView("connect");
        }
      } catch {
        if (!openRef.current || seq !== requestSeqRef.current) return;
        setShowStepper(true);
        setView("connect");
      }
    },
    [activeScopes, generatePairing],
  );

  useEffect(() => {
    if (!open) {
      clearState();
      return;
    }
    void probeStatus(true);
    // 仅在 open 变为 true 时自动探测一次
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    if (!open || view !== "scan" || !session) return undefined;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [open, session, view]);

  const handleSelectPreset = (nextPreset: ScopePresetId) => {
    if (nextPreset === preset) return;
    setPreset(nextPreset);
    const nextScopes = SCOPE_PRESETS.find((item) => item.id === nextPreset)?.scopes ?? activeScopes;
    const baseOverride = manualBaseUrl.trim() || autoBaseUrl || undefined;
    void generatePairing(nextScopes, { baseUrlOverride: baseOverride });
  };

  const handleCopyText = async (text: string, key: "link" | string) => {
    const ok = await copyTextToClipboard(text);
    if (!ok) {
      setError(t("connectPhone.copyFailed"));
      return;
    }
    if (key === "link") {
      setCopiedLink(true);
      window.setTimeout(() => setCopiedLink(false), 1800);
    } else {
      setCopiedCmd(key);
      window.setTimeout(() => setCopiedCmd(null), 1800);
    }
  };

  const reachActive = isReachActive(remoteState, membershipState);
  const needsAdminToken = Boolean(
    remoteState?.diagnostics?.remote_listener_auth_required &&
    !remoteState?.diagnostics?.admin_access_token_present,
  );

  const handleEnableLan = async () => {
    if (lanBusy) return;
    setLanBusy(true);
    setError("");
    setLanRestartHint(false);
    try {
      // 若后端要求先配置管理员访问口令，则先静默创建一个默认管理员口令再开启局域网监听。
      if (needsAdminToken) {
        const tokResp = await createAccessToken("owner", true, []);
        if (!openRef.current) return;
        if (!tokResp.ok) {
          setError(tokResp.error.message || t("connectPhone.lanTokenRequired"));
          return;
        }
      }
      const existingPort = Number(remoteState?.diagnostics?.web_port || 8848);
      const port = Number.isFinite(existingPort) && existingPort > 0 ? existingPort : 8848;
      const saveResp = await updateRemoteAccessConfig({
        provider: "manual",
        mode: "lan",
        enabled: true,
        requireAccessToken: true,
        webHost: "0.0.0.0",
        webPort: port,
      });
      if (!openRef.current) return;
      if (!saveResp.ok || !saveResp.result?.remote_access) {
        setError(saveResp.error?.message || t("connectPhone.lanEnableFailed"));
        return;
      }
      const updated = saveResp.result.remote_access;
      setRemoteState(updated);

      if (updated.restart_required && updated.apply_supported) {
        const applyResp = await applyRemoteAccess();
        if (!openRef.current) return;
        if (!applyResp.ok) {
          setError(applyResp.error?.message || t("connectPhone.lanApplyFailed"));
          return;
        }
        // 等待服务热重载后自动进入扫码步
        for (let attempt = 0; attempt < 10; attempt += 1) {
          await new Promise((resolve) => window.setTimeout(resolve, 600));
          if (!openRef.current) return;
          try {
            const check = await fetchRemoteAccessState();
            if (check.ok && !check.result.remote_access.restart_required) {
              setRemoteState(check.result.remote_access);
              await generatePairing(activeScopes);
              return;
            }
          } catch {
            // 重载切换中短暂连接断开属正常现象，继续重试
          }
        }
        setLanRestartHint(true);
        return;
      }

      if (updated.restart_required) {
        setLanRestartHint(true);
        return;
      }

      await generatePairing(activeScopes);
    } catch {
      if (openRef.current) setError(t("connectPhone.lanEnableFailed"));
    } finally {
      if (openRef.current) setLanBusy(false);
    }
  };

  const handleConnectRelay = async () => {
    const trimmedUrl = relayUrl.trim();
    if (!trimmedUrl || relayBusy) return;
    stopRelayPoll();
    setRelayBusy(true);
    setError("");
    try {
      const resp = await updateRelaySettings({
        enabled: true,
        relay_url: trimmedUrl,
        ...(relayToken.trim() ? { auth_token: relayToken.trim() } : {}),
      });
      if (!openRef.current) return;
      if (!resp.ok) {
        setError(resp.error.message || t("connectPhone.relaySaveFailed"));
        return;
      }
      setRelayState(resp.result);
      setRelayToken("");
      if (resp.result.connected) {
        await generatePairing(activeScopes);
        return;
      }

      // 后端异步建连，短轮询（500ms 起步）等待已连接后自动进入第 2 步出码
      setRelayPolling(true);
      let attempt = 0;
      const poll = async () => {
        if (!openRef.current) return;
        attempt += 1;
        try {
          const next = await fetchRelaySettings();
          if (!openRef.current) return;
          if (next.ok) {
            setRelayState(next.result);
            if (next.result.connected) {
              stopRelayPoll();
              await generatePairing(activeScopes);
              return;
            }
            if (next.result.last_error && attempt >= 4) {
              stopRelayPoll();
              setError(next.result.last_error);
              return;
            }
          }
        } catch {
          // 忽略单次轮询抖动
        }
        if (attempt >= 8) {
          stopRelayPoll();
          setError(t("connectPhone.relayConnectTimeout"));
          return;
        }
        pollTimerRef.current = window.setTimeout(() => void poll(), Math.min(2000, 500 * attempt));
      };
      pollTimerRef.current = window.setTimeout(() => void poll(), 500);
    } catch {
      if (openRef.current) setError(t("connectPhone.relaySaveFailed"));
    } finally {
      if (openRef.current) setRelayBusy(false);
    }
  };

  const handleRevokePairing = async () => {
    if (revokingQr || creatingQr || !session) return;
    setRevokingQr(true);
    setError("");
    try {
      const resp = await revokeCompanionPairings();
      if (!openRef.current) return;
      if (!resp.ok) {
        setError(resp.error.message || t("connectPhone.revokeQrFailed"));
        return;
      }
      setQrRevoked(true);
      setCopiedLink(false);
    } catch {
      if (openRef.current) setError(t("connectPhone.revokeQrFailed"));
    } finally {
      if (openRef.current) setRevokingQr(false);
    }
  };

  const handleRevokeDevice = async (deviceId: string) => {
    if (revokingId) return;
    setRevokingId(deviceId);
    setError("");
    try {
      const resp = await revokeCompanionDevice(deviceId);
      if (!openRef.current) return;
      if (!resp.ok) {
        setError(resp.error.message || t("connectPhone.revokeFailed"));
        return;
      }
      setDevices((prev) => prev.filter((d) => d.device_id !== deviceId));
    } catch {
      if (openRef.current) setError(t("connectPhone.revokeFailed"));
    } finally {
      if (openRef.current) setRevokingId(null);
    }
  };

  if (!open) return null;

  const remainingSeconds = session ? secondsUntilIso(session.expires_at, nowMs) : 0;
  const expired = Boolean(session) && (qrRevoked || remainingSeconds <= 0);
  const lanReachable = session ? session.lan_reachable !== false : false;
  const relayReachable = Boolean(session?.relay_reachable);

  const inputClass = classNames(
    "w-full rounded-lg border px-3 py-2 text-sm outline-none transition-colors",
    isDark
      ? "border-white/[0.1] bg-white/[0.04] text-[var(--color-text-primary)] placeholder:text-[var(--color-text-tertiary)] focus:border-white/[0.24]"
      : "border-black/[0.1] bg-black/[0.02] text-[var(--color-text-primary)] placeholder:text-[var(--color-text-tertiary)] focus:border-black/[0.25]",
  );

  return (
    <BodyPortal>
      <div
        ref={scrimRef}
        className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-3 backdrop-blur-[2px] sm:p-4"
        onClick={(event) => {
          if (event.target === event.currentTarget) handleClose();
        }}
      >
        <div
          ref={modalRef}
          role="dialog"
          aria-modal="true"
          aria-labelledby="connect-phone-modal-title"
          data-connect-phone-modal
          data-connect-phone-view={view}
          className="glass-modal flex max-h-[90dvh] w-full max-w-[440px] flex-col overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-elevated)] shadow-2xl"
        >
          {/* 顶部极简标题栏 */}
          <div className="flex items-start justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-5 py-4">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <Smartphone
                  className="h-[18px] w-[18px] shrink-0 text-[var(--color-text-secondary)]"
                  strokeWidth={1.7}
                  aria-hidden="true"
                />
                <h2
                  id="connect-phone-modal-title"
                  className="truncate text-[15px] font-semibold text-[var(--color-text-primary)]"
                >
                  {view === "devices" ? t("connectPhone.devicesTitle") : t("connectPhone.title")}
                </h2>
              </div>
              {showStepper && view !== "devices" ? (
                <div className="mt-2.5 flex items-center gap-2 text-xs" data-connect-phone-stepper>
                  <span
                    className={classNames(
                      "inline-flex items-center gap-1.5 font-medium",
                      view === "connect"
                        ? "text-[var(--color-text-primary)]"
                        : "text-[var(--color-text-tertiary)]",
                    )}
                  >
                    <span
                      className={classNames(
                        "inline-flex h-4 w-4 items-center justify-center rounded-full text-[10px] font-semibold tabular-nums",
                        view === "scan"
                          ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
                          : "bg-[var(--color-text-primary)] text-[var(--color-bg-primary)]",
                      )}
                    >
                      {view === "scan" ? <Check className="h-2.5 w-2.5" strokeWidth={2.5} /> : "1"}
                    </span>
                    <span>{t("connectPhone.stepConnect")}</span>
                  </span>
                  <span aria-hidden="true" className="h-px w-4 bg-[var(--glass-border-subtle)]" />
                  <span
                    className={classNames(
                      "inline-flex items-center gap-1.5 font-medium",
                      view === "scan"
                        ? "text-[var(--color-text-primary)]"
                        : "text-[var(--color-text-tertiary)]",
                    )}
                  >
                    <span
                      className={classNames(
                        "inline-flex h-4 w-4 items-center justify-center rounded-full text-[10px] font-semibold tabular-nums",
                        view === "scan"
                          ? "bg-[var(--color-text-primary)] text-[var(--color-bg-primary)]"
                          : "bg-[var(--glass-tab-bg)] text-[var(--color-text-tertiary)]",
                      )}
                    >
                      2
                    </span>
                    <span>{t("connectPhone.stepScan")}</span>
                  </span>
                </div>
              ) : null}
            </div>
            <button
              type="button"
              onClick={handleClose}
              aria-label={t("common:close")}
              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
            >
              <X className="h-4 w-4" strokeWidth={1.8} />
            </button>
          </div>

          {/* 主体内容区 */}
          <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
            {error ? (
              <div
                role="alert"
                className="mb-3 rounded-lg border border-rose-500/25 bg-rose-500/[0.08] px-3 py-2 text-xs leading-5 text-rose-600 dark:border-rose-400/25 dark:bg-rose-400/10 dark:text-rose-300"
              >
                {error}
              </div>
            ) : null}

            {view === "loading" ? (
              <div className="flex flex-col items-center justify-center gap-2 py-12 text-xs text-[var(--color-text-tertiary)]">
                <RefreshCw className="h-4 w-4 animate-spin opacity-70" />
                <span>{t("connectPhone.checking")}</span>
              </div>
            ) : unsupported ? (
              <div className="space-y-3 py-4 text-sm text-[var(--color-text-secondary)]">
                <p>{t("connectPhone.unsupported")}</p>
              </div>
            ) : view === "connect" ? (
              <div className="space-y-4" data-connect-phone-step="connect">
                {!reachActive && !autoBaseUrl ? (
                  <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
                    {t("connectPhone.connectIntro")}
                  </p>
                ) : null}

                {/* 二选一连接方式 */}
                <div className="space-y-2.5">
                  {/* 选项 1：同一 Wi-Fi 局域网直连 */}
                  <div
                    className={classNames(
                      "rounded-xl border transition-colors",
                      method === "lan"
                        ? "border-[var(--color-text-primary)]/30 bg-[var(--glass-panel-bg)]/55"
                        : "border-[var(--glass-border-subtle)] hover:border-[var(--color-text-tertiary)]/40",
                    )}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setMethod("lan");
                        setError("");
                      }}
                      data-connect-method="lan"
                      className="flex w-full items-start gap-3 px-3.5 py-3 text-left"
                    >
                      <Wifi
                        className="mt-0.5 h-4 w-4 shrink-0 text-[var(--color-text-secondary)]"
                        strokeWidth={1.75}
                      />
                      <span className="min-w-0 flex-1">
                        <span className="flex items-center gap-2 text-sm font-medium text-[var(--color-text-primary)]">
                          <span>{t("connectPhone.lanTitle")}</span>
                          <span className="rounded bg-[var(--glass-tab-bg)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--color-text-secondary)]">
                            {t("connectPhone.recommended")}
                          </span>
                        </span>
                        <span className="mt-0.5 block text-xs text-[var(--color-text-tertiary)]">
                          {t("connectPhone.lanHint")}
                        </span>
                      </span>
                    </button>

                    <SmoothDisclosure open={method === "lan"}>
                      <div className="space-y-3 border-t border-[var(--glass-border-subtle)]/70 px-3.5 pb-3.5 pt-3">
                        {lanRestartHint ? (
                          <div className="space-y-2.5">
                            <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
                              {t("connectPhone.lanRestartHint")}
                            </p>
                            <div className="flex items-center justify-between gap-2 rounded-lg border border-[var(--glass-border-subtle)] bg-black/[0.03] px-2.5 py-1.5 font-mono text-xs dark:bg-white/[0.04]">
                              <span className="truncate text-[var(--color-text-primary)]">
                                cccc
                              </span>
                              <button
                                type="button"
                                onClick={() => void handleCopyText("cccc", "restart")}
                                className="shrink-0 text-[11px] text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                              >
                                {copiedCmd === "restart"
                                  ? t("connectPhone.copied")
                                  : t("common:copy")}
                              </button>
                            </div>
                            <button
                              type="button"
                              onClick={() => void probeStatus(true)}
                              className={cn(
                                buttonVariants({ variant: "default", size: "sm" }),
                                "w-full",
                              )}
                            >
                              {t("connectPhone.recheckAfterRestart")}
                            </button>
                          </div>
                        ) : reachActive ? (
                          <div className="space-y-2.5" data-connect-reach-active>
                            <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
                              {t("connectPhone.reachActiveHint")}
                            </p>
                            {autoBaseUrl ? (
                              <button
                                type="button"
                                disabled={creatingQr}
                                onClick={() =>
                                  void generatePairing(activeScopes, {
                                    baseUrlOverride: autoBaseUrl,
                                  })
                                }
                                data-connect-use-detected-url
                                className={cn(
                                  buttonVariants({ variant: "default", size: "sm" }),
                                  "w-full",
                                )}
                              >
                                {t("connectPhone.useDetectedUrlAction")}
                              </button>
                            ) : (
                              <button
                                type="button"
                                onClick={() => void probeStatus(true)}
                                data-connect-retry-detect
                                className={cn(
                                  buttonVariants({ variant: "default", size: "sm" }),
                                  "w-full",
                                )}
                              >
                                {t("connectPhone.retryDetectAction")}
                              </button>
                            )}
                          </div>
                        ) : (
                          <>
                            {needsAdminToken ? (
                              <p className="text-xs leading-5 text-[var(--color-text-tertiary)]">
                                {t("connectPhone.lanAutoTokenHint")}
                              </p>
                            ) : null}
                            <button
                              type="button"
                              disabled={lanBusy}
                              onClick={() => void handleEnableLan()}
                              data-connect-enable-lan
                              className={cn(
                                buttonVariants({ variant: "default", size: "sm" }),
                                "w-full",
                              )}
                            >
                              {lanBusy
                                ? t("connectPhone.enablingLan")
                                : t("connectPhone.enableLanAction")}
                            </button>

                            <div>
                              <button
                                type="button"
                                onClick={() => setShowManualUrl((prev) => !prev)}
                                className="inline-flex items-center gap-1 text-xs text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                              >
                                {showManualUrl ? (
                                  <ChevronDown className="h-3.5 w-3.5" />
                                ) : (
                                  <ChevronRight className="h-3.5 w-3.5" />
                                )}
                                <span>{t("connectPhone.manualUrlToggle")}</span>
                              </button>
                              <SmoothDisclosure open={showManualUrl}>
                                <div className="mt-2 flex gap-2">
                                  <input
                                    type="url"
                                    value={manualBaseUrl}
                                    onChange={(e) => setManualBaseUrl(e.target.value)}
                                    placeholder="https://cccc.example.com"
                                    className={classNames(inputClass, "flex-1 py-1.5 text-xs")}
                                  />
                                  <button
                                    type="button"
                                    disabled={creatingQr || !manualBaseUrl.trim()}
                                    data-connect-manual-submit
                                    onClick={() => {
                                      if (!isValidPhoneReachableUrl(manualBaseUrl)) {
                                        setError(t("connectPhone.manualUrlInvalid"));
                                        return;
                                      }
                                      void generatePairing(activeScopes, {
                                        baseUrlOverride: manualBaseUrl,
                                      });
                                    }}
                                    className={cn(
                                      buttonVariants({ variant: "outline", size: "sm" }),
                                      "shrink-0",
                                    )}
                                  >
                                    {t("connectPhone.nextStep")}
                                  </button>
                                </div>
                              </SmoothDisclosure>
                            </div>
                          </>
                        )}
                      </div>
                    </SmoothDisclosure>
                  </div>

                  {/* 选项 2：外出跨网 · 加密中转 */}
                  <div
                    className={classNames(
                      "rounded-xl border transition-colors",
                      method === "relay"
                        ? "border-[var(--color-text-primary)]/30 bg-[var(--glass-panel-bg)]/55"
                        : "border-[var(--glass-border-subtle)] hover:border-[var(--color-text-tertiary)]/40",
                    )}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setMethod("relay");
                        setError("");
                      }}
                      data-connect-method="relay"
                      className="flex w-full items-start gap-3 px-3.5 py-3 text-left"
                    >
                      <Globe
                        className="mt-0.5 h-4 w-4 shrink-0 text-[var(--color-text-secondary)]"
                        strokeWidth={1.75}
                      />
                      <span className="min-w-0 flex-1">
                        <span className="block text-sm font-medium text-[var(--color-text-primary)]">
                          {t("connectPhone.relayTitle")}
                        </span>
                        <span className="mt-0.5 block text-xs text-[var(--color-text-tertiary)]">
                          {t("connectPhone.relayHint")}
                        </span>
                      </span>
                    </button>

                    <SmoothDisclosure open={method === "relay"}>
                      <div className="space-y-2.5 border-t border-[var(--glass-border-subtle)]/70 px-3.5 pb-3.5 pt-3">
                        <input
                          type="url"
                          value={relayUrl}
                          onChange={(e) => setRelayUrl(e.target.value)}
                          placeholder="https://relay.example.com"
                          aria-label={t("connectPhone.relayUrlLabel")}
                          className={inputClass}
                        />
                        <input
                          type="password"
                          value={relayToken}
                          onChange={(e) => setRelayToken(e.target.value)}
                          placeholder={
                            relayState?.auth_token_configured
                              ? t("connectPhone.relayTokenSavedPlaceholder")
                              : t("connectPhone.relayTokenPlaceholder")
                          }
                          aria-label={t("connectPhone.relayTokenLabel")}
                          className={inputClass}
                        />
                        <button
                          type="button"
                          disabled={relayBusy || relayPolling || !relayUrl.trim()}
                          onClick={() => void handleConnectRelay()}
                          data-connect-relay-submit
                          className={cn(
                            buttonVariants({ variant: "default", size: "sm" }),
                            "w-full",
                          )}
                        >
                          {relayBusy || relayPolling
                            ? t("connectPhone.relayConnecting")
                            : t("connectPhone.relayConnectAction")}
                        </button>

                        <div>
                          <button
                            type="button"
                            onClick={() => setShowSelfHostHelp((prev) => !prev)}
                            className="inline-flex items-center gap-1 text-xs text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                          >
                            {showSelfHostHelp ? (
                              <ChevronDown className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronRight className="h-3.5 w-3.5" />
                            )}
                            <span>{t("connectPhone.selfHostToggle")}</span>
                          </button>
                          <SmoothDisclosure open={showSelfHostHelp}>
                            <div className="mt-2 flex items-center justify-between gap-2 rounded-lg border border-[var(--glass-border-subtle)] bg-black/[0.03] px-2.5 py-1.5 font-mono text-[11px] dark:bg-white/[0.04]">
                              <span className="truncate text-[var(--color-text-secondary)]">
                                {RELAY_SERVE_COMMAND}
                              </span>
                              <button
                                type="button"
                                onClick={() => void handleCopyText(RELAY_SERVE_COMMAND, "relay")}
                                className="shrink-0 text-[11px] text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                              >
                                {copiedCmd === "relay"
                                  ? t("connectPhone.copied")
                                  : t("common:copy")}
                              </button>
                            </div>
                          </SmoothDisclosure>
                        </div>
                      </div>
                    </SmoothDisclosure>
                  </div>
                </div>
              </div>
            ) : view === "devices" ? (
              <div className="space-y-3" data-connect-phone-step="devices">
                {devices.length === 0 ? (
                  <p className="py-6 text-center text-xs text-[var(--color-text-tertiary)]">
                    {t("connectPhone.noDevices")}
                  </p>
                ) : (
                  <ul className="divide-y divide-[var(--glass-border-subtle)]">
                    {devices.map((device) => (
                      <li
                        key={device.device_id}
                        className="flex items-center justify-between gap-3 py-2.5"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-sm font-medium text-[var(--color-text-primary)]">
                            {device.device_name || device.device_id}
                          </div>
                          <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-[var(--color-text-tertiary)]">
                            <span>{device.scopes.join(" / ")}</span>
                            {device.paired_at ? (
                              <>
                                <span aria-hidden="true">·</span>
                                <span>{formatPairedTime(device.paired_at, i18n.language)}</span>
                              </>
                            ) : null}
                          </div>
                        </div>
                        <button
                          type="button"
                          disabled={revokingId === device.device_id}
                          onClick={() => void handleRevokeDevice(device.device_id)}
                          className="inline-flex h-7 shrink-0 items-center gap-1 rounded-md px-2 text-xs text-rose-600 transition-colors hover:bg-rose-500/10 disabled:opacity-50 dark:text-rose-400 dark:hover:bg-rose-400/15"
                        >
                          <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />
                          <span>{t("connectPhone.revoke")}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            ) : (
              /* 第 2 步：手机扫码配对 */
              <div className="flex flex-col items-center gap-4" data-connect-phone-step="scan">
                {/* 3 档极简权限分段切换 */}
                <div
                  role="radiogroup"
                  aria-label={t("connectPhone.permissionLabel")}
                  className="grid w-full grid-cols-3 rounded-lg bg-[var(--glass-tab-bg)] p-0.5 text-xs"
                >
                  {SCOPE_PRESETS.map((item) => {
                    const active = preset === item.id;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        disabled={creatingQr}
                        data-connect-scope-preset={item.id}
                        onClick={() => handleSelectPreset(item.id)}
                        className={classNames(
                          "rounded-[7px] px-2 py-1.5 font-medium transition-colors",
                          active
                            ? "bg-[var(--color-bg-elevated)] text-[var(--color-text-primary)] shadow-xs"
                            : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-secondary)]",
                        )}
                      >
                        {t(`connectPhone.presets.${item.id}`)}
                      </button>
                    );
                  })}
                </div>

                {/* 白底高清矢量二维码 */}
                {session ? (
                  <QrMatrixSvg
                    value={session.qr_payload}
                    label={t("connectPhone.qrAriaLabel")}
                    expired={expired}
                  />
                ) : (
                  <div className="flex h-52 w-52 items-center justify-center rounded-xl border border-[var(--glass-border-subtle)] text-xs text-[var(--color-text-tertiary)]">
                    <RefreshCw className="h-4 w-4 animate-spin opacity-60" />
                  </div>
                )}

                {/* 连接路径状态与倒计时 */}
                {session ? (
                  <div className="flex w-full flex-col items-center gap-1.5 text-center">
                    <div className="inline-flex max-w-full items-center gap-1.5 text-xs text-[var(--color-text-secondary)]">
                      <span
                        aria-hidden="true"
                        className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-500 dark:bg-emerald-400"
                      />
                      <span className="truncate">
                        {!lanReachable && relayReachable
                          ? t("connectPhone.routeRelayOnly")
                          : lanReachable && relayReachable
                            ? t("connectPhone.routeDual")
                            : reachActive || Boolean(session.base_url?.startsWith("https://"))
                              ? t("connectPhone.routePublic")
                              : t("connectPhone.routeLanOnly")}
                      </span>
                    </div>
                    {session.base_url || session.relay_url ? (
                      <span className="max-w-full truncate font-mono text-[11px] text-[var(--color-text-tertiary)]">
                        {!lanReachable && relayReachable
                          ? session.relay_url
                          : session.base_url || session.relay_url}
                      </span>
                    ) : null}

                    <div className="mt-1 flex flex-wrap items-center justify-center gap-2 text-xs">
                      <span
                        className={classNames(
                          "tabular-nums",
                          expired
                            ? "font-medium text-amber-600 dark:text-amber-400"
                            : "text-[var(--color-text-tertiary)]",
                        )}
                      >
                        {qrRevoked
                          ? t("connectPhone.qrRevoked")
                          : expired
                            ? t("connectPhone.qrExpired")
                            : t("connectPhone.expiresIn", {
                                time: formatPairingCountdown(remainingSeconds),
                              })}
                      </span>
                      <button
                        type="button"
                        disabled={creatingQr || revokingQr}
                        data-connect-refresh-qr
                        onClick={() =>
                          void generatePairing(activeScopes, {
                            baseUrlOverride: manualBaseUrl.trim() || autoBaseUrl || undefined,
                          })
                        }
                        aria-label={t("connectPhone.refreshQr")}
                        title={t("connectPhone.refreshQr")}
                        className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]"
                      >
                        <RefreshCw
                          className={classNames("h-3.5 w-3.5", creatingQr && "animate-spin")}
                        />
                      </button>
                      <button
                        type="button"
                        disabled={expired || !session.qr_payload || revokingQr}
                        onClick={() => void handleCopyText(buildPairingDeepLink(session), "link")}
                        data-connect-copy-link
                        className="inline-flex items-center gap-1 rounded-md border border-[var(--glass-border-subtle)] px-2 py-0.5 text-xs text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:opacity-45"
                      >
                        {copiedLink ? (
                          <Check className="h-3 w-3 text-emerald-500" />
                        ) : (
                          <Copy className="h-3 w-3" />
                        )}
                        <span>
                          {copiedLink ? t("connectPhone.copied") : t("connectPhone.copyLink")}
                        </span>
                      </button>
                      {!expired ? (
                        <button
                          type="button"
                          disabled={revokingQr || creatingQr}
                          onClick={() => void handleRevokePairing()}
                          data-connect-revoke-qr
                          className="inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-xs text-[var(--color-text-tertiary)] transition-colors hover:bg-rose-500/10 hover:text-rose-600 disabled:opacity-45 dark:hover:text-rose-400"
                        >
                          {revokingQr ? t("connectPhone.revokingQr") : t("connectPhone.revokeQr")}
                        </button>
                      ) : null}
                    </div>
                  </div>
                ) : null}

                {/* 2 步极简扫码指引 */}
                <ol className="w-full space-y-1.5 border-t border-[var(--glass-border-subtle)] pt-3 text-xs leading-5 text-[var(--color-text-tertiary)]">
                  <li className="flex items-start gap-2">
                    <span className="mt-0.5 inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-[var(--glass-tab-bg)] text-[10px] font-semibold tabular-nums text-[var(--color-text-secondary)]">
                      1
                    </span>
                    <span>{t("connectPhone.guideStep1")}</span>
                  </li>
                  <li className="flex items-start gap-2">
                    <span className="mt-0.5 inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-[var(--glass-tab-bg)] text-[10px] font-semibold tabular-nums text-[var(--color-text-secondary)]">
                      2
                    </span>
                    <span>{t("connectPhone.guideStep2")}</span>
                  </li>
                </ol>
              </div>
            )}
          </div>

          {/* 底部轻量次要操作栏 */}
          <div className="flex items-center justify-between gap-2 border-t border-[var(--glass-border-subtle)] px-5 py-3 text-xs">
            <div className="flex items-center gap-3">
              {view === "scan" ? (
                <button
                  type="button"
                  onClick={() => {
                    setShowStepper(true);
                    setView("connect");
                  }}
                  data-connect-switch-method
                  className="text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
                >
                  {t("connectPhone.switchMethod")}
                </button>
              ) : view === "devices" ? (
                <button
                  type="button"
                  onClick={() => setView(session ? "scan" : "connect")}
                  className="text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
                >
                  ← {t("connectPhone.backToPairing")}
                </button>
              ) : session ? (
                <button
                  type="button"
                  onClick={() => setView("scan")}
                  className="text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
                >
                  {t("connectPhone.backToQr")}
                </button>
              ) : null}

              {view !== "devices" && !unsupported ? (
                <button
                  type="button"
                  onClick={() => setView("devices")}
                  data-connect-open-devices
                  className="text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
                >
                  {t("connectPhone.pairedDevices", { count: devices.length })}
                </button>
              ) : null}
            </div>

            {onOpenFullSettings ? (
              <button
                type="button"
                onClick={onOpenFullSettings}
                className="text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
              >
                {t("connectPhone.openRemoteSettings")}
              </button>
            ) : null}
          </div>
        </div>
      </div>
    </BodyPortal>
  );
}
