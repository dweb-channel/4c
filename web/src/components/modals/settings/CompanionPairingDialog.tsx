import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import QRCode from "qrcode";
import { BodyPortal } from "../../ui/BodyPortal";
import { buttonVariants } from "../../ui/button-variants";
import { cn } from "../../../lib/utils";
import { useScrimEntry } from "../../ui/useScrimEntry";
import { useModalA11y } from "../../../hooks/useModalA11y";
import {
  ALL_DEVICE_SCOPES,
  createCompanionPairing,
  type DeviceScope,
  type PairingSessionResponse,
} from "../../../services/api/companion";
import { copyTextToClipboard } from "../../../utils/copy";
import { SettingsNotice } from "./SettingsKit";
import {
  inputClass,
  labelClass,
  preClass,
  secondaryButtonClass,
  settingsDialogBodyClass,
  settingsDialogFooterClass,
  settingsDialogHeaderClass,
} from "./types";

const DEFAULT_PAIRING_TTL_SECONDS = 300;
const QR_QUIET_ZONE = 3;

function buildQrSvgData(value: string): { size: number; path: string } | null {
  const content = value.trim();
  if (!content) return null;
  try {
    const qr = QRCode.create(content, { errorCorrectionLevel: "M" });
    const count = qr.modules.size;
    const parts: string[] = [];
    for (let row = 0; row < count; row += 1) {
      for (let col = 0; col < count; col += 1) {
        if (qr.modules.get(row, col)) {
          parts.push(`M${col + QR_QUIET_ZONE},${row + QR_QUIET_ZONE}h1v1h-1z`);
        }
      }
    }
    return { size: count + QR_QUIET_ZONE * 2, path: parts.join("") };
  } catch {
    return null;
  }
}

function formatCountdown(seconds: number): string {
  const clamped = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(clamped / 60);
  const secs = clamped % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

function secondsUntil(iso: string, nowMs: number): number {
  const target = Date.parse(iso);
  if (!Number.isFinite(target)) return 0;
  return Math.max(0, Math.ceil((target - nowMs) / 1000));
}

function QrMatrixSvg({
  value,
  label,
  expired,
}: {
  value: string;
  label: string;
  expired: boolean;
}) {
  const svg = useMemo(() => buildQrSvgData(value), [value]);
  if (!svg) return null;
  return (
    <div
      className={`inline-flex items-center justify-center rounded-xl border border-black/10 bg-white p-3 shadow-sm transition-opacity ${
        expired ? "opacity-35" : ""
      }`}
    >
      <svg
        role="img"
        aria-label={label}
        viewBox={`0 0 ${svg.size} ${svg.size}`}
        shapeRendering="crispEdges"
        className="h-48 w-48 sm:h-52 sm:w-52"
        data-companion-qr-svg
      >
        <rect width={svg.size} height={svg.size} fill="#ffffff" />
        <path d={svg.path} fill="#111827" />
      </svg>
    </div>
  );
}

export function CompanionPairingDialog({
  open,
  isDark,
  onClose,
  onCompleted,
}: {
  open: boolean;
  isDark: boolean;
  onClose: () => void;
  onCompleted: () => void;
}) {
  const { t } = useTranslation(["settings", "common"]);
  const [label, setLabel] = useState("");
  const [scopes, setScopes] = useState<DeviceScope[]>([...ALL_DEVICE_SCOPES]);
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState("");
  // 配对会话仅驻留内存，关闭弹窗立即清零，不写入任何本地持久化存储。
  const [session, setSession] = useState<PairingSessionResponse | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [copied, setCopied] = useState(false);
  const [showPayload, setShowPayload] = useState(false);
  const [editingBaseUrl, setEditingBaseUrl] = useState(false);
  const [customBaseUrl, setCustomBaseUrl] = useState("");
  const openRef = useRef(open);
  openRef.current = open;
  // 防止关闭弹窗或重新发起后，旧请求的敏感配对凭据回写到状态中。
  const requestSeqRef = useRef(0);

  const clearSensitiveState = useCallback(() => {
    requestSeqRef.current += 1;
    setSession(null);
    setError("");
    setCopied(false);
    setShowPayload(false);
    setEditingBaseUrl(false);
    setCustomBaseUrl("");
    setCreating(false);
    setLabel("");
    setScopes([...ALL_DEVICE_SCOPES]);
  }, []);

  const handleClose = useCallback(() => {
    const hadSession = session !== null;
    clearSensitiveState();
    onClose();
    if (hadSession) onCompleted();
  }, [clearSensitiveState, onClose, onCompleted, session]);

  useEffect(() => {
    if (!open) clearSensitiveState();
  }, [clearSensitiveState, open]);

  useEffect(() => {
    if (!open || !session) return undefined;
    setNowMs(Date.now());
    const timer = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [open, session]);

  const { modalRef } = useModalA11y<HTMLDivElement>(open, handleClose);
  const scrimRef = useScrimEntry<HTMLDivElement>(open);

  const toggleScope = useCallback((scope: DeviceScope) => {
    setScopes((prev) =>
      prev.includes(scope)
        ? prev.filter((item) => item !== scope)
        : ALL_DEVICE_SCOPES.filter((item) => item === scope || prev.includes(item)),
    );
  }, []);

  const handleCreate = useCallback(
    async (baseUrlOverride?: string) => {
      if (scopes.length === 0 || creating) return;
      const seq = ++requestSeqRef.current;
      const trimmedBaseUrl = baseUrlOverride?.trim();
      setCreating(true);
      setError("");
      setCopied(false);
      setShowPayload(false);
      try {
        const resp = await createCompanionPairing({
          label: label.trim(),
          scopes,
          ttl_seconds: DEFAULT_PAIRING_TTL_SECONDS,
          ...(trimmedBaseUrl ? { base_url: trimmedBaseUrl } : {}),
        });
        if (!openRef.current || seq !== requestSeqRef.current) return;
        if (!resp.ok) {
          setError(resp.error.message || t("webAccess.companion.pairingFailed"));
          return;
        }
        setSession(resp.result);
        setEditingBaseUrl(false);
        setCustomBaseUrl(resp.result.lan_reachable === false ? "" : resp.result.base_url || "");
        setNowMs(Date.now());
      } catch {
        if (!openRef.current || seq !== requestSeqRef.current) return;
        setError(t("webAccess.companion.pairingFailed"));
      } finally {
        if (openRef.current && seq === requestSeqRef.current) {
          setCreating(false);
        }
      }
    },
    [creating, label, scopes, t],
  );

  const handleCopyPayload = useCallback(async () => {
    if (!session?.qr_payload) return;
    const ok = await copyTextToClipboard(session.qr_payload);
    if (ok) {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } else {
      setShowPayload(true);
      setError(t("webAccess.companion.copyFailed"));
    }
  }, [session, t]);

  if (!open) return null;

  const lanReachable = session ? session.lan_reachable !== false : true;
  const relayReachable = Boolean(session?.relay_reachable);
  const canShowQr = lanReachable || relayReachable;
  const remainingSeconds = session ? secondsUntil(session.expires_at, nowMs) : 0;
  const expired = Boolean(session) && canShowQr && remainingSeconds <= 0;

  return (
    <BodyPortal>
      <div
        ref={scrimRef}
        className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4 backdrop-blur-[2px]"
        onClick={(event) => {
          if (event.target === event.currentTarget) handleClose();
        }}
      >
        <div
          ref={modalRef}
          role="dialog"
          aria-modal="true"
          aria-labelledby="companion-pairing-dialog-title"
          data-companion-pairing-dialog
          className="glass-modal flex max-h-[90dvh] w-full max-w-md flex-col overflow-hidden rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-elevated)] shadow-2xl"
        >
          <div className={`${settingsDialogHeaderClass} justify-between`}>
            <div className="min-w-0">
              <h3
                id="companion-pairing-dialog-title"
                className="text-base font-semibold text-[var(--color-text-primary)]"
              >
                {t("webAccess.companion.pairDialogTitle")}
              </h3>
              <p className="mt-1 text-xs text-[var(--color-text-muted)]">
                {!session
                  ? t("webAccess.companion.pairDialogSubtitle")
                  : canShowQr
                    ? t("webAccess.companion.scanSubtitle")
                    : t("webAccess.companion.unreachableSubtitle")}
              </p>
            </div>
            <button
              type="button"
              onClick={handleClose}
              aria-label={t("common:close")}
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
            >
              ×
            </button>
          </div>

          <div className={`${settingsDialogBodyClass} overflow-y-auto`}>
            {error ? (
              <SettingsNotice tone="error" role="alert" className="mb-3">
                {error}
              </SettingsNotice>
            ) : null}

            {!session ? (
              <div className="space-y-4">
                <div>
                  <label htmlFor="companion-device-label" className={labelClass(isDark)}>
                    {t("webAccess.companion.deviceLabel")}
                  </label>
                  <input
                    id="companion-device-label"
                    type="text"
                    value={label}
                    onChange={(event) => setLabel(event.target.value)}
                    placeholder={t("webAccess.companion.deviceLabelPlaceholder")}
                    className={inputClass(isDark)}
                    maxLength={64}
                    autoFocus
                  />
                </div>

                <div>
                  <div className={labelClass(isDark)}>{t("webAccess.companion.scopesLabel")}</div>
                  <div className="space-y-2">
                    {ALL_DEVICE_SCOPES.map((scope) => {
                      const checked = scopes.includes(scope);
                      return (
                        <label
                          key={scope}
                          className={`flex cursor-pointer items-start gap-2.5 rounded-xl border px-3 py-2.5 transition-colors ${
                            checked
                              ? "border-[var(--color-accent-primary)]/45 bg-[var(--glass-panel-bg)]"
                              : "border-[var(--glass-border-subtle)] bg-transparent hover:bg-[var(--glass-tab-bg-hover)]/40"
                          }`}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => toggleScope(scope)}
                            className="mt-0.5 h-4 w-4 rounded accent-[var(--color-accent-primary)]"
                          />
                          <span className="min-w-0 flex-1">
                            <span className="block text-sm font-medium text-[var(--color-text-primary)]">
                              {t(`webAccess.companion.scopes.${scope}.label`)}
                            </span>
                            <span className="block text-xs text-[var(--color-text-muted)]">
                              {t(`webAccess.companion.scopes.${scope}.hint`)}
                            </span>
                          </span>
                        </label>
                      );
                    })}
                  </div>
                </div>
              </div>
            ) : !canShowQr ? (
              <div className="space-y-4" data-companion-lan-unreachable>
                <SettingsNotice tone="warning" role="status">
                  {t("webAccess.companion.lanUnreachableHint")}
                </SettingsNotice>

                <div className="space-y-2">
                  <label htmlFor="companion-external-base-url" className={labelClass(isDark)}>
                    {t("webAccess.companion.externalUrlLabel")}
                  </label>
                  <input
                    id="companion-external-base-url"
                    type="url"
                    value={customBaseUrl}
                    onChange={(event) => setCustomBaseUrl(event.target.value)}
                    placeholder={t("webAccess.companion.externalUrlPlaceholder")}
                    className={inputClass(isDark)}
                    autoFocus
                  />
                </div>

                <div className="flex justify-end">
                  <button
                    type="button"
                    disabled={creating || !customBaseUrl.trim()}
                    onClick={() => void handleCreate(customBaseUrl)}
                    className={cn(
                      buttonVariants({ variant: "default", size: "sm" }),
                      "min-w-0 whitespace-normal disabled:pointer-events-auto",
                    )}
                  >
                    {creating
                      ? t("webAccess.companion.generating")
                      : t("webAccess.companion.generateWithUrl")}
                  </button>
                </div>
              </div>
            ) : (
              <div className="flex flex-col items-center gap-4">
                <QrMatrixSvg
                  value={session.qr_payload}
                  label={t("webAccess.companion.qrAriaLabel")}
                  expired={expired}
                />

                {!lanReachable && relayReachable ? (
                  <div
                    className="flex w-full flex-col items-center gap-1 text-center text-xs text-[var(--color-text-secondary)]"
                    data-companion-qr-route="relay-only"
                  >
                    <span className="inline-flex items-center gap-1.5 font-medium">
                      <span
                        aria-hidden="true"
                        className="h-1.5 w-1.5 rounded-full bg-emerald-500 dark:bg-emerald-400"
                      />
                      <span>{t("webAccess.companion.relayOnlyRoute")}</span>
                    </span>
                    {session.relay_url ? (
                      <span className="max-w-full truncate font-mono text-[11px] text-[var(--color-text-muted)]">
                        {session.relay_url}
                      </span>
                    ) : null}
                  </div>
                ) : session.base_url ? (
                  <div className="w-full space-y-2" data-companion-qr-base-url>
                    <div className="flex items-center justify-center gap-2 text-xs text-[var(--color-text-muted)]">
                      <span className="max-w-full truncate font-mono text-[11px] text-[var(--color-text-secondary)]">
                        {session.base_url}
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setEditingBaseUrl((prev) => !prev);
                          setCustomBaseUrl(session.base_url || "");
                        }}
                        className="shrink-0 text-[11px] text-[var(--color-text-tertiary)] underline-offset-2 hover:text-[var(--color-text-primary)] hover:underline"
                      >
                        {editingBaseUrl ? t("common:cancel") : t("webAccess.companion.changeUrl")}
                      </button>
                    </div>
                    {relayReachable ? (
                      <p
                        className="text-center text-[11px] text-[var(--color-text-muted)]"
                        data-companion-qr-route="lan-and-relay"
                      >
                        {t("webAccess.companion.dualRoute")}
                      </p>
                    ) : null}
                    {editingBaseUrl ? (
                      <div className="flex flex-col gap-2 sm:flex-row">
                        <input
                          type="url"
                          value={customBaseUrl}
                          onChange={(event) => setCustomBaseUrl(event.target.value)}
                          placeholder={t("webAccess.companion.externalUrlPlaceholder")}
                          aria-label={t("webAccess.companion.externalUrlLabel")}
                          className={`${inputClass(isDark)} flex-1 text-xs`}
                        />
                        <button
                          type="button"
                          disabled={creating || !customBaseUrl.trim()}
                          onClick={() => void handleCreate(customBaseUrl)}
                          className={cn(
                            buttonVariants({ variant: "default", size: "sm" }),
                            "shrink-0 whitespace-nowrap disabled:pointer-events-auto",
                          )}
                        >
                          {creating
                            ? t("webAccess.companion.generating")
                            : t("webAccess.companion.regenerate")}
                        </button>
                      </div>
                    ) : null}
                  </div>
                ) : null}

                <div className="flex flex-wrap items-center justify-center gap-2 text-xs">
                  {expired ? (
                    <span className="font-medium text-amber-600 dark:text-amber-400">
                      {t("webAccess.companion.qrExpired")}
                    </span>
                  ) : (
                    <span
                      className="font-medium tabular-nums text-[var(--color-text-secondary)]"
                      data-companion-qr-countdown
                    >
                      {t("webAccess.companion.expiresIn", {
                        time: formatCountdown(remainingSeconds),
                      })}
                    </span>
                  )}
                  <span aria-hidden="true" className="text-[var(--color-text-tertiary)]">
                    ·
                  </span>
                  <span className="flex flex-wrap items-center gap-1">
                    {session.scopes.map((scope) => (
                      <span
                        key={scope}
                        className="rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-2 py-0.5 text-[11px] font-medium text-[var(--color-text-secondary)]"
                      >
                        {t(`webAccess.companion.scopes.${scope}.short`)}
                      </span>
                    ))}
                  </span>
                </div>

                <div className="flex w-full flex-wrap items-center justify-center gap-2">
                  <button
                    type="button"
                    onClick={() => void handleCopyPayload()}
                    disabled={expired}
                    className={secondaryButtonClass("sm")}
                  >
                    {copied
                      ? t("webAccess.companion.copied")
                      : t("webAccess.companion.copyPayload")}
                  </button>
                  <button
                    type="button"
                    onClick={() => setShowPayload((prev) => !prev)}
                    className={secondaryButtonClass("sm")}
                  >
                    {showPayload
                      ? t("webAccess.companion.hidePayload")
                      : t("webAccess.companion.showPayload")}
                  </button>
                  {expired ? (
                    <button
                      type="button"
                      onClick={() =>
                        void handleCreate(lanReachable ? session.base_url || undefined : undefined)
                      }
                      disabled={creating}
                      className={cn(
                        buttonVariants({ variant: "default", size: "sm" }),
                        "min-w-0 whitespace-normal disabled:pointer-events-auto",
                      )}
                    >
                      {creating
                        ? t("webAccess.companion.generating")
                        : t("webAccess.companion.regenerate")}
                    </button>
                  ) : null}
                </div>

                {showPayload ? (
                  <pre className={`w-full select-all break-all ${preClass(isDark)}`}>
                    {session.qr_payload}
                  </pre>
                ) : null}

                <p className="text-center text-xs text-[var(--color-text-muted)]">
                  {t("webAccess.companion.ephemeralNotice")}
                </p>
              </div>
            )}
          </div>

          <div className={settingsDialogFooterClass}>
            {!session ? (
              <>
                <button type="button" onClick={handleClose} className={secondaryButtonClass("sm")}>
                  {t("common:cancel")}
                </button>
                <button
                  type="button"
                  onClick={() => void handleCreate()}
                  disabled={creating || scopes.length === 0}
                  className={cn(
                    buttonVariants({ variant: "default", size: "sm" }),
                    "min-w-0 whitespace-normal disabled:pointer-events-auto",
                  )}
                >
                  {creating
                    ? t("webAccess.companion.generating")
                    : t("webAccess.companion.generateQr")}
                </button>
              </>
            ) : !canShowQr ? (
              <button type="button" onClick={handleClose} className={secondaryButtonClass("sm")}>
                {t("common:close")}
              </button>
            ) : (
              <button
                type="button"
                onClick={handleClose}
                className={cn(
                  buttonVariants({ variant: "default", size: "sm" }),
                  "min-w-0 whitespace-normal disabled:pointer-events-auto",
                )}
              >
                {t("webAccess.companion.done")}
              </button>
            )}
          </div>
        </div>
      </div>
    </BodyPortal>
  );
}
