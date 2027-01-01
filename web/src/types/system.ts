export type MembershipState = {
  account_label?: string | null;
  logged_in: boolean;
  device_id?: string | null;
  hostname?: string | null;
  web_url?: string | null;
  online?: boolean;
  cut?: boolean;
  disabled?: boolean;
  in_reach?: boolean;
  reach_enabled?: boolean;
  reach_status?: "off" | "connecting" | "online" | "offline" | "unknown";
  checked_at?: string | null;
  cloudflared?: { running: boolean; installed?: boolean; matches_pin?: boolean };
  reach_supported?: boolean;
  account_reachable?: boolean | null;
  account_origin?: string | null;
  last_error?: string | null;
  pending?: {
    user_code?: string | null;
    verification_uri?: string | null;
    verification_uri_complete?: string | null;
    interval?: number | null;
    expires_at?: string | null;
  } | null;
};

export type RemoteAccessState = {
  provider: "off" | "manual" | "tailscale" | "reach" | string;
  mode: string;
  require_access_token: boolean;
  enabled: boolean;
  status:
    | "stopped"
    | "running"
    | "not_installed"
    | "not_authenticated"
    | "misconfigured"
    | "error"
    | string;
  status_reason?:
    | "local_only"
    | "apply_pending"
    | "missing_access_token"
    | "binding_unreachable"
    | "unsupported_mode"
    | "provider_not_installed"
    | "provider_not_authenticated"
    | "provider_error"
    | "stopped"
    | "running"
    | "misconfigured"
    | "unknown"
    | string;
  endpoint?: string | null;
  updated_at?: string | null;
  restart_required?: boolean;
  apply_supported?: boolean;
  diagnostics?: {
    access_token_present?: boolean;
    access_token_requirement_satisfied?: boolean;
    access_token_source?: "store" | "none" | string;
    access_token_count?: number;
    admin_access_token_present?: boolean;
    admin_access_token_count?: number;
    remote_listener_auth_required?: boolean;
    remote_listener_auth_requirement_satisfied?: boolean;
    allow_unauthenticated_listener_override?: boolean;
    allow_insecure_remote_override?: boolean;
    effective_require_access_token?: boolean;
    exposure_class?: "local" | "private" | "public" | string;
    running_in_wsl?: boolean;
    web_host?: string;
    web_host_source?: "settings" | "env" | "default" | string;
    web_port?: number;
    web_port_source?: "settings" | "env" | "default" | string;
    web_public_url?: string | null;
    web_public_url_source?: "settings" | "env" | "none" | string;
    web_bind_loopback?: boolean;
    web_bind_reachable?: boolean;
    mode_supported?: boolean;
    desired_local_url?: string | null;
    desired_remote_url?: string | null;
    live_runtime_present?: boolean;
    live_runtime_pid?: number | null;
    live_runtime_host?: string | null;
    live_runtime_port?: number | null;
    live_runtime_mode?: string | null;
    live_runtime_supervisor_managed?: boolean;
    live_runtime_matches_binding?: boolean;
    live_local_url?: string | null;
    live_remote_url?: string | null;
    apply_supported?: boolean;
    last_apply_error?: string | null;
    tailscale_installed?: boolean | null;
    tailscale_backend_state?: string | null;
  } | null;
  config?: {
    web_host?: string;
    web_port?: number;
    web_public_url?: string | null;
    access_token_configured?: boolean;
    access_token_count?: number;
    admin_access_token_configured?: boolean;
    admin_access_token_count?: number;
    access_token_source?: "store" | "none" | string;
  } | null;
  next_steps?: string[] | null;
};

export type WebAccessSession = {
  login_active: boolean;
  current_browser_signed_in: boolean;
  principal_kind?: string;
  /** Public ID of the access token this browser holds; only token sessions have one. */
  token_id?: string | null;
  user_id?: string | null;
  is_admin?: boolean;
  allowed_groups?: string[];
  access_token_count?: number;
  can_access_global_settings?: boolean;
  bootstrap_required?: boolean;
  runtime_visibility?: {
    peer_runtime?: "hidden" | "visible" | string;
    assistant_runtime?: "hidden" | "visible" | string;
  };
};

export type WebBranding = {
  product_name: string;
  logo_icon_url?: string | null;
  favicon_url?: string | null;
  has_custom_logo_icon?: boolean;
  has_custom_favicon?: boolean;
  updated_at?: string | null;
};

export type AutomationRuleTriggerInterval = {
  kind: "interval";
  every_seconds: number;
  max_runs?: number;
};

export type AutomationRuleTriggerCron = {
  kind: "cron";
  cron: string;
  timezone?: string;
  max_runs?: number;
};

export type AutomationRuleTriggerAt = { kind: "at"; at: string };

export type AutomationRuleTrigger =
  | AutomationRuleTriggerInterval
  | AutomationRuleTriggerCron
  | AutomationRuleTriggerAt;

export type AutomationRuleAction =
  | {
      kind: "notify";
      title?: string;
      snippet_ref?: string | null;
      message?: string;
      priority?: "low" | "normal" | "high" | "urgent";
    }
  | { kind: "group_state"; state: "active" | "idle" | "paused" | "stopped" }
  | { kind: "actor_control"; operation: "start" | "stop" | "restart"; targets?: string[] }
  /** Puts idle work back to planned and archives work done long ago. */
  | { kind: "task_upkeep" };

export type AutomationRule = {
  id: string;
  enabled?: boolean;
  scope?: "group" | "personal";
  owner_actor_id?: string | null;
  to?: string[];
  trigger?: AutomationRuleTrigger;
  action?: AutomationRuleAction;
};

export type AutomationRuleSet = { rules: AutomationRule[]; snippets: Record<string, string> };

export type AutomationSnippetCatalog = {
  built_in: Record<string, string>;
  built_in_overrides: Record<string, string>;
  custom: Record<string, string>;
};

export type AutomationSuppressedDetail = {
  kind: "no_targets" | "targets_disabled" | "targets_missing" | "selector_empty";
  targets?: string[];
};

export type AutomationRuleStatus = {
  /** The scheduler's clock base, written on resume too; not evidence of a run. */
  last_fired_at?: string;
  last_error_at?: string;
  last_error?: string;
  next_fire_at?: string | null;
  fired_count?: number;
  completed?: boolean;
  /** True when a one-time `at` rule passed its scheduled time without firing and cannot run now. */
  expired?: boolean;
  completed_at?: string;
  /** When a notification of this rule last reached the ledger; null when unknown. */
  last_run_at?: string | null;
  last_run_kind?: "scheduled" | "manual" | null;
  /** Why the rule will not fire now, from the daemon's own Group state. */
  suppressed_reason?: "group_paused" | "group_stopped" | "idle_standup" | "no_recipient" | null;
  /** Structured recipient diagnosis when suppressed_reason is "no_recipient". */
  suppressed_detail?: AutomationSuppressedDetail | null;
  /** True when original recipients are unavailable and delivery automatically falls back to @foreman. */
  fallback_to_foreman?: boolean;
};

export type AutomationRunResult = { rule_id: string; run_at: string; notified: string[] };

export type GroupAutomation = {
  ruleset: AutomationRuleSet;
  snippet_catalog?: AutomationSnippetCatalog;
  status: Record<string, AutomationRuleStatus>;
  config_path: string;
  supported_vars: string[];
  version?: number;
  server_now?: string;
};

export type IMPlatform =
  | "telegram"
  | "slack"
  | "discord"
  | "mattermost"
  | "feishu"
  | "dingtalk"
  | "wecom"
  | "weixin";

/** The saved IM configuration as the server returns it: literal credentials stay on the server. */
export type IMConfig = {
  platform?: IMPlatform;
  // Legacy single token env field
  token_env?: string;
  // Token env fields (Slack/Telegram/Discord/Mattermost)
  bot_token_env?: string;
  app_token_env?: string;
  mattermost_url?: string;
  // Feishu fields
  feishu_domain?: string;
  feishu_app_id?: string;
  feishu_app_id_env?: string;
  feishu_app_secret_env?: string;
  // DingTalk fields
  dingtalk_app_key?: string;
  dingtalk_app_key_env?: string;
  dingtalk_app_secret_env?: string;
  dingtalk_robot_code?: string;
  dingtalk_robot_code_env?: string;
  // WeCom fields
  wecom_bot_id?: string;
  wecom_bot_id_env?: string;
  wecom_secret_env?: string;
  // Weixin fields
  weixin_account_id?: string;
  /** Credential fields saved as literal values, e.g. "bot_token"; their values are never returned. */
  saved_secrets?: string[];
};

export type IMStatus = {
  group_id: string;
  configured: boolean;
  enabled: boolean;
  platform?: string;
  running: boolean;
  adapter_available?: boolean;
  last_error?: string | null;
  pid?: number | null;
  subscribers: number;
  /** False when bridge settings may be changed only in CCCC, not by chat commands. */
  allow_chat_management?: boolean;
};

export type WeixinLoginStatus = {
  status: string;
  logged_in: boolean;
  account_id?: string;
  qrcode_url?: string;
  qr_ascii?: string;
  error?: string;
  auto_subscribed?: boolean;
  verification_required?: boolean;
  running: boolean;
  pid?: number | null;
  updated_at?: string;
};
