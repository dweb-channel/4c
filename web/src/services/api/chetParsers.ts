import type { ApiResponse } from "./base";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";
import {
  HERMES_START_PROBLEM_CODES,
  type ChetAttachment,
  type ChetGroupContext,
  type ChetGroupInput,
  type ChetGroupSource,
  type ChetImAttachment,
  type ChetImChannel,
  type ChetImChannelConnectionState,
  type ChetImInput,
  type ChetLiveActivity,
  type ChetLivePlanEntry,
  type ChetLiveTurn,
  type ChetPage,
  type ChetQuote,
  type ChetRecord,
  type ChetSources,
  type ChetStartProblem,
  type ChetStatus,
  type ChetTranscript,
  type ChetUnattended,
  type HermesStartProblemCode,
} from "./chetTypes";

export const isChetString = (value: unknown): value is string => typeof value === "string";
export const isChetObject = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
const isStringArray = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every(isChetString);

export function invalidChetResponse<T>(message: string): ApiResponse<T> {
  return { ok: false, error: { code: "invalid_response", message } };
}

export function isChetQuote(value: unknown): value is ChetQuote {
  return (
    isChetObject(value) &&
    (value.role === "user" || value.role === "assistant") &&
    isChetString(value.text) &&
    !!value.text.trim()
  );
}

export function isHermesStartProblemCode(code: unknown): code is HermesStartProblemCode {
  return (HERMES_START_PROBLEM_CODES as readonly unknown[]).includes(code);
}

function startProblem(value: unknown): ChetStartProblem | null | undefined {
  if (value === undefined || value === null) return null;
  if (!isChetObject(value) || !isChetString(value.code)) return undefined;
  if (isAcpAuthenticationCode(value.code)) return { code: value.code };
  if (isHermesStartProblemCode(value.code)) return { code: value.code };
  switch (value.code) {
    case "claude_workspace_untrusted":
      return isChetString(value.workspace)
        ? { code: "claude_workspace_untrusted", workspace: value.workspace }
        : { code: "start_failed" };
    case "start_timeout":
      return { code: "start_timeout" };
    case "runtime_retired":
      return { code: "runtime_retired" };
    case "start_failed":
      return { code: "start_failed" };
    default:
      // Newer host start-problem codes stay visible as a generic start failure without
      // invalidating live status or echoing raw fields.
      return { code: "start_failed" };
  }
}

function isGroupContext(value: unknown): value is ChetGroupContext {
  return (
    isChetObject(value) &&
    isChetString(value.group_id) &&
    isChetString(value.group_title) &&
    (value.scope_key === null || value.scope_key === undefined || isChetString(value.scope_key))
  );
}

function isContext(value: unknown): value is ChetGroupContext | null {
  return value === null || isGroupContext(value);
}

export function isChetAttachment(value: unknown): value is ChetAttachment {
  return (
    isChetObject(value) &&
    isChetString(value.path) &&
    isChetString(value.title) &&
    isChetString(value.mime_type) &&
    typeof value.bytes === "number" &&
    Number.isFinite(value.bytes) &&
    value.bytes >= 0 &&
    isChetString(value.sha256)
  );
}

function isGroupInput(value: unknown): value is ChetGroupInput {
  if (!isChetObject(value) || !isChetObject(value.sender)) return false;
  const { sender } = value;
  return (
    isChetString(value.group_id) &&
    isChetString(value.group_generation) &&
    isChetString(value.event_id) &&
    (value.reply_to === null || value.reply_to === undefined || isChetString(value.reply_to)) &&
    (sender.kind === "user" || (sender.kind === "actor" && isChetString(sender.actor_id)))
  );
}

function isGroupSource(value: unknown): value is ChetGroupSource {
  if (!isChetObject(value)) return false;
  if (value.status === "unavailable") return true;
  return (
    value.status === "available" &&
    ["group_title", "sender_title", "text", "sent_at"].every((key) => isChetString(value[key])) &&
    typeof value.has_attachments === "boolean" &&
    typeof value.truncated === "boolean" &&
    (value.copy === undefined || typeof value.copy === "boolean") &&
    (value.reply_requested === undefined || typeof value.reply_requested === "boolean") &&
    (value.message_mode === undefined || isChetString(value.message_mode)) &&
    (value.task_ids === undefined || isStringArray(value.task_ids)) &&
    (value.reply_event_id === null || isChetString(value.reply_event_id))
  );
}

/** A source this build cannot read counts as unavailable rather than hiding its input. */
export function parseChetSources(value: unknown): ChetSources {
  const map = new Map<string, ChetGroupSource>();
  if (!isChetObject(value)) return map;
  for (const [id, source] of Object.entries(value)) {
    map.set(id, isGroupSource(source) ? source : { status: "unavailable" });
  }
  return map;
}

function isTranscript(value: unknown): value is ChetTranscript {
  return (
    isChetObject(value) &&
    isChetString(value.call_id) &&
    isChetString(value.turn_id) &&
    Number.isSafeInteger(value.seq) &&
    (value.seq as number) > 0 &&
    (value.role === "user" || value.role === "assistant") &&
    isChetString(value.text) &&
    typeof value.final_update === "boolean" &&
    typeof value.complete === "boolean"
  );
}

function isImAttachment(value: unknown): value is ChetImAttachment {
  return (
    isChetObject(value) &&
    isChetString(value.kind) &&
    isChetString(value.path) &&
    isChetString(value.title) &&
    isChetString(value.mime_type) &&
    typeof value.bytes === "number" &&
    Number.isFinite(value.bytes) &&
    value.bytes >= 0 &&
    isChetString(value.sha256)
  );
}

function isImInput(value: unknown): value is ChetImInput {
  if (!isChetObject(value)) return false;
  return (
    isChetString(value.platform) &&
    isChetString(value.chat_id) &&
    isChetString(value.group_id) &&
    isChetString(value.text) &&
    (value.robot_code === undefined || isChetString(value.robot_code)) &&
    (value.message_id === undefined || isChetString(value.message_id)) &&
    (value.sender_id === undefined || isChetString(value.sender_id)) &&
    (value.sender_name === undefined || isChetString(value.sender_name)) &&
    (value.has_attachments === undefined || typeof value.has_attachments === "boolean") &&
    (value.attachments === undefined ||
      (Array.isArray(value.attachments) && value.attachments.every(isImAttachment))) &&
    (value.attachments_failed === undefined ||
      (typeof value.attachments_failed === "number" &&
        Number.isSafeInteger(value.attachments_failed) &&
        value.attachments_failed >= 0))
  );
}

const IM_CHANNEL_STATES = new Set<ChetImChannelConnectionState>([
  "connected",
  "checking",
  "disconnected",
  "rejected",
]);

function parseImChannels(value: unknown): ChetImChannel[] {
  if (!Array.isArray(value)) return [];
  const list: ChetImChannel[] = [];
  for (const item of value) {
    if (!isChetObject(item)) continue;
    if (
      !isChetString(item.platform) ||
      !isChetString(item.group_id) ||
      !isChetString(item.chat_id) ||
      !isChetString(item.connection_state) ||
      !IM_CHANNEL_STATES.has(item.connection_state as ChetImChannelConnectionState)
    ) {
      continue;
    }
    list.push({
      platform: item.platform,
      group_id: item.group_id,
      group_title: isChetString(item.group_title) ? item.group_title : item.group_id,
      chat_id: item.chat_id,
      owner_name: isChetString(item.owner_name) ? item.owner_name : "",
      connection_state: item.connection_state as ChetImChannelConnectionState,
    });
  }
  return list;
}

/** Whether a value is a record this build can show. */
export function isChetRecord(value: unknown): value is ChetRecord {
  if (!isChetObject(value) || !isChetString(value.id) || !isChetString(value.created_at))
    return false;
  switch (value.kind) {
    case "input":
      return (
        isChetObject(value.request) &&
        isChetString(value.request.text) &&
        isContext(value.request.context) &&
        (value.request.reply_to === undefined || isChetString(value.request.reply_to)) &&
        (value.request.quote === undefined ||
          (isChetString(value.request.reply_to) && isChetQuote(value.request.quote))) &&
        (value.origin === undefined ||
          value.origin === null ||
          value.origin === "first_run" ||
          value.origin === "memory_upkeep") &&
        (value.request.groups === undefined ||
          (Array.isArray(value.request.groups) && value.request.groups.every(isGroupContext))) &&
        (value.request.attachments === undefined ||
          (Array.isArray(value.request.attachments) &&
            value.request.attachments.every(isChetAttachment)))
      );
    case "voice_delegation":
      return (
        isChetObject(value.delegation) &&
        isChetString(value.delegation.call_id) &&
        isChetString(value.delegation.delegation_id) &&
        isChetString(value.delegation.text)
      );
    case "group_input":
      return (
        isGroupInput(value.input) &&
        (value.progress_only === undefined || typeof value.progress_only === "boolean")
      );
    case "group_dispatch":
      return isChetString(value.input_id);
    case "im_input":
      return isImInput(value.input);
    case "im_dispatch":
      return isChetString(value.input_id);
    case "im_delivery":
      return (
        isChetString(value.input_id) &&
        (value.status === "sent" || value.status === "failed" || value.status === "covered") &&
        (value.error === undefined || isChetString(value.error))
      );
    case "receipt":
      return (
        isChetString(value.input_id) &&
        isChetObject(value.receipt) &&
        isChetString(value.receipt.generation) &&
        isChetString(value.receipt.turn_id)
      );
    case "result":
      return (
        isStringArray(value.input_ids) &&
        isChetObject(value.outcome) &&
        ["generation", "turn_id", "status", "text", "error"].every((key) =>
          isChetString((value.outcome as Record<string, unknown>)[key]),
        )
      );
    case "not_started":
      return isChetString(value.input_id) && isChetString(value.reason);
    case "transcript":
      return isTranscript(value.transcript);
    default:
      return false;
  }
}

export function parseChetPage(result: unknown): ChetPage | null {
  if (!isChetObject(result) || !Array.isArray(result.records) || !isChetString(result.after))
    return null;
  if (!(result.before === undefined || result.before === null || isChetString(result.before)))
    return null;
  const records = result.records.filter(isChetRecord);
  return {
    records,
    sources: parseChetSources(result.sources),
    skipped: result.records.length - records.length,
    before: isChetString(result.before) ? result.before : null,
    after: result.after,
    has_more: result.has_more === true,
  };
}

function parseLivePlanEntries(value: unknown): ChetLivePlanEntry[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const entries: ChetLivePlanEntry[] = [];
  for (const item of value) {
    if (!isChetObject(item) || !isChetString(item.content)) continue;
    const content = item.content.trim();
    if (!content) continue;
    entries.push({
      content,
      status: isChetString(item.status) && item.status.trim() ? item.status.trim() : "pending",
      ...(isChetString(item.priority) && item.priority.trim()
        ? { priority: item.priority.trim() }
        : {}),
    });
  }
  return entries.length > 0 ? entries : undefined;
}

function parseLiveActivities(value: unknown): ChetLiveActivity[] {
  if (!Array.isArray(value)) return [];
  const list: ChetLiveActivity[] = [];
  for (const item of value) {
    if (!isChetObject(item)) continue;
    const activityId = isChetString(item.activity_id)
      ? item.activity_id.trim()
      : isChetString(item.id)
        ? item.id.trim()
        : "";
    if (!activityId) continue;
    const kind = isChetString(item.kind) && item.kind.trim() ? item.kind.trim() : "tool";
    const status = isChetString(item.status) && item.status.trim() ? item.status.trim() : "started";
    const summary = isChetString(item.summary) ? item.summary : "";
    const planEntries = parseLivePlanEntries(item.plan_entries);
    list.push({
      activity_id: activityId,
      kind,
      status,
      summary,
      ...(isChetString(item.tool_name) && item.tool_name ? { tool_name: item.tool_name } : {}),
      ...(isChetString(item.raw_item_type) && item.raw_item_type
        ? { raw_item_type: item.raw_item_type }
        : {}),
      ...(isChetString(item.command) && item.command ? { command: item.command } : {}),
      ...(isChetString(item.detail) && item.detail ? { detail: item.detail } : {}),
      ...(isChetString(item.ts) && item.ts ? { ts: item.ts } : {}),
      ...(isStringArray(item.file_paths) && item.file_paths.length > 0
        ? { file_paths: item.file_paths }
        : {}),
      ...(isChetString(item.query) && item.query ? { query: item.query } : {}),
      ...(isChetString(item.output_preview) && item.output_preview
        ? { output_preview: item.output_preview }
        : {}),
      ...(typeof item.diff_added === "number" && Number.isFinite(item.diff_added)
        ? { diff_added: item.diff_added }
        : {}),
      ...(typeof item.diff_removed === "number" && Number.isFinite(item.diff_removed)
        ? { diff_removed: item.diff_removed }
        : {}),
      ...(planEntries ? { plan_entries: planEntries } : {}),
    });
  }
  return list;
}

/** 宽容解析活跃 turn 的实时过程快照；缺失或结构不兼容时返回 null，避免影响主状态轮询。 */
function parseLiveTurn(value: unknown): ChetLiveTurn | null {
  if (!isChetObject(value)) return null;
  if (!isChetString(value.turn_id) || !value.turn_id.trim()) return null;
  if (!isStringArray(value.input_ids)) return null;
  const revision =
    typeof value.revision === "number" && Number.isFinite(value.revision) && value.revision >= 0
      ? Math.floor(value.revision)
      : 0;
  return {
    turn_id: value.turn_id,
    input_ids: value.input_ids,
    revision,
    thinking: isChetString(value.thinking) ? value.thinking : "",
    thinking_truncated: value.thinking_truncated === true,
    activities: parseLiveActivities(value.activities),
    text: isChetString(value.text) ? value.text : "",
  };
}

/** 供单会话状态接口与多会话列表接口共用的状态对象解析器。 */
export function parseChetStatusValue(value: unknown): ChetStatus | null {
  if (
    !isChetObject(value) ||
    !(value.generation === null || isChetString(value.generation)) ||
    !isStringArray(value.preparing) ||
    !isStringArray(value.queued) ||
    !isStringArray(value.working) ||
    typeof value.history_write_failed !== "boolean" ||
    typeof value.manually_stopped !== "boolean" ||
    startProblem(value.start_problem) === undefined
  ) {
    return null;
  }
  const live = parseLiveTurn(value.live);
  return {
    generation: value.generation,
    preparing: value.preparing,
    queued: value.queued,
    working: value.working,
    history_write_failed: value.history_write_failed,
    start_problem: startProblem(value.start_problem) ?? null,
    owner_busy: value.owner_busy === true,
    im_channels: parseImChannels(value.im_channels),
    confirmation_terminal: value.confirmation_terminal === true,
    confirmation_generation:
      isChetString(value.confirmation_generation) && value.confirmation_generation.trim()
        ? value.confirmation_generation
        : null,
    manually_stopped: value.manually_stopped,
    ...(isChetString(value.runtime) && value.runtime ? { runtime: value.runtime } : {}),
    ...(isChetString(value.effective_model) && value.effective_model.trim()
      ? { effective_model: value.effective_model.trim() }
      : value.effective_model === null
        ? { effective_model: null }
        : {}),
    ...(isChetString(value.effective_effort) && value.effective_effort.trim()
      ? { effective_effort: value.effective_effort.trim() }
      : value.effective_effort === null
        ? { effective_effort: null }
        : {}),
    restart_required: value.restart_required === true,
    ...(isChetString(value.fresh_start_token) && value.fresh_start_token
      ? { fresh_start_token: value.fresh_start_token }
      : {}),
    ...(live ? { live } : {}),
  };
}

export function parseChetUnattended(result: unknown): ApiResponse<ChetUnattended> {
  const value = isChetObject(result) ? result.unattended : undefined;
  if (!isChetObject(value) || typeof value.enabled !== "boolean") {
    return invalidChetResponse("Unattended mode response is malformed");
  }
  const periods = value.group_since;
  if (
    periods !== undefined &&
    (!isChetObject(periods) ||
      Array.isArray(periods) ||
      Object.values(periods).some((time) => !isChetString(time) || !time))
  ) {
    return invalidChetResponse("Invalid unattended Group periods");
  }
  return {
    ok: true,
    result: {
      enabled: value.enabled,
      since: isChetString(value.since) ? value.since : null,
      ...(periods === undefined ? {} : { group_since: periods as Record<string, string> }),
    },
  };
}

export function parseChetLinkedGroupIds(result: unknown): ApiResponse<string[]> {
  const raw = isChetObject(result) ? result.group_ids : undefined;
  if (!Array.isArray(raw) || raw.some((item) => typeof item !== "string")) {
    return invalidChetResponse("Chet linked groups response is malformed");
  }
  const seen = new Set<string>();
  const normalized: string[] = [];
  for (const item of raw) {
    const id = item.trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    normalized.push(id);
  }
  return { ok: true, result: normalized };
}
