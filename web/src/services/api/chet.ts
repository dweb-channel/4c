import { apiForm, apiJson, withAuthToken, type ApiResponse } from "./base";
import { chetRoute, chetSessionRoute, isGroupCloneSessionScope } from "./chets";
import {
  invalidChetResponse,
  isChetAttachment,
  isChetObject,
  isChetQuote,
  isChetRecord,
  isHermesStartProblemCode,
  parseChetLinkedGroupIds,
  parseChetPage,
  parseChetSources,
  parseChetStatusValue,
  parseChetUnattended,
} from "./chetParsers";
import type {
  ChetApplyOutcome,
  ChetAttachment,
  ChetPage,
  ChetRecord,
  ChetRegistration,
  ChetSources,
  ChetStatus,
  ChetTextRequest,
  ChetUnattended,
} from "./chetTypes";

export * from "./chetTypes";
export {
  isChetAttachment,
  isChetQuote,
  isChetRecord,
  isHermesStartProblemCode,
  parseChetStatusValue,
};

/** The newest records, or the page before `before`. */
export async function fetchChetHistory(
  options: { before?: string; limit?: number } = {},
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetPage>> {
  const query = new URLSearchParams();
  if (options.before) query.set("before", options.before);
  if (options.limit) query.set("limit", String(options.limit));
  const suffix = query.size ? `?${query}` : "";
  const response = await apiJson<unknown>(
    chetSessionRoute(`/chet/history${suffix}`, chet, sessionId),
  );
  if (!response.ok) return response;
  const parsed = parseChetPage(response.result);
  return parsed
    ? { ok: true, result: parsed }
    : invalidChetResponse("Chet history response is malformed");
}

/** Records appended after `after`. */
export async function fetchChetHistoryAfter(
  after: string,
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetPage>> {
  const response = await apiJson<unknown>(
    chetSessionRoute(`/chet/history?after=${encodeURIComponent(after)}`, chet, sessionId),
  );
  if (!response.ok) return response;
  const parsed = parseChetPage(response.result);
  return parsed
    ? { ok: true, result: parsed }
    : invalidChetResponse("Chet history response is malformed");
}

/**
 * Every record about one input: the input itself and what followed it, with the Group message
 * it names, if any. Empty if unknown.
 */
export async function fetchChetInput(
  id: string,
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<{ records: ChetRecord[]; sources: ChetSources }>> {
  const response = await apiJson<unknown>(
    chetSessionRoute(`/chet/inputs/${encodeURIComponent(id)}`, chet, sessionId),
  );
  if (!response.ok) return response;
  const result = isChetObject(response.result) ? response.result : undefined;
  const records = result?.records;
  // The host answers an unknown ID with `records: null`.
  if (records === null) return { ok: true, result: { records: [], sources: new Map() } };
  if (!Array.isArray(records)) return invalidChetResponse("Chet input response is malformed");
  return {
    ok: true,
    result: { records: records.filter(isChetRecord), sources: parseChetSources(result?.sources) },
  };
}

function chetStatus(response: ApiResponse<unknown>): ApiResponse<ChetStatus> {
  if (!response.ok) return response;
  const parsed = parseChetStatusValue(response.result);
  return parsed
    ? { ok: true, result: parsed }
    : invalidChetResponse("Chet status response is malformed");
}

export async function fetchChetStatus(
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(await apiJson<unknown>(chetSessionRoute("/chet/status", chet, sessionId)));
}

/**
 * Starts Chet's session and clears a stop; it sends Chet no work. Answers with the status the
 * start left, or `chet_start_failed` with the reason that status also shows. With
 * `newSessionFor`, the status's `fresh_start_token`, it starts a new session in place of one that
 * refuses to resume; a token that no longer applies answers `chet_generation_changed`.
 */
export async function startChet(
  newSessionFor?: string,
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(
    await apiJson<unknown>(chetSessionRoute("/chet/start", chet, sessionId), {
      method: "POST",
      ...(newSessionFor ? { body: JSON.stringify({ new_session_for: newSessionFor }) } : {}),
    }),
  );
}

/**
 * Restarts the running Chet named by `generation` with its saved settings. A Chet that has
 * changed since answers `chet_generation_changed`; one with work asks for `discardCurrentWork`.
 */
export async function restartChet(
  generation: string,
  discardCurrentWork = false,
  chet?: string,
): Promise<ApiResponse<ChetApplyOutcome>> {
  return apiJson<ChetApplyOutcome>(chetRoute("/chet/restart", chet), {
    method: "POST",
    body: JSON.stringify({
      generation,
      ...(discardCurrentWork ? { discard_current_work: true } : {}),
    }),
  });
}

/**
 * Stops Chet and keeps it stopped until it is started again; its history stays. A stop that
 * could not confirm the session ended answers `chet_stop_failed` and may be tried again.
 */
export async function stopChet(
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetStatus>> {
  return chetStatus(
    await apiJson<unknown>(chetSessionRoute("/chet/stop", chet, sessionId), { method: "POST" }),
  );
}

/** Builds the authenticated URL for reading or downloading one Chet or Group clone attachment by sha256. */
export function chetAttachmentUrl(
  sha256: string,
  chet?: string,
  options?: { download?: boolean; filename?: string; sessionId?: string },
): string {
  const path = `/chet/attachments/${encodeURIComponent(sha256)}`;
  const base = isGroupCloneSessionScope(options?.sessionId)
    ? chetSessionRoute(path, chet, options?.sessionId)
    : chetRoute(path, chet);
  const query = new URLSearchParams();
  if (options?.filename) query.set("filename", options.filename);
  if (options?.download) query.set("download", "true");
  const suffix = query.size ? `?${query.toString()}` : "";
  return withAuthToken(`${base}${suffix}`);
}

/** Uploads one file to the specified Chet or Group clone's private attachment directory. */
export async function uploadChetAttachment(
  file: File,
  chet?: string,
  signal?: AbortSignal,
  sessionId?: string,
): Promise<ApiResponse<ChetAttachment>> {
  const form = new FormData();
  form.append("file", file, file.name);
  const url = isGroupCloneSessionScope(sessionId)
    ? chetSessionRoute("/chet/attachments", chet, sessionId)
    : chetRoute("/chet/attachments", chet);
  const response = await apiForm<unknown>(url, form, { signal });
  if (!response.ok) return response;
  const raw = response.result;
  const candidate = isChetObject(raw) && isChetObject(raw.attachment) ? raw.attachment : raw;
  return isChetAttachment(candidate)
    ? { ok: true, result: candidate }
    : invalidChetResponse("Chet attachment upload response is malformed");
}

/**
 * Registers one input. Only a first registration is delivered; the same ID again returns
 * `existing` and runs nothing. Any other outcome leaves the registration unknown.
 */
export async function submitChetInput(
  id: string,
  request: ChetTextRequest,
  chet?: string,
  sessionId?: string,
): Promise<ApiResponse<ChetRegistration>> {
  const response = await apiJson<unknown>(chetSessionRoute("/chet/inputs", chet, sessionId), {
    method: "POST",
    // Quotes in history or a pending draft are for display only, even on retries.
    body: JSON.stringify({ id, request: { ...request, quote: undefined } }),
  });
  if (!response.ok) return response;
  const registration = isChetObject(response.result) ? response.result.registration : undefined;
  return registration === "inserted" || registration === "existing"
    ? { ok: true, result: registration }
    : invalidChetResponse("Chet registration response is malformed");
}

/**
 * Codes the Web host returns before it registers anything: invalid input, authorization,
 * read-only Web, the Voice start gate and a stopped Chet (the host says so only for an input it
 * knows it never registered). Every other failure, including other 400s such as an unknown
 * history write and a lost response, leaves the registration unknown.
 */
const REFUSED_BEFORE_REGISTRATION = new Set([
  "invalid_request",
  "invalid_args",
  "unauthorized",
  "auth_required",
  "admin_required",
  "permission_denied",
  "read_only",
  "codex_voice_recovery_pending",
  "codex_voice_restarting",
  "chet_stopped",
  "chet_restart_required",
  "chet_session_not_found",
  "chet_session_archived",
  "chet_session_limit",
  "group_clone_source_gone",
  "group_clone_not_found",
]);

export function chetSubmissionRefused(code: string): boolean {
  return REFUSED_BEFORE_REGISTRATION.has(code);
}

export async function fetchChetUnattended(
  signal?: AbortSignal,
): Promise<ApiResponse<ChetUnattended>> {
  const response = await apiJson<unknown>("/api/v1/chet/unattended", { signal });
  return response.ok ? parseChetUnattended(response.result) : response;
}

export async function updateChetUnattended(
  enabled: boolean,
  groupIds?: readonly string[],
): Promise<ApiResponse<ChetUnattended>> {
  const response = await apiJson<unknown>("/api/v1/chet/unattended", {
    method: "PUT",
    body: JSON.stringify({ enabled, group_ids: groupIds }),
  });
  return response.ok ? parseChetUnattended(response.result) : response;
}

/** Reads the ordered list of Group IDs pinned to a Chet (empty when none are linked). */
export async function fetchChetLinkedGroups(
  chet?: string,
  signal?: AbortSignal,
): Promise<ApiResponse<string[]>> {
  const response = await apiJson<unknown>(chetRoute("/chet/linked_groups", chet), { signal });
  return response.ok ? parseChetLinkedGroupIds(response.result) : response;
}

/** Replaces the ordered list of Group IDs pinned to a Chet and returns the saved list. */
export async function updateChetLinkedGroups(
  groupIds: readonly string[],
  chet?: string,
): Promise<ApiResponse<string[]>> {
  const response = await apiJson<unknown>(chetRoute("/chet/linked_groups", chet), {
    method: "PUT",
    body: JSON.stringify({ group_ids: [...groupIds] }),
  });
  return response.ok ? parseChetLinkedGroupIds(response.result) : response;
}
