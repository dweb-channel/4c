import type {
  AssistantServiceModel,
  AssistantServiceRuntime,
  AssistantStateResult,
  AssistantVoiceAskFeedback,
  AssistantVoiceDocument,
  AssistantVoiceDocumentMutationResult,
  AssistantVoiceInputResult,
  AssistantVoiceMeetingSession,
  AssistantVoicePromptDraft,
  AssistantVoicePromptDraftMutationResult,
  AssistantVoiceRecordingLease,
  AssistantVoiceRecordingLeaseResult,
  AssistantVoiceTranscriptSegmentResult,
  AssistantVoiceTranscriptionResult,
  BuiltinAssistant,
} from "../../types";
import { asOptionalString, asRecord, asString, asStringArray } from "./base";

export function assistantStateRequestKey(groupId: string): string {
  return `assistants:${String(groupId || "").trim()}`;
}

export function normalizeBuiltinAssistant(value: unknown): BuiltinAssistant | null {
  const record = asRecord(value);
  if (!record) return null;
  const assistantId = asString(record.assistant_id).trim();
  if (!assistantId) return null;
  const policyRecord = asRecord(record.policy);
  return {
    assistant_id: assistantId,
    kind: asString(record.kind).trim() || assistantId,
    enabled: !!record.enabled,
    principal: asOptionalString(record.principal) || undefined,
    lifecycle: asString(record.lifecycle).trim() || "disabled",
    health: asRecord(record.health) ?? {},
    policy: policyRecord
      ? {
          action_allowlist: asStringArray(policyRecord.action_allowlist),
          requires_user_confirmation: asStringArray(policyRecord.requires_user_confirmation),
        }
      : undefined,
    config: asRecord(record.config) ?? {},
    ui: asRecord(record.ui) ?? {},
  };
}

export function normalizeAssistantVoiceDocument(
  value: unknown,
  opts?: { fallbackTitleToPath?: boolean },
): AssistantVoiceDocument | null {
  const record = asRecord(value);
  if (!record) return null;
  const documentId = asString(record.document_id).trim();
  const rawPath =
    asOptionalString(record.document_path) || asOptionalString(record.workspace_path) || undefined;
  const documentPath = rawPath || (opts?.fallbackTitleToPath ? undefined : documentId);
  if (!documentId && !documentPath) return null;
  return {
    document_id: documentId || String(documentPath || ""),
    document_path: documentPath,
    filename: asOptionalString(record.filename) || undefined,
    assistant_id: asOptionalString(record.assistant_id) || undefined,
    title:
      asOptionalString(record.title) ||
      (opts?.fallbackTitleToPath
        ? String(documentPath || "Untitled document")
        : "Untitled document"),
    status: asOptionalString(record.status) || "active",
    storage_kind: asOptionalString(record.storage_kind) || undefined,
    workspace_path: asOptionalString(record.workspace_path) || undefined,
    content: typeof record.content === "string" ? record.content : undefined,
    content_sha256: asOptionalString(record.content_sha256) || undefined,
    content_target_id: asOptionalString(record.content_target_id) || undefined,
    content_chars: Number.isFinite(Number(record.content_chars))
      ? Number(record.content_chars)
      : undefined,
    revision_count: Number.isFinite(Number(record.revision_count))
      ? Number(record.revision_count)
      : undefined,
    source_segment_count: Number.isFinite(Number(record.source_segment_count))
      ? Number(record.source_segment_count)
      : undefined,
    last_source_segment_id: asOptionalString(record.last_source_segment_id) || undefined,
    last_source_path: asOptionalString(record.last_source_path) || undefined,
    created_at: asOptionalString(record.created_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
    created_by: asOptionalString(record.created_by) || undefined,
  };
}

function normalizeAssistantVoicePromptDraft(value: unknown): AssistantVoicePromptDraft | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  const requestId = asString(record.request_id).trim();
  const draftText = asString(record.draft_text).trim();
  const status = asOptionalString(record.status) || "pending";
  if (!requestId || (!draftText && status !== "no_change")) return undefined;
  return {
    request_id: requestId,
    status,
    operation: asOptionalString(record.operation) || undefined,
    draft_text: draftText,
    draft_preview: asOptionalString(record.draft_preview) || undefined,
    summary: asOptionalString(record.summary) || undefined,
    composer_snapshot_hash: asOptionalString(record.composer_snapshot_hash) || undefined,
    created_at: asOptionalString(record.created_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
  };
}

function normalizeAssistantVoiceAskFeedback(value: unknown): AssistantVoiceAskFeedback | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  const requestId = asString(record.request_id).trim();
  if (!requestId) return undefined;
  return {
    request_id: requestId,
    secretary_task_id: asOptionalString(record.secretary_task_id) || undefined,
    status: asOptionalString(record.status) || "pending",
    request_text: asOptionalString(record.request_text) || undefined,
    request_preview: asOptionalString(record.request_preview) || undefined,
    reply_text: asOptionalString(record.reply_text) || undefined,
    document_path: asOptionalString(record.document_path) || undefined,
    artifact_paths: asStringArray(record.artifact_paths),
    source_summary: asOptionalString(record.source_summary) || undefined,
    checked_at: asOptionalString(record.checked_at) || undefined,
    source_urls: asStringArray(record.source_urls),
    target_kind: asOptionalString(record.target_kind) || undefined,
    intent_hint: asOptionalString(record.intent_hint) || undefined,
    language: asOptionalString(record.language) || undefined,
    handoff_target: asOptionalString(record.handoff_target) || undefined,
    handoff_request_id: asOptionalString(record.handoff_request_id) || undefined,
    target_actor_id: asOptionalString(record.target_actor_id) || undefined,
    created_at: asOptionalString(record.created_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
    cleared_at: asOptionalString(record.cleared_at) || undefined,
  };
}

function normalizeAssistantVoiceRecordingLease(
  value: unknown,
): AssistantVoiceRecordingLease | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  const ownerId = asString(record.owner_id).trim();
  const groupId = asString(record.group_id).trim();
  if (!ownerId || !groupId) return undefined;
  return {
    owner_id: ownerId,
    group_id: groupId,
    group_title: asOptionalString(record.group_title) || undefined,
    capture_mode: asOptionalString(record.capture_mode) || undefined,
    recognition_backend: asOptionalString(record.recognition_backend) || undefined,
    by: asOptionalString(record.by) || undefined,
    created_at: asOptionalString(record.created_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
    expires_at: asOptionalString(record.expires_at) || undefined,
  };
}

export function normalizeAssistantServiceModel(value: unknown): AssistantServiceModel | null {
  const record = asRecord(value);
  if (!record) return null;
  const modelId = asString(record.model_id).trim();
  if (!modelId && !asString(record.status).trim()) return null;
  const artifacts = Array.isArray(record.artifacts)
    ? record.artifacts
        .map((item) => {
          const artifact = asRecord(item);
          if (!artifact) return null;
          return {
            path: asOptionalString(artifact.path) || undefined,
            url: asOptionalString(artifact.url) || undefined,
            sha256: asOptionalString(artifact.sha256) || undefined,
            size_bytes: Number.isFinite(Number(artifact.size_bytes))
              ? Number(artifact.size_bytes)
              : undefined,
            archive: asOptionalString(artifact.archive) || undefined,
          };
        })
        .filter((item) => item !== null)
    : undefined;
  return {
    model_id: modelId,
    kind: asOptionalString(record.kind) || undefined,
    runtime_id: asOptionalString(record.runtime_id) || undefined,
    title: asOptionalString(record.title) || undefined,
    description: asOptionalString(record.description) || undefined,
    status: asOptionalString(record.status) || undefined,
    available: typeof record.available === "boolean" ? record.available : undefined,
    installed: typeof record.installed === "boolean" ? record.installed : undefined,
    managed: typeof record.managed === "boolean" ? record.managed : undefined,
    removable: typeof record.removable === "boolean" ? record.removable : undefined,
    implementation: asOptionalString(record.implementation) || undefined,
    install_dir: asOptionalString(record.install_dir) || undefined,
    installed_at: asOptionalString(record.installed_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
    command_ready: typeof record.command_ready === "boolean" ? record.command_ready : undefined,
    offline_ready: typeof record.offline_ready === "boolean" ? record.offline_ready : undefined,
    streaming_ready:
      typeof record.streaming_ready === "boolean" ? record.streaming_ready : undefined,
    ...(typeof record.diarization_ready === "boolean"
      ? { diarization_ready: record.diarization_ready }
      : {}),
    offline: asRecord(record.offline) ?? undefined,
    streaming: asRecord(record.streaming) ?? undefined,
    diarization: asRecord(record.diarization) ?? undefined,
    manifest_sha256: asOptionalString(record.manifest_sha256) || undefined,
    downloaded_bytes: Number.isFinite(Number(record.downloaded_bytes))
      ? Number(record.downloaded_bytes)
      : undefined,
    total_size_bytes: Number.isFinite(Number(record.total_size_bytes))
      ? Number(record.total_size_bytes)
      : undefined,
    disk_usage_bytes: Number.isFinite(Number(record.disk_usage_bytes))
      ? Number(record.disk_usage_bytes)
      : undefined,
    progress_percent: Number.isFinite(Number(record.progress_percent))
      ? Number(record.progress_percent)
      : undefined,
    current_artifact_path: asOptionalString(record.current_artifact_path) || undefined,
    artifact_index: Number.isFinite(Number(record.artifact_index))
      ? Number(record.artifact_index)
      : undefined,
    artifact_count: Number.isFinite(Number(record.artifact_count))
      ? Number(record.artifact_count)
      : undefined,
    error: asRecord(record.error) ?? undefined,
    last_update_error: asRecord(record.last_update_error) ?? undefined,
    installed_manifest_sha256: asOptionalString(record.installed_manifest_sha256) || undefined,
    update_available:
      typeof record.update_available === "boolean" ? record.update_available : undefined,
    artifacts,
  };
}

function normalizeAssistantServiceRuntime(value: unknown): AssistantServiceRuntime | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  const runtimeId = asString(record.runtime_id).trim();
  if (!runtimeId && !asString(record.status).trim()) return undefined;
  return {
    runtime_id: runtimeId,
    status: asOptionalString(record.status) || undefined,
    available: typeof record.available === "boolean" ? record.available : undefined,
    installed: typeof record.installed === "boolean" ? record.installed : undefined,
    installed_version: asOptionalString(record.installed_version) || undefined,
    error: asRecord(record.error) ?? undefined,
  };
}

export function normalizeAssistantVoiceMeetingSession(
  value: unknown,
): AssistantVoiceMeetingSession | undefined {
  const record = asRecord(value);
  if (!record) return undefined;
  const sessionId = asString(record.session_id).trim();
  if (!sessionId) return undefined;
  return {
    schema: Number.isFinite(Number(record.schema)) ? Number(record.schema) : undefined,
    group_id: asOptionalString(record.group_id) || undefined,
    session_id: sessionId,
    status: asOptionalString(record.status) || undefined,
    created_at: asOptionalString(record.created_at) || undefined,
    updated_at: asOptionalString(record.updated_at) || undefined,
    sample_rate: Number.isFinite(Number(record.sample_rate))
      ? Number(record.sample_rate)
      : undefined,
    audio_duration_ms: Number.isFinite(Number(record.audio_duration_ms))
      ? Number(record.audio_duration_ms)
      : undefined,
    language: asOptionalString(record.language) || undefined,
    capture_mode: asOptionalString(record.capture_mode) || undefined,
    document_path: asOptionalString(record.document_path) || undefined,
    latest_partial: asOptionalString(record.latest_partial) || undefined,
    last_final_text: asOptionalString(record.last_final_text) || undefined,
    ...(typeof record.diarization_ready === "boolean"
      ? { diarization_ready: record.diarization_ready }
      : {}),
    diarization_artifact_path: asOptionalString(record.diarization_artifact_path) || undefined,
    segments: Array.isArray(record.segments)
      ? record.segments
          .map((item) => asRecord(item))
          .filter((item): item is Record<string, unknown> => !!item)
      : [],
    diarization: asRecord(record.diarization) ?? undefined,
    error: asRecord(record.error),
  };
}

export function normalizeAssistantStateResult(
  groupId: string,
  result: unknown,
): AssistantStateResult {
  const record = asRecord(result) ?? {};
  const assistants = Array.isArray(record.assistants)
    ? record.assistants
        .map((item) => normalizeBuiltinAssistant(item))
        .filter((item): item is BuiltinAssistant => !!item)
    : [];
  const assistantsById: Record<string, BuiltinAssistant> = {};
  for (const assistant of assistants) {
    assistantsById[assistant.assistant_id] = assistant;
  }
  const rawAssistantsById = asRecord(record.assistants_by_id);
  if (rawAssistantsById) {
    for (const value of Object.values(rawAssistantsById)) {
      const assistant = normalizeBuiltinAssistant(value);
      if (assistant) assistantsById[assistant.assistant_id] = assistant;
    }
  }
  const assistant = normalizeBuiltinAssistant(record.assistant);
  if (assistant) assistantsById[assistant.assistant_id] = assistant;
  const documents = Array.isArray(record.documents)
    ? record.documents
        .map((item) => normalizeAssistantVoiceDocument(item))
        .filter((item): item is AssistantVoiceDocument => !!item)
    : [];
  const documentsById: Record<string, AssistantVoiceDocument> = {};
  const documentsByPath: Record<string, AssistantVoiceDocument> = {};
  for (const document of documents) {
    documentsById[document.document_id] = document;
    if (document.document_path) documentsByPath[document.document_path] = document;
  }
  const rawDocumentsById = asRecord(record.documents_by_id);
  if (rawDocumentsById) {
    for (const value of Object.values(rawDocumentsById)) {
      const document = normalizeAssistantVoiceDocument(value);
      if (document) {
        documentsById[document.document_id] = document;
        if (document.document_path) documentsByPath[document.document_path] = document;
      }
    }
  }
  const rawDocumentsByPath = asRecord(record.documents_by_path);
  if (rawDocumentsByPath) {
    for (const value of Object.values(rawDocumentsByPath)) {
      const document = normalizeAssistantVoiceDocument(value);
      if (document) {
        documentsById[document.document_id] = document;
        if (document.document_path) documentsByPath[document.document_path] = document;
      }
    }
  }
  const askRequests = Array.isArray(record.ask_requests)
    ? record.ask_requests
        .map((item) => normalizeAssistantVoiceAskFeedback(item))
        .filter((item): item is AssistantVoiceAskFeedback => !!item)
    : [];
  const serviceModels = Array.isArray(record.service_models)
    ? record.service_models
        .map((item) => normalizeAssistantServiceModel(item))
        .filter((item): item is AssistantServiceModel => !!item)
    : [];
  const serviceModelsById: Record<string, AssistantServiceModel> = {};
  for (const model of serviceModels) {
    if (model.model_id) serviceModelsById[model.model_id] = model;
  }
  const rawServiceModelsById = asRecord(record.service_models_by_id);
  if (rawServiceModelsById) {
    for (const value of Object.values(rawServiceModelsById)) {
      const model = normalizeAssistantServiceModel(value);
      if (model?.model_id) serviceModelsById[model.model_id] = model;
    }
  }
  const primaryServiceRuntime = normalizeAssistantServiceRuntime(record.service_runtime);
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistants: Object.values(assistantsById).sort((a, b) =>
      a.assistant_id.localeCompare(b.assistant_id),
    ),
    assistants_by_id: assistantsById,
    assistant: assistant || undefined,
    documents: Object.values(documentsById).sort((a, b) => {
      const aCreated = String(a.created_at || "");
      const bCreated = String(b.created_at || "");
      if (aCreated !== bCreated) return bCreated.localeCompare(aCreated);
      return String(b.document_id || "").localeCompare(String(a.document_id || ""));
    }),
    documents_by_id: documentsById,
    documents_by_path: documentsByPath,
    active_document_id: asOptionalString(record.active_document_id) || undefined,
    capture_target_document_id:
      asOptionalString(record.capture_target_document_id) ||
      asOptionalString(record.active_document_id) ||
      undefined,
    active_document_path: asOptionalString(record.active_document_path) || undefined,
    capture_target_document_path:
      asOptionalString(record.capture_target_document_path) ||
      asOptionalString(record.active_document_path) ||
      undefined,
    new_input_available: Boolean(record.new_input_available),
    secretary_tasks: Array.isArray(record.secretary_tasks)
      ? (record.secretary_tasks as AssistantStateResult["secretary_tasks"])
      : [],
    prompt_draft: normalizeAssistantVoicePromptDraft(record.prompt_draft),
    ask_requests: askRequests,
    latest_ask_request:
      normalizeAssistantVoiceAskFeedback(record.latest_ask_request) || askRequests[0],
    service_models: [
      ...serviceModels,
      ...Object.values(serviceModelsById).filter(
        (model) => !serviceModels.some((item) => item.model_id === model.model_id),
      ),
    ],
    service_models_by_id: serviceModelsById,
    service_runtime: primaryServiceRuntime,
    recording_lease: normalizeAssistantVoiceRecordingLease(record.recording_lease),
  };
}

export type AssistantMutationResult = {
  group_id: string;
  assistant?: BuiltinAssistant;
  event?: unknown;
};

export function normalizeAssistantVoiceTranscriptionResult(
  groupId: string,
  result: unknown,
): AssistantVoiceTranscriptionResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistant: normalizeBuiltinAssistant(record.assistant) || undefined,
    transcript: asString(record.transcript),
    mime_type: asOptionalString(record.mime_type) || undefined,
    language: asOptionalString(record.language) || undefined,
    bytes: Number.isFinite(Number(record.bytes)) ? Number(record.bytes) : undefined,
    backend: asOptionalString(record.backend) || undefined,
    service: asRecord(record.service) ?? undefined,
    asr: asRecord(record.asr) ?? undefined,
  };
}

export function normalizeAssistantVoiceTranscriptSegmentResult(
  groupId: string,
  result: unknown,
): AssistantVoiceTranscriptSegmentResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistant: normalizeBuiltinAssistant(record.assistant) || undefined,
    session_id: asString(record.session_id),
    segment: asRecord(record.segment) ?? undefined,
    segment_path: asOptionalString(record.segment_path) || undefined,
    document: normalizeAssistantVoiceDocument(record.document) || undefined,
    document_updated: Boolean(record.document_updated),
    input_event: asRecord(record.input_event) ?? undefined,
    input_event_created: Boolean(record.input_event_created),
    secretary_processing_deferred: Boolean(record.secretary_processing_deferred),
    secretary_processing_error: asOptionalString(record.secretary_processing_error) || undefined,
  };
}

export function normalizeAssistantMutationResult(
  groupId: string,
  result: unknown,
): AssistantMutationResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistant: normalizeBuiltinAssistant(record.assistant) || undefined,
    event: record.event,
  };
}

export function normalizeAssistantVoiceRecordingLeaseResult(
  groupId: string,
  result: unknown,
): AssistantVoiceRecordingLeaseResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    action: asString(record.action).trim(),
    acquired: Boolean(record.acquired),
    released: Boolean(record.released),
    lost: Boolean(record.lost),
    leaseId: asOptionalString(record.lease_id) || undefined,
    lease: normalizeAssistantVoiceRecordingLease(record.lease),
  };
}

export function normalizeAssistantVoiceDocumentMutationResult(
  groupId: string,
  result: unknown,
): AssistantVoiceDocumentMutationResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistant: normalizeBuiltinAssistant(record.assistant) || undefined,
    document: normalizeAssistantVoiceDocument(record.document) || undefined,
    input_event: asRecord(record.input_event) ?? undefined,
    input_event_created: Boolean(record.input_event_created),
    secretary_processing_deferred: Boolean(record.secretary_processing_deferred),
    secretary_processing_error: asOptionalString(record.secretary_processing_error) || undefined,
    event: record.event,
    request_id: asOptionalString(record.request_id) || undefined,
    input_append_id: asOptionalString(record.input_append_id) || undefined,
  };
}

export const normalizeAssistantVoiceInputResult: (
  groupId: string,
  result: unknown,
) => AssistantVoiceInputResult = normalizeAssistantVoiceDocumentMutationResult;

export function normalizeAssistantVoicePromptDraftMutationResult(
  groupId: string,
  result: unknown,
): AssistantVoicePromptDraftMutationResult {
  const record = asRecord(result) ?? {};
  return {
    group_id: asString(record.group_id).trim() || groupId,
    assistant: normalizeBuiltinAssistant(record.assistant) || undefined,
    prompt_draft: normalizeAssistantVoicePromptDraft(record.prompt_draft),
    event: record.event,
  };
}
