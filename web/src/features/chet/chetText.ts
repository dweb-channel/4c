/** Host refusals in the user's language; anything else keeps the host's detail. */
export function chetRefusalText(
  t: (key: string, options?: Record<string, unknown>) => string,
  code: string,
  message: string,
): string {
  if (code === "codex_voice_recovery_pending") return t("chet.errors.recoveryPending");
  if (code === "codex_voice_restarting") return t("chet.errors.restarting");
  if (code === "read_only") return t("chet.errors.readOnly");
  if (["unauthorized", "auth_required", "admin_required", "permission_denied"].includes(code)) {
    return t("chet.errors.permission");
  }
  return t("chet.errors.invalid", { detail: message || code });
}

const IM_PLATFORM_FALLBACKS: Record<string, string> = {
  dingtalk: "DingTalk",
  feishu: "Feishu",
  telegram: "Telegram",
  slack: "Slack",
  discord: "Discord",
  mattermost: "Mattermost",
  wecom: "WeCom",
  weixin: "Weixin",
};

export function formatImPlatformLabel(
  platform: string,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  const normalized = platform.trim().toLowerCase();
  return t(`chet.im.platforms.${normalized}`, {
    defaultValue: IM_PLATFORM_FALLBACKS[normalized] || platform || "IM",
  });
}
