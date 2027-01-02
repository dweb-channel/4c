import { useCallback, useEffect, useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import QRCode from "qrcode";
import type { IMStatus, WeixinLoginStatus } from "../../../types";
import { copyTextToClipboard } from "../../../utils/copy";
import { SettingsNotice } from "./SettingsKit";
import {
  dangerButtonClass,
  inputClass,
  labelClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsWorkspaceSoftPanelClass,
} from "./types";

function WeixinQrCode({
  value,
  loadingLabel,
  errorLabel,
}: {
  value: string;
  loadingLabel: string;
  errorLabel: string;
}) {
  const [dataUrl, setDataUrl] = useState("");
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    const content = String(value || "").trim();
    if (!content) return;

    void QRCode.toDataURL(content, {
      errorCorrectionLevel: "M",
      margin: 2,
      width: 320,
      color: { dark: "#334155", light: "#ffffff" },
    })
      .then((nextUrl) => {
        if (cancelled) return;
        setDataUrl(nextUrl);
        setError("");
      })
      .catch((nextError: unknown) => {
        if (cancelled) return;
        setDataUrl("");
        setError(nextError instanceof Error ? nextError.message : String(nextError));
      });

    return () => {
      cancelled = true;
    };
  }, [value]);

  if (error) {
    return (
      <SettingsNotice tone="error" role={null} className="mt-3 break-words">
        {errorLabel}: {error}
      </SettingsNotice>
    );
  }

  if (!dataUrl) {
    return (
      <div className="mt-3 flex h-56 w-56 items-center justify-center rounded-lg border border-black/10 bg-white p-2 text-xs text-[var(--color-text-muted)]">
        {loadingLabel}
      </div>
    );
  }

  return (
    <img
      src={dataUrl}
      alt="Weixin QR Code"
      className="h-56 w-56 rounded-lg border border-black/10 bg-white p-2"
    />
  );
}

interface IMBridgeWeixinSectionProps {
  isDark: boolean;
  imStatus: IMStatus | null;
  imWeixinAccountId: string;
  setImWeixinAccountId: (v: string) => void;
  weixinLoginStatus: WeixinLoginStatus | null;
  weixinAuthorizedChatCount: number;
  imBusy: boolean;
  onStartWeixinLogin: () => void;
  onVerifyWeixin: (verifyCode: string) => void;
  onLogoutWeixin: () => void;
}

export function IMBridgeWeixinSection({
  isDark,
  imStatus,
  imWeixinAccountId,
  setImWeixinAccountId,
  weixinLoginStatus,
  weixinAuthorizedChatCount,
  imBusy,
  onStartWeixinLogin,
  onVerifyWeixin,
  onLogoutWeixin,
}: IMBridgeWeixinSectionProps) {
  const { t } = useTranslation("settings");
  const [weixinQrCopyState, setWeixinQrCopyState] = useState<"idle" | "done" | "failed">("idle");
  const [weixinVerifyCode, setWeixinVerifyCode] = useState("");
  const compactSecondaryButtonClass = secondaryButtonClass("sm");

  const weixinStatus = String(weixinLoginStatus?.status || "")
    .trim()
    .toLowerCase();
  const weixinErrorText = String(weixinLoginStatus?.error || "").trim();
  const weixinLoggedIn = !!weixinLoginStatus?.logged_in;
  const weixinHasQr = !!String(weixinLoginStatus?.qrcode_url || "").trim();
  const weixinHasCustomAdvanced = !!String(imWeixinAccountId || "").trim();

  const onCopyWeixinQrLink = useCallback(async () => {
    const link = String(weixinLoginStatus?.qrcode_url || "").trim();
    if (!link) {
      setWeixinQrCopyState("failed");
      return;
    }
    const ok = await copyTextToClipboard(link);
    setWeixinQrCopyState(ok ? "done" : "failed");
  }, [weixinLoginStatus?.qrcode_url]);

  useEffect(() => {
    if (weixinQrCopyState === "idle") return;
    const timer = window.setTimeout(() => setWeixinQrCopyState("idle"), 1800);
    return () => window.clearTimeout(timer);
  }, [weixinQrCopyState]);

  const getWeixinStatusLabel = () => {
    if (weixinLoggedIn) return t("imBridge.weixinStatusLoggedIn");
    if (weixinStatus === "waiting_scan") return t("imBridge.weixinStatusWaitingScan");
    if (weixinStatus === "scanned") return t("imBridge.weixinStatusScanned");
    if (weixinStatus === "need_verify_code") return t("imBridge.weixinStatusNeedVerifyCode");
    if (weixinStatus === "starting_login") return t("imBridge.weixinStatusStarting");
    if (weixinStatus === "error") return t("imBridge.weixinStatusError");
    return t("imBridge.weixinNotLoggedIn");
  };

  const getWeixinHint = () => {
    if (weixinStatus === "need_verify_code") return t("imBridge.weixinHintNeedVerifyCode");
    if (weixinStatus === "scanned") return t("imBridge.weixinHintScanned");
    if (weixinHasQr || weixinStatus === "waiting_scan") return t("imBridge.weixinHintWaitingScan");
    if (weixinLoggedIn) return t("imBridge.weixinHintLoggedIn");
    if (weixinStatus === "error") return t("imBridge.weixinHintError");
    return t("imBridge.weixinHintIdle");
  };

  const getWeixinAuthorizationBodyKey = () => {
    if (weixinAuthorizedChatCount > 0) return "imBridge.weixinSubscribeBoundBody";
    if (!imStatus?.configured) return "imBridge.weixinSubscribeNeedsConfigBody";
    if (!imStatus.running) return "imBridge.weixinSubscribeNeedsRunningBody";
    return "imBridge.weixinSubscribeNextBody";
  };

  return (
    <>
      <div className={settingsWorkspaceSoftPanelClass(isDark)}>
        <div className="flex items-center justify-between gap-3">
          <div>
            <div className="text-sm font-medium text-[var(--color-text-primary)]">
              {t("imBridge.weixinLoginTitle")}
            </div>
            <div className="mt-2 inline-flex items-center gap-1 text-xs" data-status-label>
              {t("imBridge.weixinLoginStatus")}: {getWeixinStatusLabel()}
            </div>
            {weixinLoginStatus?.account_id && (
              <div className="text-xs mt-2 text-[var(--color-text-muted)]">
                {t("imBridge.weixinCurrentAccount")}: {weixinLoginStatus.account_id}
              </div>
            )}
          </div>
          <div className="flex flex-wrap gap-2">
            <button
              onClick={onStartWeixinLogin}
              disabled={imBusy || !!weixinLoginStatus?.running}
              className={primaryButtonClass(imBusy)}
            >
              {weixinLoggedIn ? t("imBridge.weixinRefreshQr") : t("imBridge.weixinStartLogin")}
            </button>
            <button
              onClick={onLogoutWeixin}
              disabled={imBusy || !weixinLoggedIn}
              className={dangerButtonClass()}
            >
              {t("imBridge.weixinLogout")}
            </button>
          </div>
        </div>
        {weixinErrorText && (
          <SettingsNotice tone="error" role={null} className="mt-3">
            <div className="font-medium">{t("imBridge.weixinErrorDetails")}</div>
            <div className="mt-1 break-words">{weixinErrorText}</div>
            {weixinLoginStatus?.updated_at && (
              <div className="mt-2 text-[var(--color-text-secondary)]">
                {t("imBridge.weixinLastUpdated")}: {weixinLoginStatus.updated_at}
              </div>
            )}
          </SettingsNotice>
        )}
        {weixinLoginStatus?.qrcode_url && (
          <div className="mt-3 flex flex-col items-start gap-2">
            <WeixinQrCode
              value={weixinLoginStatus.qrcode_url}
              loadingLabel={t("imBridge.weixinQrRendering")}
              errorLabel={t("imBridge.weixinQrRenderFailed")}
            />
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <button
                type="button"
                onClick={onCopyWeixinQrLink}
                className={compactSecondaryButtonClass}
              >
                {t("imBridge.weixinCopyQrLink")}
              </button>
              {weixinQrCopyState === "done" && (
                <span className="text-emerald-600" data-status-tone="ok">
                  {t("imBridge.weixinCopySuccess")}
                </span>
              )}
              {weixinQrCopyState === "failed" && (
                <span className="text-red-500" data-status-tone="error">
                  {t("imBridge.weixinCopyFailed")}
                </span>
              )}
            </div>
            <details className={`w-full ${settingsWorkspaceSoftPanelClass(isDark)} px-3 py-2`}>
              <summary className="cursor-pointer text-xs text-[var(--color-text-primary)]">
                {t("imBridge.weixinQrLinkLabel")}
              </summary>
              <p className="mt-2 break-all text-xs text-[var(--color-text-muted)]">
                {weixinLoginStatus.qrcode_url}
              </p>
            </details>
          </div>
        )}
        {!weixinLoginStatus?.qrcode_url && weixinLoginStatus?.qr_ascii && (
          <pre className="mt-3 overflow-auto rounded-lg bg-black/5 p-3 text-[0.625rem] leading-none text-[var(--color-text-secondary)]">
            {weixinLoginStatus.qr_ascii}
          </pre>
        )}
        {(weixinLoginStatus?.verification_required || weixinStatus === "need_verify_code") && (
          <div className="mt-3 flex flex-wrap items-end gap-2">
            <div className="min-w-48 flex-1">
              <label className={labelClass()}>{t("imBridge.weixinVerifyCode")}</label>
              <input
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                value={weixinVerifyCode}
                onChange={(event) => setWeixinVerifyCode(event.target.value.trim())}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && weixinVerifyCode && !imBusy) {
                    onVerifyWeixin(weixinVerifyCode);
                  }
                }}
                placeholder={t("imBridge.weixinVerifyCodePlaceholder")}
                className={inputClass()}
              />
            </div>
            <button
              type="button"
              disabled={imBusy || !weixinVerifyCode}
              onClick={() => onVerifyWeixin(weixinVerifyCode)}
              className={primaryButtonClass(imBusy)}
            >
              {t("imBridge.weixinVerifySubmit")}
            </button>
          </div>
        )}
        <p className="text-xs mt-2 text-[var(--color-text-muted)]">{getWeixinHint()}</p>
        {weixinLoggedIn && (
          <div
            className={`mt-3 ${settingsWorkspaceSoftPanelClass(isDark)} text-xs text-[var(--color-text-muted)]`}
          >
            <div className="font-medium text-[var(--color-text-primary)]">
              {t("imBridge.weixinSubscribeTitle")}
            </div>
            <p className="mt-1 leading-relaxed">
              <Trans
                i18nKey={getWeixinAuthorizationBodyKey()}
                ns="settings"
                values={{ count: weixinAuthorizedChatCount }}
                components={[
                  <code
                    key="command"
                    className="rounded bg-black/5 px-1 py-0.5 font-mono text-xs text-[var(--color-text-secondary)]"
                  />,
                ]}
              />
            </p>
          </div>
        )}
      </div>
      <details className={settingsWorkspaceSoftPanelClass(isDark)} open={weixinHasCustomAdvanced}>
        <summary className="cursor-pointer text-sm font-medium text-[var(--color-text-primary)]">
          {t("imBridge.weixinAdvanced")}
        </summary>
        <div className="mt-3 space-y-3">
          <div>
            <label className={labelClass()}>{t("imBridge.weixinAccountId")}</label>
            <input
              type="text"
              value={imWeixinAccountId}
              onChange={(e) => setImWeixinAccountId(e.target.value)}
              placeholder={t("imBridge.weixinAccountIdPlaceholder")}
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.weixinAccountIdHint")}
            </p>
          </div>
        </div>
      </details>
    </>
  );
}
