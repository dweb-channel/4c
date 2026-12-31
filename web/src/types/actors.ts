export type RuntimeMode = "default" | "acp" | "structured";

export type ActorAvatarBadgeColor =
  | "slate"
  | "rust"
  | "amber"
  | "olive"
  | "teal"
  | "cobalt"
  | "plum"
  | "rose";

export type ActorAvatarBadge = { text: string; color: ActorAvatarBadgeColor };

/** One subscription limit window, normalized by the daemon for every runtime. */
export type ActorUsageWindow = {
  /** "five_hour", "seven_day", "thirty_day" or "window_<minutes>m". */
  id: string;
  label_key: string;
  /** Optional provider-supplied human label, such as "Gemini · 5h". */
  display_label?: string | null;
  window_minutes?: number | null;
  used_percent: number;
  /** RFC 3339; null when the runtime did not say. */
  resets_at?: string | null;
  reached: boolean;
  /** The reset time has passed since the report: its usage belongs to an ended period. */
  stale?: boolean;
};

/** The last usage report an Actor's runtime made; null when it has made none. */
export type ActorUsageLimits = {
  windows: ActorUsageWindow[];
  plan?: string | null;
  /** Normalized provider, such as "claude_statusline" or "codex_app_server". */
  source: string;
  /** RFC 3339: when the runtime last reported these values. */
  updated_at: string;
};

export type TerminalProgramStatus = {
  session_started_at: string;
  revision: number;
  state: "idle" | "working" | "done" | "blocked" | "error" | null;
  waiting_for: "permission" | "question" | "auth" | null;
};

export type Actor = {
  /** User-owned native runtime; CCCC manages collaboration access only. */
  external_session_id?: string;
  /** Read-only provenance classification for externally owned native Actors. */
  external_session_kind?: "local" | "device";
  id: string;
  generation?: string;
  created_at?: string;
  role?: string;
  internal_kind?: string | null;
  title?: string;
  model_label?: string;
  /** Claude only: run as Claude Code's background session (--bg) instead of CCCC's terminal. */
  background_session?: boolean;
  avatar_asset_path?: string;
  avatar_badge?: ActorAvatarBadge | null;
  avatar_url?: string | null;
  has_custom_avatar?: boolean;
  /** Which of the user's Chets this member is; empty ID for the first. `waiting` holds its
   *  messages in the Group until a person writes to it. */
  chet?: { id: string; name: string; waiting: boolean };
  enabled?: boolean;
  running?: boolean; // Actual process running status
  /** The configured runtime or a retained running session uses a retired runtime. */
  runtime_retired?: true;
  idle_seconds?: number | null; // Legacy idle duration, independent of terminal output activity.
  effective_working_state?: "stopped" | "idle" | "working" | "waiting" | "stuck" | string;
  effective_working_reason?: string;
  terminal_program_status?: TerminalProgramStatus;
  effective_working_updated_at?: string | null;
  effective_active_task_id?: string | null;
  /** Set when the daemon could not observe this agent ("unknown" working state, no `running`). */
  runtime_observation_error?: string;
  /** Subscription usage limits the runtime last reported; null when it has reported none. */
  usage_limits?: ActorUsageLimits | null;
  command?: string[];
  env?: Record<string, string>;
  capability_autoload?: string[];
  capability_hidden?: string[];
  default_scope_key?: string;
  runner?: string;
  runner_effective?: string;
  runtime?: string;
  runtime_mode?: RuntimeMode;
  acp_plugin_id?: string;
  effective_runtime_mode?: RuntimeMode;
  effective_runtime?: string;
  /** 运行中会话实际生效的模型 ID/名称（未知为 null，不猜测）。 */
  effective_model?: string | null;
  /** 运行中会话实际生效的思考强度（未知为 null，不猜测）。 */
  effective_effort?: string | null;
  runtime_state_source?: "terminal" | "managed_session" | string;
  runtime_session_status?: string | null;
  runtime_session_resume_eligible?: boolean | null;
  runtime_session_last_resume_error?: string | null;
  runtime_session_replaced_at?: string | null;
  runtime_session_replaced_reasons?: string[] | null;
  /** Why the saved conversation refused this member's last start, while its settings and
   * saved record are unchanged: resume_workspace, resume_storage, resume_address,
   * resume_settings or resume_model_unconfirmed. */
  runtime_session_refused_reason?: string | null;
  /** A stopped DeepSeek member that messages and daemon restore will not start until someone
   *  starts it by hand. Present only when true, and only in the private Web member list. */
  runtime_manual_start_required?: true;
  /** The member's terminal is waiting for the user before managed runtime admission: Claude's
   *  confirmation or Hermes's first setup. */
  runtime_confirmation_required?: boolean;
  /** Startup requires a user action, such as signing in to Qoder. Automated retries wait
   *  for an explicit retry. Absent when the daemon cannot observe it. */
  runtime_confirmation_paused?: boolean;
  runtime_confirmation_pause_reason?: string | null;
  /** An ordinary terminal's first automatic input waits for its chat input region; present
   *  only while it waits. `generation` names that terminal process for an explicit release. */
  runtime_startup_input?: { generation: string; manual_release?: boolean } | null;
  submit?: "enter" | "newline" | "none";
  profile_id?: string;
  profile_scope?: "global" | "user";
  profile_owner?: string;
  profile_revision_applied?: number;
  /** 可选备用 Runtime Profile（首版需与主配置 runtime 不同）。 */
  fallback_profile_id?: string;
  fallback_profile_scope?: "global" | "user";
  fallback_profile_owner?: string;
  /** 只读派生：当前是否正由备用 Profile 顶班运行。 */
  fallback_active?: boolean;
  /** 只读投影：仅在 fallback_active 为 true 时返回原主配置的 runtime。 */
  primary_runtime?: string;
  /** 只读投影：仅备用态，区分自动切换或手动切换。 */
  fallback_trigger?: "auto" | "manual";
  /** 只读投影：仅备用态，触发备用切换的原因（usage_limit 或 billing_error）。 */
  fallback_reason?: "usage_limit" | "billing_error";
  /** 只读投影：仅备用态且已知主配置预计恢复时间时返回（RFC 3339 UTC）。 */
  fallback_resets_at?: string;
  /** 只读投影：仅备用态，主配置额度是否已恢复可切回。 */
  fallback_primary_recovered?: boolean;
  /** 只读投影：正在自动切换或存在待收尾切换时为 true。 */
  fallback_switching?: boolean;
  /** 只读投影：仅主配置态且本周期自动切换失败时返回错误信息。 */
  fallback_auto_error?: string;
  /** 只读投影：仅当备用为 antigravity 时返回目录信任状态。 */
  fallback_workspace_trust?: "trusted" | "untrusted" | "unknown";
  updated_at?: string;
  unread_count?: number;
  web_model_queued_count?: number;
  web_model_queued_after_event_id?: string;
  web_model_queued_latest_event_id?: string;
  web_model_queued_latest_ts?: string;
  /** A ChatGPT Web Model member's browser delivery waits for the user: a batch may be unsent
   *  (`ambiguous`), an unsent draft holds the queue (`blocked`) or delivery failed. `null`
   *  clears an earlier value; absent when the update does not report it. */
  web_model_delivery_attention?: WebModelDeliveryAttention | null;
};

export type WebModelDeliveryAttention = "ambiguous" | "blocked" | "failed";

export type ActorProfile = {
  id: string;
  name: string;
  scope?: "global" | "user";
  owner_id?: string;
  runtime: SupportedRuntime | string;
  runtime_mode?: RuntimeMode;
  runner: "pty" | "headless";
  command: string[] | string;
  submit: "enter" | "newline" | "none";
  env: Record<string, string>;
  capability_defaults?: {
    autoload_capabilities?: string[];
    default_scope?: "actor" | "session";
    session_ttl_seconds?: number;
  };
  created_at: string;
  updated_at: string;
  revision: number;
  usage_count?: number;
};

export type ActorProfileUsage = {
  /** Set for a global user of the Profile; its Group and actor fields are then empty. */
  consumer?: "voice_secretary" | "chet";
  group_id: string;
  group_title?: string;
  actor_id: string;
  actor_title?: string;
};

export type AgentStateHot = {
  active_task_id?: string | null;
  focus?: string | null;
  next_action?: string | null;
  blockers?: string[];
};

export type AgentStateWarm = {
  what_changed?: string | null;
  open_loops?: string[];
  commitments?: string[];
  environment_summary?: string | null;
  user_model?: string | null;
  persona_notes?: string | null;
};

export type AgentState = {
  id: string;
  hot?: AgentStateHot | null;
  warm?: AgentStateWarm | null;
  updated_at?: string | null;
};

export type ActorRuntimeState = {
  id: string;
  runtime?: string;
  runner?: string;
  runner_effective?: string;
  running?: boolean;
  idle_seconds?: number | null;
  effective_working_state?: "stopped" | "idle" | "working" | "waiting" | "stuck" | string;
  effective_working_reason?: string;
  effective_working_updated_at?: string | null;
  effective_active_task_id?: string | null;
};

export type RuntimeCatalogCategory = "cli" | "web_model" | "plugin" | "custom";

export type RuntimeInfo = {
  name: string;
  display_name: string;
  recommended_command?: string;
  available: boolean;
  path?: string | null;
  mode_availability?: Partial<Record<RuntimeMode, boolean>>;
  /** 该运行时支持的执行模式列表（由后端 `/api/v1/runtimes` 下发单源能力元数据）。 */
  supported_modes?: RuntimeMode[];
  /** 新建成员时的默认执行模式。 */
  default_mode?: RuntimeMode;
  /** Chet / 语音秘书使用的结构化模式；不支持结构化直出时为 `null`。 */
  voice_mode?: RuntimeMode | null;
  /** 后端目录分类。 */
  category?: RuntimeCatalogCategory;
  /** 该运行时作为主配置时，后端是否支持被动检测额度/余额耗尽并自动切到备用。 */
  supports_auto_fallback?: boolean;
};

export const SUPPORTED_RUNTIMES = [
  "claude",
  "cline",
  "codex",
  "deepseek",
  "copilot",
  "devin",
  "kiro",
  "kilo",
  "antigravity",
  "droid",
  "amp",
  "auggie",
  "grok",
  "hermes",
  "kimi",
  "opencode",
  "pi",
  "qoder",
  "vibe",
  "acp_plugin",
  "web_model",
  "chatgpt_dots",
  "grok_web_model",
  "custom",
] as const;

/** Runtimes CCCC no longer launches; saved members and settings keep the value for display. */
export const RETIRED_RUNTIMES = ["cursor"] as const;

export type SupportedRuntime = (typeof SUPPORTED_RUNTIMES)[number];

export function isRetiredRuntime(runtime: string | null | undefined): boolean {
  return (RETIRED_RUNTIMES as readonly string[]).includes(runtime || "");
}

export function isWebModelRuntime(runtime: string | undefined): boolean {
  return (
    runtime === "chatgpt_dots" || runtime === "grok_web_model" || isBrowserWebModelRuntime(runtime)
  );
}

export function isBrowserWebModelRuntime(runtime: string | undefined): boolean {
  return runtime === "web_model";
}

export const RUNTIME_INFO: Record<string, { label: string; desc: string }> = {
  amp: { label: "Amp", desc: "" },
  auggie: { label: "Auggie (Augment)", desc: "" },
  claude: { label: "Claude Code", desc: "" },
  cline: { label: "Cline CLI", desc: "Uses Cline's native terminal with CCCC MCP" },
  codex: { label: "Codex CLI", desc: "" },
  deepseek: {
    label: "DeepSeek Harness",
    desc: "Experimental ACP runtime. Install with cccc setup --runtime deepseek.",
  },
  copilot: { label: "GitHub Copilot CLI", desc: "Uses Copilot's native terminal with CCCC MCP" },
  cursor: { label: "Cursor CLI", desc: "Retired: merged into Grok Build" },
  devin: { label: "Devin CLI", desc: "Uses Devin's native terminal with CCCC MCP" },
  kiro: { label: "Kiro CLI", desc: "Uses Kiro's native terminal with CCCC MCP" },
  kilo: { label: "Kilo Code CLI", desc: "Managed delivery in the same native Kilo TUI" },
  antigravity: {
    label: "Antigravity CLI",
    desc: "Configures CCCC MCP before opening Antigravity's native terminal",
  },
  droid: { label: "Droid", desc: "" },
  grok: { label: "Grok Build", desc: "Uses Grok's native terminal with CCCC MCP" },
  hermes: { label: "Hermes Agent", desc: "Uses your Hermes profile with CCCC MCP" },
  kimi: { label: "Kimi Code", desc: "" },
  opencode: { label: "OpenCode", desc: "Managed delivery in the same native OpenCode TUI" },
  pi: { label: "Pi", desc: "" },
  qoder: { label: "Qoder CLI", desc: "" },
  vibe: { label: "Mistral Vibe", desc: "" },
  acp_plugin: {
    label: "ACP Plugin",
    desc: "External ACP CLI from ~/.cccc/acp-plugins/*.yaml (auto MCP & direct stream)",
  },
  web_model: {
    label: "ChatGPT Web Model",
    desc: "ChatGPT browser delivery + remote MCP connector",
  },
  chatgpt_dots: {
    label: "ChatGPT Dots",
    desc: "ChatGPT event tasks + shared remote MCP connector",
  },
  grok_web_model: {
    label: "Grok Bot Web Model",
    desc: "Grok Bot native Webhook + remote MCP connector",
  },
  custom: { label: "Custom", desc: "Manual MCP installation needed" },
};

/** Number of accent slots; an actor keeps its slot, and the LCD accent it maps to. */
const ACTOR_ACCENT_COUNT = 8;

function _fnv1a32(input: string): number {
  // Deterministic, fast, and stable across JS engines.
  let hash = 0x811c9dc5;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

/** Stable per-actor slot in the accent palette. */
export function getActorAccentIndex(actorId?: string): number {
  const id = String(actorId || "").trim();
  return id ? _fnv1a32(id) % ACTOR_ACCENT_COUNT : 0;
}

/**
 * Whether the runtime has an ACP mode besides its default surface. A retired runtime keeps
 * its entry so a saved member's mode reads back unchanged; isRetiredRuntime gates new use.
 */
export function supportsAcpMode(runtime?: string | null): boolean {
  return [
    "antigravity",
    "copilot",
    "devin",
    "cursor",
    "grok",
    "kimi",
    "auggie",
    "kiro",
    "hermes",
    "droid",
    "qoder",
    "vibe",
    "acp_plugin",
  ].includes(runtime || "");
}

/** Claude Code 与 Codex 支持原生结构化聊天模式（`structured`），与 ACP 家族独立。 */
export function supportsStructuredMode(runtime?: string | null): boolean {
  return runtime === "claude" || runtime === "codex";
}

/** 是否支持在默认 TUI 之外切换结构化模式（ACP 或原生 Structured）。 */
export function supportsRuntimeModeSelection(runtime?: string | null): boolean {
  return supportsAcpMode(runtime) || supportsStructuredMode(runtime);
}

/** 按运行时能力将模式规范化，避免切换运行时后携带不合法模式值。 */
export function normalizeRuntimeModeForRuntime(
  runtime: string | null | undefined,
  mode?: RuntimeMode | null,
): RuntimeMode {
  if (runtime === "acp_plugin") return "acp";
  if (supportsAcpMode(runtime)) return mode === "acp" ? "acp" : "default";
  if (supportsStructuredMode(runtime)) return mode === "structured" ? "structured" : "default";
  return "default";
}

export type SessionSourceKind = "local" | "device";

export interface LocalSessionSource {
  source_id: string;
  source_kind?: SessionSourceKind;
  runtime: "codex" | "claude" | "pi" | "opencode";
  native_session_id?: string;
  cwd: string;
  title: string;
  origin?: string | null;
  node_id?: string;
  node_name?: string;
  connected: boolean;
}

export interface DeviceSessionSource {
  source_id: string;
  source_revision: string;
  source_kind: "device";
  runtime: LocalSessionSource["runtime"];
  node_id: string;
  node_name: string;
  title: string;
  cwd: string;
  connected: boolean;
}

export interface LocalSessionRecovery {
  group_id: string;
  actor_id: string;
  source_id: string;
  remote?: true;
  /** Explicit qualification result; recovery data is revalidated independently. */
  refresh_status?: "checked" | "unavailable" | "not_checked";
  /** Set only by a completed refresh that found the shared Codex backend without this thread. */
  receive_state?: "thread_not_loaded";
  recovery: {
    state:
      | "connected"
      | "disconnected"
      | "host_exited"
      | "session_ended"
      | "integration_disabled"
      | "device_access_ended"
      | "unknown";
    cwd: string | null;
    shell: "posix" | "powershell";
    /** Server-quoted command for the declared shell; manual use only. */
    command: string;
  };
}
