export type BuiltinAssistantPolicy = {
  action_allowlist?: string[];
  requires_user_confirmation?: string[];
};

export type BuiltinAssistant = {
  assistant_id: string;
  kind: "voice_secretary" | string;
  enabled: boolean;
  principal?: string;
  lifecycle: "disabled" | "idle" | "running" | "working" | "waiting" | "failed" | string;
  health?: Record<string, unknown>;
  policy?: BuiltinAssistantPolicy;
  config?: Record<string, unknown>;
  ui?: Record<string, unknown>;
};

export type AssistantServiceModel = {
  model_id: string;
  kind?: string;
  runtime_id?: string;
  title?: string;
  description?: string;
  status?: "not_installed" | "downloading" | "installing" | "ready" | "failed" | "unknown" | string;
  available?: boolean;
  installed?: boolean;
  managed?: boolean;
  removable?: boolean;
  implementation?: string;
  install_dir?: string;
  installed_at?: string;
  updated_at?: string;
  command_ready?: boolean;
  offline_ready?: boolean;
  streaming_ready?: boolean;
  diarization_ready?: boolean;
  offline?: Record<string, unknown>;
  streaming?: Record<string, unknown>;
  diarization?: Record<string, unknown>;
  manifest_sha256?: string;
  downloaded_bytes?: number;
  total_size_bytes?: number;
  disk_usage_bytes?: number;
  progress_percent?: number;
  current_artifact_path?: string;
  artifact_index?: number;
  artifact_count?: number;
  error?: Record<string, unknown>;
  last_update_error?: Record<string, unknown>;
  installed_manifest_sha256?: string;
  update_available?: boolean;
  artifacts?: Array<{
    path?: string;
    url?: string;
    sha256?: string;
    size_bytes?: number;
    archive?: string;
  }>;
};

export type AssistantServiceRuntime = {
  runtime_id: string;
  status?: "not_installed" | "installing" | "ready" | "failed" | string;
  available?: boolean;
  installed?: boolean;
  installed_version?: string;
  error?: Record<string, unknown>;
};

export type AssistantStateResult = {
  group_id: string;
  assistants?: BuiltinAssistant[];
  assistants_by_id?: Record<string, BuiltinAssistant>;
  assistant?: BuiltinAssistant;
  documents?: AssistantVoiceDocument[];
  documents_by_id?: Record<string, AssistantVoiceDocument>;
  active_document_id?: string;
  capture_target_document_id?: string;
  active_document_path?: string;
  capture_target_document_path?: string;
  documents_by_path?: Record<string, AssistantVoiceDocument>;
  new_input_available?: boolean;
  secretary_tasks?: SecretaryTaskSummary[];
  prompt_draft?: AssistantVoicePromptDraft;
  ask_requests?: AssistantVoiceAskFeedback[];
  latest_ask_request?: AssistantVoiceAskFeedback;
  service_models?: AssistantServiceModel[];
  service_models_by_id?: Record<string, AssistantServiceModel>;
  service_runtime?: AssistantServiceRuntime;
  recording_lease?: AssistantVoiceRecordingLease;
};

export type AssistantVoiceRecordingLease = {
  owner_id: string;
  group_id: string;
  group_title?: string;
  capture_mode?: string;
  recognition_backend?: string;
  by?: string;
  created_at?: string;
  updated_at?: string;
  expires_at?: string;
};

export type SecretaryTaskPhase =
  | "queued"
  | "starting"
  | "running"
  | "done"
  | "needs_user"
  | "conflict"
  | "failed"
  | "cancelled"
  | "unconfirmed";
export type SecretaryTaskSummary = {
  task_id: string;
  target: {
    group_id: string;
    scope_key: string;
    kind: "document" | "ask" | "prompt";
    document_path: string;
    document_id?: string;
    request_id: string;
  };
  phase: SecretaryTaskPhase;
  created_at: string;
  updated_at: string;
  cleanup_confirmed: boolean;
  source_count: number;
  preview: string;
  diagnostic: string;
  projection_error: string;
  projected_at?: string;
  prompt_draft_status?: "pending" | "applied" | "dismissed" | "stale" | "no_change";
  previous_task_id: string;
  superseded_by: string;
  candidate_available: boolean;
  forwarded_event_id?: string;
  cancellation_reason?: string;
  recovery_attempts?: number;
  discarded_at?: string;
  execution?: {
    generation: string;
    runtime: string;
    native_terminal: boolean;
    progress: string;
    activity?: string;
  };
  receipt?: {
    status: SecretaryTaskPhase;
    document_version?: string;
    output: {
      no_op?: boolean;
      reply_text?: string;
      draft_text?: string;
      handoff_target?: string;
      handoff_text?: string;
    };
  } | null;
};

export type AssistantVoiceRecordingLeaseResult = {
  group_id: string;
  action: string;
  acquired?: boolean;
  released?: boolean;
  lost?: boolean;
  leaseId?: string;
  lease?: AssistantVoiceRecordingLease;
};

export type AssistantVoiceDocument = {
  document_id: string;
  document_path?: string;
  filename?: string;
  assistant_id?: string;
  title: string;
  status: "active" | "archived" | "deleted" | string;
  storage_kind?: "workspace" | "cccc_home" | string;
  workspace_path?: string;
  content?: string;
  content_sha256?: string;
  content_target_id?: string;
  content_chars?: number;
  revision_count?: number;
  source_segment_count?: number;
  last_source_segment_id?: string;
  last_source_path?: string;
  created_at?: string;
  updated_at?: string;
  created_by?: string;
};

export type AssistantVoiceTranscriptionResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  transcript: string;
  mime_type?: string;
  language?: string;
  bytes?: number;
  backend?: string;
  service?: Record<string, unknown>;
  asr?: Record<string, unknown>;
};

export type AssistantVoiceTranscriptSegmentResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  session_id: string;
  segment?: Record<string, unknown>;
  segment_path?: string;
  document?: AssistantVoiceDocument;
  document_updated?: boolean;
  input_event?: Record<string, unknown>;
  input_event_created?: boolean;
  secretary_processing_deferred?: boolean;
  secretary_processing_error?: string;
};

export type AssistantVoiceMeetingSession = {
  schema?: number;
  group_id?: string;
  session_id: string;
  status?: string;
  created_at?: string;
  updated_at?: string;
  sample_rate?: number;
  audio_duration_ms?: number;
  language?: string;
  capture_mode?: string;
  document_path?: string;
  latest_partial?: string;
  last_final_text?: string;
  diarization_ready?: boolean;
  diarization_artifact_path?: string;
  segments?: Record<string, unknown>[];
  diarization?: Record<string, unknown>;
  error?: Record<string, unknown> | null;
};

export type AssistantVoiceDocumentMutationResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  document?: AssistantVoiceDocument;
  input_event?: Record<string, unknown>;
  input_event_created?: boolean;
  secretary_processing_deferred?: boolean;
  secretary_processing_error?: string;
  event?: unknown;
  request_id?: string;
  input_append_id?: string;
};

export type AssistantVoicePromptDraft = {
  request_id: string;
  status: "pending" | "no_change" | "applied" | "dismissed" | "stale" | string;
  operation?: string;
  draft_text: string;
  draft_preview?: string;
  summary?: string;
  composer_snapshot_hash?: string;
  created_at?: string;
  updated_at?: string;
};

export type AssistantVoiceAskFeedback = {
  request_id: string;
  secretary_task_id?: string;
  status: "pending" | "working" | "done" | "needs_user" | "failed" | "handed_off" | string;
  request_text?: string;
  request_preview?: string;
  reply_text?: string;
  document_path?: string;
  artifact_paths?: string[];
  source_summary?: string;
  checked_at?: string;
  source_urls?: string[];
  target_kind?: string;
  intent_hint?: string;
  language?: string;
  handoff_target?: string;
  handoff_request_id?: string;
  target_actor_id?: string;
  created_at?: string;
  updated_at?: string;
  cleared_at?: string;
};

export type AssistantVoiceInputResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  document?: AssistantVoiceDocument;
  input_event?: Record<string, unknown>;
  input_event_created?: boolean;
  secretary_processing_deferred?: boolean;
  secretary_processing_error?: string;
  event?: unknown;
  request_id?: string;
  input_append_id?: string;
};

export type AssistantVoicePromptDraftMutationResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  prompt_draft?: AssistantVoicePromptDraft;
  event?: unknown;
};
