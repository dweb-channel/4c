import { useTranslation } from "react-i18next";
import type { IMPlatform } from "../../../types";
import { SelectCombobox } from "../../SelectCombobox";
import { type IMSecretSlot, isValidMattermostUrl } from "./imBridgeConfig";
import { inputClass, labelClass } from "./types";

interface IMBridgePlatformFormProps {
  imPlatform: IMPlatform;
  onPlatformChange: (v: IMPlatform) => void;
  imBotTokenEnv: string;
  setImBotTokenEnv: (v: string) => void;
  imAppTokenEnv: string;
  setImAppTokenEnv: (v: string) => void;
  imMattermostUrl: string;
  setImMattermostUrl: (v: string) => void;
  imFeishuDomain: string;
  setImFeishuDomain: (v: string) => void;
  imFeishuAppId: string;
  setImFeishuAppId: (v: string) => void;
  imFeishuAppSecret: string;
  setImFeishuAppSecret: (v: string) => void;
  imDingtalkAppKey: string;
  setImDingtalkAppKey: (v: string) => void;
  imDingtalkAppSecret: string;
  setImDingtalkAppSecret: (v: string) => void;
  imDingtalkRobotCode: string;
  setImDingtalkRobotCode: (v: string) => void;
  imWecomBotId: string;
  setImWecomBotId: (v: string) => void;
  imWecomSecret: string;
  setImWecomSecret: (v: string) => void;
  imSecretSaved: (slot: IMSecretSlot) => boolean;
}

export function IMBridgePlatformForm({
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
  imSecretSaved,
}: IMBridgePlatformFormProps) {
  const { t } = useTranslation("settings");

  const getBotTokenLabel = () => {
    switch (imPlatform) {
      case "telegram":
        return t("imBridge.botTokenTelegram");
      case "slack":
        return t("imBridge.botTokenSlack");
      case "discord":
        return t("imBridge.botTokenDiscord");
      default:
        return t("imBridge.botToken");
    }
  };

  const getBotTokenPlaceholder = () => {
    switch (imPlatform) {
      case "telegram":
        return "TELEGRAM_BOT_TOKEN (or 123456:ABC...)";
      case "slack":
        return "SLACK_BOT_TOKEN (or xoxb-...)";
      case "discord":
        return "DISCORD_BOT_TOKEN (or <token>)";
      case "mattermost":
        return "MATTERMOST_BOT_TOKEN (or <token>)";
      default:
        return "";
    }
  };

  // An empty field with a saved credential says so instead of showing an example value.
  const secretPlaceholder = (value: string, slot: IMSecretSlot, example: string) =>
    !value && imSecretSaved(slot) ? t("assistants.externalAsr.keepSecret") : example;

  const needsBotToken =
    imPlatform === "telegram" ||
    imPlatform === "slack" ||
    imPlatform === "discord" ||
    imPlatform === "mattermost";

  const mattermostUrlInvalid =
    imPlatform === "mattermost" &&
    !!imMattermostUrl.trim() &&
    !isValidMattermostUrl(imMattermostUrl);

  return (
    <>
      <div>
        <label className={labelClass()}>{t("imBridge.platform")}</label>
        <SelectCombobox
          items={[
            { value: "telegram", label: "Telegram" },
            { value: "slack", label: "Slack" },
            { value: "discord", label: "Discord" },
            { value: "mattermost", label: "Mattermost" },
            { value: "feishu", label: "Feishu/Lark" },
            { value: "dingtalk", label: "DingTalk" },
            { value: "wecom", label: t("imBridge.wecom") },
            { value: "weixin", label: t("imBridge.weixin") },
          ]}
          value={imPlatform}
          onChange={(value) => onPlatformChange(value as IMPlatform)}
          ariaLabel={t("imBridge.platform")}
          className={inputClass()}
        />
      </div>

      {imPlatform === "mattermost" && (
        <div>
          <label htmlFor="im-mattermost-url" className={labelClass()}>
            {t("imBridge.mattermostUrl")}
          </label>
          <input
            id="im-mattermost-url"
            type="url"
            value={imMattermostUrl}
            onChange={(e) => setImMattermostUrl(e.target.value)}
            placeholder="https://mattermost.example.com"
            aria-invalid={mattermostUrlInvalid}
            aria-describedby={
              mattermostUrlInvalid
                ? "im-mattermost-url-hint im-mattermost-url-error"
                : "im-mattermost-url-hint"
            }
            className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
          />
          <p id="im-mattermost-url-hint" className="text-xs mt-1 text-[var(--color-text-muted)]">
            {t("imBridge.mattermostUrlHint")}
          </p>
          {mattermostUrlInvalid && (
            <p
              id="im-mattermost-url-error"
              role="alert"
              className="mt-2 break-words text-xs text-red-600 dark:text-red-400"
              data-status-tone="error"
            >
              {t("imBridge.mattermostUrlInvalid")}
            </p>
          )}
          <p className="text-xs mt-1 text-[var(--color-text-muted)]">
            {t("imBridge.mattermostUsageHint")}
          </p>
          <p className="text-xs mt-1 text-[var(--color-text-muted)]">
            {t("imBridge.mattermostBotIsolationHint")}
          </p>
        </div>
      )}

      {/* Bot Token (Telegram/Slack/Discord/Mattermost) */}
      {needsBotToken && (
        <div>
          <label className={labelClass()}>{getBotTokenLabel()}</label>
          <input
            type="text"
            value={imBotTokenEnv}
            onChange={(e) => setImBotTokenEnv(e.target.value)}
            placeholder={secretPlaceholder(imBotTokenEnv, "bot_token", getBotTokenPlaceholder())}
            className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
          />
          <p className="text-xs mt-1 text-[var(--color-text-muted)]">
            {imPlatform === "slack" ? t("imBridge.botTokenHintSlack") : t("imBridge.botTokenHint")}
          </p>
        </div>
      )}

      {/* App Token (Slack only) */}
      {imPlatform === "slack" && (
        <div>
          <label className={labelClass()}>{t("imBridge.appToken")}</label>
          <input
            type="text"
            value={imAppTokenEnv}
            onChange={(e) => setImAppTokenEnv(e.target.value)}
            placeholder={secretPlaceholder(
              imAppTokenEnv,
              "app_token",
              "SLACK_APP_TOKEN (or xapp-...)",
            )}
            className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
          />
          <p className="text-xs mt-1 text-[var(--color-text-muted)]">
            {t("imBridge.appTokenHint")}
          </p>
        </div>
      )}

      {/* Feishu fields */}
      {imPlatform === "feishu" && (
        <>
          <div>
            <label className={labelClass()}>{t("imBridge.apiRegion")}</label>
            <SelectCombobox
              items={[
                { value: "https://open.feishu.cn", label: t("imBridge.feishuCn") },
                { value: "https://open.larkoffice.com", label: t("imBridge.larkGlobal") },
              ]}
              value={imFeishuDomain}
              onChange={setImFeishuDomain}
              ariaLabel={t("imBridge.apiRegion")}
              className={inputClass()}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.feishuRegionHint")}
            </p>
          </div>
          <div>
            <label className={labelClass()}>{t("imBridge.appId")}</label>
            <input
              type="text"
              value={imFeishuAppId}
              onChange={(e) => setImFeishuAppId(e.target.value)}
              placeholder="FEISHU_APP_ID (or cli_xxx...)"
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">{t("imBridge.appIdHint")}</p>
          </div>
          <div>
            <label className={labelClass()}>{t("imBridge.appSecret")}</label>
            <input
              type="password"
              value={imFeishuAppSecret}
              onChange={(e) => setImFeishuAppSecret(e.target.value)}
              placeholder={secretPlaceholder(
                imFeishuAppSecret,
                "feishu_app_secret",
                "FEISHU_APP_SECRET (or secret)",
              )}
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.appSecretHint")}
            </p>
          </div>
        </>
      )}

      {/* DingTalk fields */}
      {imPlatform === "dingtalk" && (
        <>
          <div>
            <label className={labelClass()}>{t("imBridge.appKey")}</label>
            <input
              type="text"
              value={imDingtalkAppKey}
              onChange={(e) => setImDingtalkAppKey(e.target.value)}
              placeholder="DINGTALK_APP_KEY (or key)"
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.appKeyHint")}
            </p>
          </div>
          <div>
            <label className={labelClass()}>{t("imBridge.appSecret")}</label>
            <input
              type="password"
              value={imDingtalkAppSecret}
              onChange={(e) => setImDingtalkAppSecret(e.target.value)}
              placeholder={secretPlaceholder(
                imDingtalkAppSecret,
                "dingtalk_app_secret",
                "DINGTALK_APP_SECRET (or secret)",
              )}
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.appSecretHint")}
            </p>
          </div>
          <div>
            <label className={labelClass()}>{t("imBridge.robotCode")}</label>
            <input
              type="text"
              value={imDingtalkRobotCode}
              onChange={(e) => setImDingtalkRobotCode(e.target.value)}
              placeholder="DINGTALK_ROBOT_CODE (or robotCode)"
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.robotCodeHint")}
            </p>
          </div>
        </>
      )}

      {/* WeCom fields */}
      {imPlatform === "wecom" && (
        <>
          <div>
            <label className={labelClass()}>{t("imBridge.wecomBotId")}</label>
            <input
              type="text"
              value={imWecomBotId}
              onChange={(e) => setImWecomBotId(e.target.value)}
              placeholder="WECOM_BOT_ID"
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.wecomBotIdHint")}
            </p>
          </div>
          <div>
            <label className={labelClass()}>{t("imBridge.wecomSecret")}</label>
            <input
              type="password"
              value={imWecomSecret}
              onChange={(e) => setImWecomSecret(e.target.value)}
              placeholder={secretPlaceholder(
                imWecomSecret,
                "wecom_secret",
                "WECOM_SECRET (or secret)",
              )}
              className={`${inputClass()} placeholder-[var(--color-text-muted)]`}
            />
            <p className="text-xs mt-1 text-[var(--color-text-muted)]">
              {t("imBridge.wecomSecretHint")}
            </p>
          </div>
        </>
      )}
    </>
  );
}
