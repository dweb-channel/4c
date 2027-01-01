import type {
  AssistantServiceModel,
  AssistantStateResult,
  AssistantVoiceDocumentMutationResult,
  AssistantVoiceInputResult,
  AssistantVoiceMeetingSession,
  AssistantVoicePromptDraftMutationResult,
  AssistantVoiceRecordingLeaseResult,
  AssistantVoiceTranscriptSegmentResult,
  AssistantVoiceTranscriptionResult,
} from "../../types";
import {
  apiJson,
  type ApiResponse,
  asRecord,
  asString,
  clearSharedReadRequest,
  reuseSharedReadRequest,
} from "./base";
import {
  assistantStateRequestKey,
  normalizeAssistantMutationResult,
  normalizeAssistantServiceModel,
  normalizeAssistantStateResult,
  normalizeAssistantVoiceDocumentMutationResult,
  normalizeAssistantVoiceInputResult,
  normalizeAssistantVoiceMeetingSession,
  normalizeAssistantVoicePromptDraftMutationResult,
  normalizeAssistantVoiceRecordingLeaseResult,
  normalizeAssistantVoiceTranscriptSegmentResult,
  normalizeAssistantVoiceTranscriptionResult,
  type AssistantMutationResult,
} from "./assistantNormalizers";
import {
  voiceTranscriptRevisionBody,
  type VoiceTranscriptRevisionPayload,
} from "./voiceTranscriptRevision";

export function clearAssistantStateRequest(groupId: string): void {
  clearSharedReadRequest(assistantStateRequestKey(groupId));
}

export async function fetchAssistantState(
  groupId: string,
): Promise<ApiResponse<AssistantStateResult>> {
  const gid = String(groupId || "").trim();
  return reuseSharedReadRequest(assistantStateRequestKey(gid), async () => {
    const resp = await apiJson<unknown>(`/api/v1/groups/${encodeURIComponent(gid)}/assistants`);
    if (!resp.ok) return resp as ApiResponse<AssistantStateResult>;
    return { ok: true, result: normalizeAssistantStateResult(gid, resp.result) };
  });
}

export async function fetchAssistant(
  groupId: string,
  assistantId: string,
  opts?: { promptRequestId?: string; view?: string },
): Promise<ApiResponse<AssistantStateResult>> {
  const gid = String(groupId || "").trim();
  const aid = String(assistantId || "").trim();
  const params = new URLSearchParams();
  const promptRequestId = String(opts?.promptRequestId || "").trim();
  if (promptRequestId) params.set("prompt_request_id", promptRequestId);
  const view = String(opts?.view || "").trim();
  if (view) params.set("view", view);
  const query = params.toString();
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/${encodeURIComponent(aid)}${query ? `?${query}` : ""}`,
  );
  if (!resp.ok) return resp as ApiResponse<AssistantStateResult>;
  return { ok: true, result: normalizeAssistantStateResult(gid, resp.result) };
}

export async function fetchVoiceAssistantStatus(
  groupId: string,
  opts?: { promptRequestId?: string },
): Promise<ApiResponse<AssistantStateResult>> {
  return fetchAssistant(groupId, "voice_secretary", {
    promptRequestId: opts?.promptRequestId,
    view: "voice_status",
  });
}

export async function fetchVoiceAssistantWorkspace(
  groupId: string,
  opts?: { promptRequestId?: string },
): Promise<ApiResponse<AssistantStateResult>> {
  return fetchAssistant(groupId, "voice_secretary", {
    promptRequestId: opts?.promptRequestId,
    view: "voice_workspace",
  });
}

export async function transcribeVoiceAssistantAudio(
  groupId: string,
  payload: { audio: Blob | ArrayBuffer; mimeType?: string; language?: string; by?: string },
): Promise<ApiResponse<AssistantVoiceTranscriptionResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const params = new URLSearchParams();
  const language = String(payload.language || "").trim();
  if (language) params.set("language", language);
  params.set("by", String(payload.by || "user").trim() || "user");
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/transcriptions?${params.toString()}`,
    {
      method: "POST",
      headers: {
        "content-type":
          String(payload.mimeType || "").trim() ||
          (payload.audio instanceof Blob && payload.audio.type) ||
          "application/octet-stream",
      },
      body: payload.audio,
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceTranscriptionResult>;
  return { ok: true, result: normalizeAssistantVoiceTranscriptionResult(gid, resp.result) };
}

export async function updateVoiceAssistantRecordingLease(
  groupId: string,
  payload: {
    action: "acquire" | "heartbeat" | "release" | "status";
    ownerId?: string;
    leaseId?: string;
    ttlSeconds?: number;
    captureMode?: string;
    recognitionBackend?: string;
    dispatchTarget?: string;
    by?: string;
  },
): Promise<ApiResponse<AssistantVoiceRecordingLeaseResult>> {
  const gid = String(groupId || "").trim();
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/recording_lease`,
    {
      method: "POST",
      body: JSON.stringify({
        action: payload.action,
        owner_id: String(payload.ownerId || "").trim(),
        lease_id: String(payload.leaseId || "").trim(),
        ttl_seconds: Number.isFinite(Number(payload.ttlSeconds))
          ? Math.round(Number(payload.ttlSeconds))
          : 30,
        capture_mode: String(payload.captureMode || "").trim(),
        recognition_backend: String(payload.recognitionBackend || "").trim(),
        dispatch_target: String(payload.dispatchTarget || "").trim(),
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceRecordingLeaseResult>;
  return { ok: true, result: normalizeAssistantVoiceRecordingLeaseResult(gid, resp.result) };
}

export async function fetchLatestVoiceAssistantMeetingSession(
  groupId: string,
  opts?: { documentPath?: string },
): Promise<ApiResponse<{ group_id: string; session?: AssistantVoiceMeetingSession }>> {
  const gid = String(groupId || "").trim();
  const params = new URLSearchParams();
  const documentPath = String(opts?.documentPath || "").trim();
  if (documentPath) params.set("document_path", documentPath);
  const query = params.toString();
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/sessions/latest${query ? `?${query}` : ""}`,
  );
  if (!resp.ok)
    return resp as ApiResponse<{ group_id: string; session?: AssistantVoiceMeetingSession }>;
  const record = asRecord(resp.result) ?? {};
  return {
    ok: true,
    result: {
      group_id: asString(record.group_id).trim() || gid,
      session: normalizeAssistantVoiceMeetingSession(record.session),
    },
  };
}

export async function fetchVoiceAssistantMeetingSession(
  groupId: string,
  sessionId: string,
): Promise<ApiResponse<{ group_id: string; session?: AssistantVoiceMeetingSession }>> {
  const gid = String(groupId || "").trim();
  const sid = String(sessionId || "").trim();
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/sessions/${encodeURIComponent(sid)}`,
  );
  if (!resp.ok)
    return resp as ApiResponse<{ group_id: string; session?: AssistantVoiceMeetingSession }>;
  const record = asRecord(resp.result) ?? {};
  return {
    ok: true,
    result: {
      group_id: asString(record.group_id).trim() || gid,
      session: normalizeAssistantVoiceMeetingSession(record.session),
    },
  };
}

export async function installVoiceAssistantModel(
  groupId: string,
  payload: { modelId: string; by?: string; background?: boolean },
): Promise<ApiResponse<AssistantMutationResult & { model?: AssistantServiceModel }>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/models/install`,
    {
      method: "POST",
      body: JSON.stringify({
        model_id: String(payload.modelId || "").trim(),
        by: String(payload.by || "user").trim() || "user",
        background: Boolean(payload.background),
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok)
    return resp as ApiResponse<AssistantMutationResult & { model?: AssistantServiceModel }>;
  const normalized = normalizeAssistantMutationResult(gid, resp.result);
  const resultRecord = asRecord(resp.result) ?? {};
  return {
    ok: true,
    result: {
      ...normalized,
      model: normalizeAssistantServiceModel(resultRecord.model) || undefined,
    },
  };
}

export async function removeVoiceAssistantModel(
  groupId: string,
  payload: { modelId: string; by?: string },
): Promise<ApiResponse<AssistantMutationResult & { model?: AssistantServiceModel }>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/models/remove`,
    {
      method: "POST",
      body: JSON.stringify({
        model_id: String(payload.modelId || "").trim(),
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok)
    return resp as ApiResponse<AssistantMutationResult & { model?: AssistantServiceModel }>;
  const normalized = normalizeAssistantMutationResult(gid, resp.result);
  const resultRecord = asRecord(resp.result) ?? {};
  return {
    ok: true,
    result: {
      ...normalized,
      model: normalizeAssistantServiceModel(resultRecord.model) || undefined,
    },
  };
}

export async function appendVoiceAssistantTranscriptSegment(
  groupId: string,
  payload: {
    sessionId: string;
    segmentId?: string;
    documentPath?: string;
    text?: string;
    language?: string;
    isFinal?: boolean;
    flush?: boolean;
    trigger?: Record<string, unknown>;
    startMs?: number;
    endMs?: number;
    speakerLabel?: string;
    revision?: VoiceTranscriptRevisionPayload;
    by?: string;
  },
): Promise<ApiResponse<AssistantVoiceTranscriptSegmentResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/transcript_segments`,
    {
      method: "POST",
      body: JSON.stringify({
        session_id: String(payload.sessionId || "").trim(),
        segment_id: String(payload.segmentId || "").trim(),
        document_path: String(payload.documentPath || "").trim(),
        text: String(payload.text || ""),
        language: String(payload.language || ""),
        is_final: payload.isFinal !== false,
        flush: Boolean(payload.flush),
        trigger: payload.trigger || {},
        start_ms: Number.isFinite(Number(payload.startMs))
          ? Math.max(0, Math.round(Number(payload.startMs)))
          : null,
        end_ms: Number.isFinite(Number(payload.endMs))
          ? Math.max(0, Math.round(Number(payload.endMs)))
          : null,
        speaker_label: String(payload.speakerLabel || "").trim(),
        ...voiceTranscriptRevisionBody(payload.revision),
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceTranscriptSegmentResult>;
  return { ok: true, result: normalizeAssistantVoiceTranscriptSegmentResult(gid, resp.result) };
}

export async function selectVoiceAssistantDocument(
  groupId: string,
  documentPath: string,
  payload: { by?: string } = {},
): Promise<ApiResponse<AssistantVoiceDocumentMutationResult>> {
  const gid = String(groupId || "").trim();
  const docPath = String(documentPath || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/documents/select`,
    {
      method: "POST",
      body: JSON.stringify({
        document_path: docPath,
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceDocumentMutationResult>;
  return { ok: true, result: normalizeAssistantVoiceDocumentMutationResult(gid, resp.result) };
}

export async function saveVoiceAssistantDocument(
  groupId: string,
  payload: {
    documentPath?: string;
    title?: string;
    content: string;
    status?: string;
    expectedContentSha256?: string;
    expectedTargetId?: string;
    createNew?: boolean;
    by?: string;
  },
): Promise<ApiResponse<AssistantVoiceDocumentMutationResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const body: Record<string, unknown> = {
    document_path: String(payload.documentPath || "").trim(),
    status: String(payload.status || ""),
    create_new: Boolean(payload.createNew),
    by: String(payload.by || "user").trim() || "user",
  };
  if (payload.title !== undefined) {
    body.title = String(payload.title || "");
  }
  if (payload.expectedContentSha256 !== undefined) {
    body.expected_content_sha256 = payload.expectedContentSha256;
  }
  if (payload.expectedTargetId !== undefined) {
    body.expected_target_id = payload.expectedTargetId;
  }
  if (!payload.createNew || String(payload.content || "").trim()) {
    body.content = String(payload.content || "");
  }
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/documents`,
    { method: "PUT", body: JSON.stringify(body) },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceDocumentMutationResult>;
  return { ok: true, result: normalizeAssistantVoiceDocumentMutationResult(gid, resp.result) };
}

export async function sendVoiceAssistantDocumentInstruction(
  groupId: string,
  documentPath: string,
  payload: {
    instruction: string;
    sourceText?: string;
    documentPath?: string;
    requestId?: string;
    inputAppendId?: string;
    trigger?: Record<string, unknown>;
    by?: string;
  },
): Promise<ApiResponse<AssistantVoiceDocumentMutationResult>> {
  const gid = String(groupId || "").trim();
  const docPath = String(documentPath || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/documents/instructions`,
    {
      method: "POST",
      body: JSON.stringify({
        document_path: String(payload.documentPath || docPath).trim(),
        instruction: String(payload.instruction || ""),
        source_text: String(payload.sourceText || ""),
        request_id: String(payload.requestId || ""),
        input_append_id: String(payload.inputAppendId || ""),
        trigger: payload.trigger || {},
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceDocumentMutationResult>;
  return { ok: true, result: normalizeAssistantVoiceDocumentMutationResult(gid, resp.result) };
}

export async function appendVoiceAssistantInput(
  groupId: string,
  payload: {
    kind: "voice_instruction" | "prompt_refine";
    taskKind?: "ask" | "document";
    text?: string;
    instruction?: string;
    sourceText?: string;
    documentPath?: string;
    voiceTranscript?: string;
    composerText?: string;
    requestId?: string;
    inputAppendId?: string;
    operation?: string;
    composerContext?: Record<string, unknown>;
    composerSnapshotHash?: string;
    language?: string;
    trigger?: Record<string, unknown>;
    by?: string;
  },
): Promise<ApiResponse<AssistantVoiceInputResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/inputs`,
    {
      method: "POST",
      body: JSON.stringify({
        kind: String(payload.kind || ""),
        ...(payload.taskKind ? { task_kind: payload.taskKind } : {}),
        text: String(payload.text || ""),
        instruction: String(payload.instruction || ""),
        source_text: String(payload.sourceText || ""),
        document_path: String(payload.documentPath || "").trim(),
        voice_transcript: String(payload.voiceTranscript || ""),
        composer_text: String(payload.composerText || ""),
        request_id: String(payload.requestId || ""),
        input_append_id: String(payload.inputAppendId || ""),
        operation: String(payload.operation || ""),
        composer_context: payload.composerContext || {},
        composer_snapshot_hash: String(payload.composerSnapshotHash || ""),
        language: String(payload.language || ""),
        trigger: payload.trigger || {},
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceInputResult>;
  return { ok: true, result: normalizeAssistantVoiceInputResult(gid, resp.result) };
}

export async function ackVoiceAssistantPromptDraft(
  groupId: string,
  payload: { requestId: string; status: "applied" | "dismissed" | "stale"; by?: string },
): Promise<ApiResponse<AssistantVoicePromptDraftMutationResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/prompt_drafts/ack`,
    {
      method: "POST",
      body: JSON.stringify({
        request_id: String(payload.requestId || "").trim(),
        status: payload.status,
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoicePromptDraftMutationResult>;
  return { ok: true, result: normalizeAssistantVoicePromptDraftMutationResult(gid, resp.result) };
}

export async function clearVoiceAssistantAskRequests(
  groupId: string,
  payload: { keepActive?: boolean; by?: string } = {},
): Promise<ApiResponse<AssistantStateResult>> {
  const gid = String(groupId || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/ask_requests/clear`,
    {
      method: "POST",
      body: JSON.stringify({
        keep_active: Boolean(payload.keepActive),
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantStateResult>;
  return { ok: true, result: normalizeAssistantStateResult(gid, resp.result) };
}

export async function archiveVoiceAssistantDocument(
  groupId: string,
  documentPath: string,
  payload: { by?: string } = {},
): Promise<ApiResponse<AssistantVoiceDocumentMutationResult>> {
  const gid = String(groupId || "").trim();
  const docPath = String(documentPath || "").trim();
  clearAssistantStateRequest(gid);
  const resp = await apiJson<unknown>(
    `/api/v1/groups/${encodeURIComponent(gid)}/assistants/voice_secretary/documents/archive`,
    {
      method: "POST",
      body: JSON.stringify({
        document_path: docPath,
        by: String(payload.by || "user").trim() || "user",
      }),
    },
  );
  clearAssistantStateRequest(gid);
  if (!resp.ok) return resp as ApiResponse<AssistantVoiceDocumentMutationResult>;
  return { ok: true, result: normalizeAssistantVoiceDocumentMutationResult(gid, resp.result) };
}
