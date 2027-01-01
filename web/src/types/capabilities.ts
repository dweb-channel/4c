export type CapabilityRecentSuccess = {
  success_count: number;
  last_success_at?: string;
  last_group_id?: string;
  last_actor_id?: string;
  last_action?: string;
};

export type CapabilityReadinessPreview = {
  preview_status?: string;
  next_step?: string;
  preview_basis?: string[];
  policy_level?: string;
  enable_supported?: boolean;
  already_active?: boolean;
  install_mode?: string;
  required_env?: string[];
  missing_env?: string[];
  cached_install_state?: string;
  install_error_code?: string;
  enable_block_reason?: string;
  policy_source?: string;
  policy_mode?: string;
};

/** One area a release recommendation is listed under, and why. */
export type CapabilityRecommendationEntry = {
  domain_id: string;
  role: "primary" | "alternative";
  reason?: string;
};

/** One observation of how far a recommendation was checked, on which build. */
export type CapabilityVerification = {
  level: "listed" | "install_checked" | "tool_call_checked" | "task_checked";
  outcome: "passed" | "failed";
  build?: string;
  path?: string;
  result?: string;
  observed_at?: string;
};

export type CapabilitySupport = {
  auth?: "none" | "bearer" | "api_key" | "oauth" | "account";
  prerequisites?: string[];
  limitations?: string[];
  form?: string;
  runs_on?: string;
};

/** Whether one member can use a capability, as the daemon projects it. */
export type CapabilityForYou = {
  availability: "compatible" | "needs_setup" | "unknown" | "unsupported";
  enabled: boolean;
  blocked: boolean;
  reason_codes: string[];
  /** The member setting a token is read from, when one is missing. */
  credential_env?: string;
  /** Where that setting lives: the member's own private environment or its linked Profile. */
  credential_source?: "actor" | "profile";
  /** Enabled with a token, but not yet checked with the current token and recipe. */
  activation_pending?: boolean;
};

/** Whether the one global installation of an MCP can be replaced by the current recipe. */
export type CapabilityUpdateInfo = {
  available: boolean;
  scope: "global";
  enabled_group_count: number;
  recipe_fingerprint: string | null;
  installed_recipe_fingerprint: string | null;
  reason: "not_installed" | "recipe_unknown" | "recipe_changed" | "current";
  unavailable_reason?: "delivery_form_not_supported" | "credential_route_not_supported" | null;
};

export type CapabilityBindingScopeName = "session" | "actor" | "group";

export type CapabilityMemberProjection = CapabilityForYou & {
  actor_id: string;
  enabled_scope: CapabilityBindingScopeName | null;
  enabled_scopes: CapabilityBindingScopeName[];
  last_call: { at: string; ok: boolean } | null;
};

export type CapabilityDomain = { domain_id: string; name: string };

export type CapabilityOverviewItem = {
  capability_id: string;
  kind?: string;
  content_origin?: "release_recommendation" | "builtin" | "user_catalog";
  read_only?: boolean;
  recommendation?: CapabilityRecommendationEntry[];
  requirements_summary?: string;
  verification?: CapabilityVerification[];
  support?: CapabilitySupport;
  for_you?: CapabilityForYou;
  group_enabled?: boolean;
  members?: CapabilityMemberProjection[];
  blocked_group?: boolean;
  update?: CapabilityUpdateInfo;
  name?: string;
  description_short?: string;
  use_when?: string[];
  avoid_when?: string[];
  gotchas?: string[];
  evidence_kind?: string;
  source_id?: string;
  source_uri?: string;
  source_record_id?: string;
  source_record_version?: string;
  origin_group_id?: string;
  source_tier?: string;
  trust_tier?: string;
  license?: string;
  sync_state?: string;
  legacy_search_unverified?: boolean;
  updated_at_source?: string;
  last_synced_at?: string;
  policy_level?: string;
  policy_visible?: boolean;
  enable_supported?: boolean;
  qualification_status?: string;
  qualification_reasons?: string[];
  install_mode?: string;
  tags?: string[];
  blocked_global?: boolean;
  blocked_reason?: string;
  autoload_candidate?: boolean;
  recent_success?: CapabilityRecentSuccess;
  readiness_preview?: CapabilityReadinessPreview;
  cached_install_state?: string;
  cached_install_error_code?: string;
  cached_install_error?: string;
  capsule_text?: string;
  tool_count?: number;
  tool_names?: string[];
};

export type CapabilitySourceState = { source_id: string; record_count?: number };

export type CapabilityBlockEntry = {
  capability_id: string;
  scope?: string;
  reason?: string;
  by?: string;
  blocked_at?: string;
  expires_at?: string;
};

export type CapabilityEnabledEntry = {
  capability_id: string;
  scope?: string;
  actor_id?: string;
  enabled_at?: string;
  expires_at?: string;
  ttl_seconds?: number;
  reason?: string;
  tool_count?: number;
  tool_names?: string[];
};

export type CapabilityStateResult = {
  group_id: string;
  actor_id: string;
  enabled: CapabilityEnabledEntry[];
  enabled_capabilities?: string[];
  dynamic_tools?: Array<{
    name: string;
    capability_id: string;
    description?: string;
    real_tool_name?: string;
    inputSchema?: Record<string, unknown>;
  }>;
  active_capsule_skills?: Array<{
    capability_id: string;
    name?: string;
    description_short?: string;
    capsule_preview?: string;
    capsule_text?: string;
    source_id?: string;
    source_uri?: string;
    policy_level?: string;
  }>;
  actor_hidden_capabilities?: string[];
  capability_usage?: CapabilityUsageSummary;
};

export type CapabilityUsageActorEntry = {
  actor_id: string;
  actor_title?: string;
  label?: string;
  expires_at?: string;
  ttl_seconds?: number;
  profile_id?: string;
  profile_name?: string;
};

export type CapabilityUsageSummary = {
  capability_id: string;
  used: boolean;
  group_enabled?: boolean;
  group_actor_count?: number;
  active_actor_count?: number;
  startup_autoload_actor_count?: number;
  actor_enabled?: CapabilityUsageActorEntry[];
  session_enabled?: CapabilityUsageActorEntry[];
  actor_autoload?: CapabilityUsageActorEntry[];
  profile_autoload?: CapabilityUsageActorEntry[];
  actor_hidden?: CapabilityUsageActorEntry[];
  blocked?: boolean;
  blocked_scope?: string;
  blocked_reason?: string;
};

export type CapabilityImportRecord = {
  capability_id: string;
  kind: "mcp_toolpack" | "skill";
  install_mode?: "command" | "package" | "remote_only";
  install_spec?: { command?: string; package?: string; url?: string };
  name?: string;
  description_short?: string;
  use_when?: string[];
  avoid_when?: string[];
  gotchas?: string[];
  evidence_kind?: string;
  source_id?: string;
  [key: string]: unknown;
};
