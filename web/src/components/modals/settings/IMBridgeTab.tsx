// IMBridgeTab configures IM bridge settings.
import { useCallback, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { IMStatus, IMPlatform, WeixinLoginStatus } from "../../../types";
import { SettingsCard } from "./SettingsKit";
import {
  dangerButtonClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsWorkspaceActionBarClass,
  settingsWorkspaceBodyClass,
  settingsWorkspaceHeaderClass,
  settingsWorkspaceSectionClass,
  settingsWorkspaceShellClass,
} from "./types";
import { canStartIMBridge, type IMSecretSlot, isValidMattermostUrl } from "./imBridgeConfig";
import { IMBridgeAuthorizedSection } from "./IMBridgeAuthorizedSection";
import { IMBridgePendingSection } from "./IMBridgePendingSection";
import { IMBridgePlatformForm } from "./IMBridgePlatformForm";
import { IMBridgeWeixinSection } from "./IMBridgeWeixinSection";
import { useIMBridgeAuthController } from "./useIMBridgeAuthController";

interface IMBridgeTabProps {
  isDark: boolean;
  groupId?: string; // Reserved for future use.
  imStatus: IMStatus | null;
  imPlatform: IMPlatform;
  onPlatformChange: (v: IMPlatform) => void;
  imBotTokenEnv: string;
  setImBotTokenEnv: (v: string) => void;
  imAppTokenEnv: string;
  setImAppTokenEnv: (v: string) => void;
  imMattermostUrl: string;
  setImMattermostUrl: (v: string) => void;
  // Feishu fields
  imFeishuDomain: string;
  setImFeishuDomain: (v: string) => void;
  imFeishuAppId: string;
  setImFeishuAppId: (v: string) => void;
  imFeishuAppSecret: string;
  setImFeishuAppSecret: (v: string) => void;
  // DingTalk fields
  imDingtalkAppKey: string;
  setImDingtalkAppKey: (v: string) => void;
  imDingtalkAppSecret: string;
  setImDingtalkAppSecret: (v: string) => void;
  imDingtalkRobotCode: string;
  setImDingtalkRobotCode: (v: string) => void;
  // WeCom fields
  imWecomBotId: string;
  setImWecomBotId: (v: string) => void;
  imWecomSecret: string;
  setImWecomSecret: (v: string) => void;
  // Weixin fields
  imWeixinAccountId: string;
  setImWeixinAccountId: (v: string) => void;
  /** Whether the server keeps this credential if the field stays empty. */
  imSecretSaved: (slot: IMSecretSlot) => boolean;
  weixinLoginStatus: WeixinLoginStatus | null;
  onStartWeixinLogin: () => void;
  onVerifyWeixin: (verifyCode: string) => void;
  onLogoutWeixin: () => void;
  // Actions
  imBusy: boolean;
  imConfigError?: string;
  onSaveConfig: () => void;
  onRemoveConfig: () => void;
  onStartBridge: () => void;
  onStopBridge: () => void;
  /** Scroll target when opened from another surface (e.g. Chet IM channels popover). */
  focusTarget?: { section: "authorized"; nonce: number };
}

export function IMBridgeTab({
  isDark: _isDark,
  groupId,
  imStatus,
  imPlatform,
  onPlatformChange,
  imBotTokenEnv,
  setImBotTokenEnv,
  imAppTokenEnv,
  setImAppTokenEnv,
  imMattermostUrl,
  setImMattermostUrl,
  imFeishuDomain,
  setImFeishuDomain,
  imFeishuAppId,
  setImFeishuAppId,
  imFeishuAppSecret,
  setImFeishuAppSecret,
  imDingtalkAppKey,
  setImDingtalkAppKey,
  imDingtalkAppSecret,
  setImDingtalkAppSecret,
  imDingtalkRobotCode,
  setImDingtalkRobotCode,
  imWecomBotId,
  setImWecomBotId,
  imWecomSecret,
  setImWecomSecret,
  imWeixinAccountId,
  setImWeixinAccountId,
  imSecretSaved,
  weixinLoginStatus,
  onStartWeixinLogin,
  onVerifyWeixin,
  onLogoutWeixin,
  imBusy,
  imConfigError,
  onSaveConfig,
  onRemoveConfig,
  onStartBridge,
  onStopBridge,
  focusTarget,
}: IMBridgeTabProps) {
  const { t } = useTranslation("settings");
  const authorizedSectionRef = useRef<HTMLDivElement | null>(null);
  const lastScrolledNonceRef = useRef<number>(0);

  useEffect(() => {
    if (!focusTarget || focusTarget.section !== "authorized") return;
    if (!imStatus?.configured) return;
    if (lastScrolledNonceRef.current === focusTarget.nonce) return;
    const node = authorizedSectionRef.current;
    if (!node) return;
    lastScrolledNonceRef.current = focusTarget.nonce;
    node.scrollIntoView?.({ behavior: "smooth", block: "start" });
  }, [focusTarget, imStatus?.configured]);

  const sectionTitleClass = "text-sm font-semibold text-[var(--color-text-primary)]";
  const weixinLoggedIn = !!weixinLoginStatus?.logged_in;
  const bridgeCanStart = canStartIMBridge(imPlatform, weixinLoggedIn);
  const usesAutomaticAuthorization = imPlatform === "weixin";

  const subscriptionGuide = useCallback(
    (platform: string) => {
      const mattermost = platform === "mattermost";
      return t(mattermost ? "imBridge.mattermostSetupStep4" : "imBridge.setupStep4", {
        command: mattermost ? "@Bot /subscribe" : "/subscribe",
        pending: t("imBridge.pendingRequests"),
        approve: t("imBridge.approve"),
      });
    },
    [t],
  );

  // A saved credential counts as filled: the server keeps it while the field stays empty.
  const hasSecret = (value: string, slot: IMSecretSlot) => !!value || imSecretSaved(slot);

  const canSaveIM = () => {
    if (imPlatform === "feishu") {
      return !!imFeishuAppId && hasSecret(imFeishuAppSecret, "feishu_app_secret");
    }
    if (imPlatform === "dingtalk") {
      return !!imDingtalkAppKey && hasSecret(imDingtalkAppSecret, "dingtalk_app_secret");
    }
    if (imPlatform === "wecom") {
      return !!imWecomBotId && hasSecret(imWecomSecret, "wecom_secret");
    }
    if (imPlatform === "weixin") {
      return true;
    }
    if (!hasSecret(imBotTokenEnv, "bot_token")) return false;
    if (imPlatform === "mattermost" && !isValidMattermostUrl(imMattermostUrl)) return false;
    if (imPlatform === "slack" && !hasSecret(imAppTokenEnv, "app_token")) return false;
    return true;
  };

  const auth = useIMBridgeAuthController({
    groupId,
    imStatus,
    imPlatform,
    weixinLoggedIn,
    usesAutomaticAuthorization,
    subscriptionGuide,
  });

  return (
    <div className="space-y-5">
      <section className={settingsWorkspaceShellClass(_isDark)}>
        <div className={settingsWorkspaceHeaderClass(_isDark)}>
          <div>
            <h3 className={sectionTitleClass} data-settings-page-title>
              {t("imBridge.title")}
            </h3>
            <p className="mt-1 max-w-3xl text-xs text-[var(--color-text-muted)]">
              {t("imBridge.description")}
            </p>
          </div>
        </div>

        <div className={settingsWorkspaceBodyClass}>
          {imStatus && (
            <SettingsCard>
              <div>
                <div className="flex items-center gap-2">
                  <span
                    className={`w-2 h-2 rounded-full ${imStatus.running ? "bg-emerald-500" : "bg-gray-400"}`}
                    data-status-dot={imStatus.running ? "active" : "inactive"}
                  />
                  <span className="text-sm text-[var(--color-text-primary)]">
                    {imStatus.running ? t("imBridge.running") : t("imBridge.stopped")}
                  </span>
                  {imStatus.running && imStatus.pid && (
                    <span className="text-xs text-[var(--color-text-muted)]">
                      (PID: {imStatus.pid})
                    </span>
                  )}
                </div>
                {imStatus.configured && (
                  <div className="text-xs mt-1 text-[var(--color-text-tertiary)]">
                    {t("imBridge.platform")}: {imStatus.platform} • {t("imBridge.subscribers")}:{" "}
                    {imStatus.subscribers}
                  </div>
                )}
                {imStatus.last_error && (
                  <div
                    className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
                    data-status-tone="error"
                  >
                    {imStatus.last_error}
                  </div>
                )}
              </div>
            </SettingsCard>
          )}

          {/* Configuration */}
          <div className={settingsWorkspaceSectionClass}>
            <div className="space-y-3">
              <IMBridgePlatformForm
                imPlatform={imPlatform}
                onPlatformChange={onPlatformChange}
                imBotTokenEnv={imBotTokenEnv}
                setImBotTokenEnv={setImBotTokenEnv}
                imAppTokenEnv={imAppTokenEnv}
                setImAppTokenEnv={setImAppTokenEnv}
                imMattermostUrl={imMattermostUrl}
                setImMattermostUrl={setImMattermostUrl}
                imFeishuDomain={imFeishuDomain}
                setImFeishuDomain={setImFeishuDomain}
                imFeishuAppId={imFeishuAppId}
                setImFeishuAppId={setImFeishuAppId}
                imFeishuAppSecret={imFeishuAppSecret}
                setImFeishuAppSecret={setImFeishuAppSecret}
                imDingtalkAppKey={imDingtalkAppKey}
                setImDingtalkAppKey={setImDingtalkAppKey}
                imDingtalkAppSecret={imDingtalkAppSecret}
                setImDingtalkAppSecret={setImDingtalkAppSecret}
                imDingtalkRobotCode={imDingtalkRobotCode}
                setImDingtalkRobotCode={setImDingtalkRobotCode}
                imWecomBotId={imWecomBotId}
                setImWecomBotId={setImWecomBotId}
                imWecomSecret={imWecomSecret}
                setImWecomSecret={setImWecomSecret}
                imSecretSaved={imSecretSaved}
              />

              {imPlatform === "weixin" && (
                <IMBridgeWeixinSection
                  isDark={_isDark}
                  imStatus={imStatus}
                  imWeixinAccountId={imWeixinAccountId}
                  setImWeixinAccountId={setImWeixinAccountId}
                  weixinLoginStatus={weixinLoginStatus}
                  weixinAuthorizedChatCount={auth.weixinAuthorizedChatCount}
                  imBusy={imBusy}
                  onStartWeixinLogin={onStartWeixinLogin}
                  onVerifyWeixin={onVerifyWeixin}
                  onLogoutWeixin={onLogoutWeixin}
                />
              )}
            </div>
          </div>

          {/* Actions */}
          <div className={settingsWorkspaceActionBarClass(_isDark)}>
            <div className="flex flex-wrap gap-2">
              <button
                onClick={onSaveConfig}
                disabled={imBusy || !canSaveIM()}
                className={primaryButtonClass(imBusy)}
              >
                {imBusy ? t("common:saving") : t("imBridge.saveConfig")}
              </button>

              {imStatus?.configured && (
                <>
                  {imStatus.running ? (
                    <button
                      onClick={onStopBridge}
                      disabled={imBusy}
                      className={dangerButtonClass()}
                    >
                      {t("imBridge.stopBridge")}
                    </button>
                  ) : (
                    <button
                      onClick={onStartBridge}
                      disabled={
                        imBusy || !bridgeCanStart || (imPlatform === "mattermost" && !canSaveIM())
                      }
                      className={secondaryButtonClass()}
                      title={!bridgeCanStart ? t("imBridge.weixinLoginRequired") : undefined}
                    >
                      {t("imBridge.startBridge")}
                    </button>
                  )}

                  <button
                    onClick={onRemoveConfig}
                    disabled={imBusy}
                    className={secondaryButtonClass()}
                  >
                    {t("imBridge.removeConfig")}
                  </button>
                </>
              )}
            </div>
          </div>

          {imConfigError && (
            <p
              role="alert"
              className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
              data-status-tone="error"
            >
              {imConfigError}
            </p>
          )}

          {/* Pending Requests */}
          {imStatus?.configured && !usesAutomaticAuthorization && (
            <IMBridgePendingSection
              isDark={_isDark}
              pendingRequests={auth.pendingRequests}
              pendingLoading={auth.pendingLoading}
              authLoading={auth.authLoading}
              pendingError={auth.pendingError}
              pendingActionKey={auth.pendingActionKey}
              onRefresh={() => void auth.loadIMAuthState()}
              onApprove={(request) => void auth.handleApprovePending(request)}
              onReject={(request) => void auth.handleRejectPending(request)}
            />
          )}

          {/* Authorized Chats */}
          {imStatus?.configured && (
            <IMBridgeAuthorizedSection
              isDark={_isDark}
              sectionRef={authorizedSectionRef}
              bridgeRunning={Boolean(imStatus?.running)}
              usesAutomaticAuthorization={usesAutomaticAuthorization}
              authChats={auth.authChats}
              authLoading={auth.authLoading}
              authError={auth.authError}
              authInfo={auth.authInfo}
              revoking={auth.revoking}
              pausing={auth.pausing}
              routing={auth.routing}
              allowChatManagement={auth.allowChatManagement}
              chatManagementSaving={auth.chatManagementSaving}
              showBindInput={auth.showBindInput}
              bindKey={auth.bindKey}
              binding={auth.binding}
              onRequestKey={() => void auth.handleRequestKey()}
              onToggleBindInput={auth.toggleBindInput}
              onCloseBindInput={auth.closeBindInput}
              onBindKeyChange={auth.setBindKey}
              onBindChat={() => void auth.handleBindChat()}
              onRefresh={() => void auth.loadIMAuthState()}
              onSetChatManagement={(allowed) => void auth.handleSetChatManagement(allowed)}
              onSetRoute={(chatId, threadId, route) =>
                void auth.handleSetRoute(chatId, threadId, route)
              }
              onSetVerbose={(chatId, threadId, verbose) =>
                void auth.handleSetVerbose(chatId, threadId, verbose)
              }
              onSetPaused={(chatId, threadId, paused) =>
                void auth.handleSetPaused(chatId, threadId, paused)
              }
              onRevoke={(chatId, threadId) => void auth.handleRevoke(chatId, threadId)}
            />
          )}

          {/* Help */}
          <SettingsCard title={t("common:help", { defaultValue: "Help" })}>
            <div className="space-y-1 pt-3 text-xs text-[var(--color-text-muted)]">
              <p>{t("imBridge.setupGuide")}</p>
              <ol className="list-decimal list-inside space-y-0.5 ml-2">
                {usesAutomaticAuthorization ? (
                  <>
                    <li>{t("imBridge.weixinSetupStep1")}</li>
                    <li>{t("imBridge.weixinSetupStep2")}</li>
                    <li>{t("imBridge.weixinSetupStep3")}</li>
                  </>
                ) : (
                  <>
                    <li>{t("imBridge.setupStep1")}</li>
                    <li>{t("imBridge.setupStep2")}</li>
                    <li>{t("imBridge.setupStep3")}</li>
                    <li>{subscriptionGuide(imPlatform)}</li>
                  </>
                )}
              </ol>
            </div>
          </SettingsCard>
        </div>
      </section>
    </div>
  );
}
