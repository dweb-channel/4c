import type { LedgerEvent, MessageMode, MessageRef } from "../../types";
import { apiForm, apiJson } from "./base";

export async function fetchInbox(groupId: string, actorId: string, limit = 200) {
  return apiJson<{ messages: LedgerEvent[] }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/inbox/${encodeURIComponent(actorId)}?by=user&limit=${limit}`,
  );
}

export async function readInbox(groupId: string, actorId: string, limit = 50) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/inbox/${encodeURIComponent(actorId)}/read`,
    { method: "POST", body: JSON.stringify({ limit, by: "user" }) },
  );
}

/** The server's per-message attachment total; checked first to skip a doomed upload. */
export const MAX_MESSAGE_ATTACHMENT_BYTES = 100 * 1024 * 1024;

export function attachmentLimitError(files: readonly File[]) {
  const total = files.reduce((sum, file) => sum + Number(file.size || 0), 0);
  if (total <= MAX_MESSAGE_ATTACHMENT_BYTES) return null;
  return {
    ok: false as const,
    error: { code: "attachment_too_large", message: "Attachments exceed 100 MiB in total." },
  };
}

export async function sendMessage(
  groupId: string,
  text: string,
  to: string[],
  files?: File[],
  messageMode: MessageMode = "send",
  clientId = "",
  refs?: MessageRef[],
  signal?: AbortSignal,
  quote?: { eventId: string; text: string },
) {
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("to_json", JSON.stringify(to));
    form.append("path", "");
    if (quote) {
      form.append("reply_to", quote.eventId);
      if (quote.text) form.append("quote_text", quote.text);
    }
    form.append("message_mode", messageMode);
    if (clientId) form.append("client_id", clientId);
    if (refs && refs.length > 0) form.append("refs_json", JSON.stringify(refs));
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(groupId)}/send_upload`, form, { signal });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/send`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      path: "",
      message_mode: messageMode,
      client_id: clientId,
      refs: refs || [],
      ...(quote ? { reply_to: quote.eventId, quote_text: quote.text } : {}),
    }),
  });
}

export async function dispatchSlashSkill(
  groupId: string,
  payload: {
    taskText: string;
    command: string;
    capabilityId: string;
    to: string[];
    clientId?: string;
    replyTo?: string;
    quoteText?: string;
  },
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/slash_skill_dispatch`, {
    method: "POST",
    body: JSON.stringify({
      task_text: payload.taskText,
      command: payload.command,
      capability_id: payload.capabilityId,
      to: payload.to || [],
      client_id: payload.clientId || "",
      reply_to: payload.replyTo || "",
      quote_text: payload.quoteText || "",
    }),
  });
}

export async function trackedSendMessage(
  groupId: string,
  payload: {
    title: string;
    text: string;
    to: string[];
    outcome?: string;
    checklist?: Array<{ text: string; status?: string }>;
    assignee?: string;
    waiting_on?: "none" | "user" | "actor" | "external" | string;
    handoff_to?: string;
    notes?: string;
    task_priority?: string;
    idempotency_key?: string;
    refs?: MessageRef[];
  },
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/tracked_send`, {
    method: "POST",
    body: JSON.stringify({
      title: payload.title,
      text: payload.text,
      by: "user",
      to: payload.to || [],
      outcome: payload.outcome || "",
      checklist: payload.checklist || [],
      assignee: payload.assignee || "",
      waiting_on: payload.waiting_on || "actor",
      handoff_to: payload.handoff_to || "",
      notes: payload.notes || "",
      task_priority: payload.task_priority || "normal",
      idempotency_key: payload.idempotency_key || "",
      refs: payload.refs || [],
    }),
  });
}

export async function replyMessage(
  groupId: string,
  text: string,
  to: string[],
  replyTo: string,
  files?: File[],
  clientId = "",
  refs?: MessageRef[],
  quoteText = "",
  messageMode: "send" | "mail" = "send",
  signal?: AbortSignal,
) {
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("to_json", JSON.stringify(to));
    form.append("reply_to", replyTo);
    form.append("message_mode", messageMode);
    if (quoteText) form.append("quote_text", quoteText);
    if (clientId) form.append("client_id", clientId);
    if (refs && refs.length > 0) form.append("refs_json", JSON.stringify(refs));
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(groupId)}/reply_upload`, form, { signal });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/reply`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      reply_to: replyTo,
      message_mode: messageMode,
      quote_text: quoteText,
      client_id: clientId,
      refs: refs || [],
    }),
  });
}

export async function deliverMessage(
  groupId: string,
  sourceEventId: string,
  actorIds: string[],
  forceAmbiguous = false,
) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(sourceEventId)}/deliver`,
    {
      method: "POST",
      body: JSON.stringify({ actor_ids: actorIds, force_ambiguous: forceAmbiguous }),
    },
  );
}

/** Promote the original pending delivery for exactly one recipient. Never resend the message. */
export function prioritizeMessage(groupId: string, sourceEventId: string, actorId: string) {
  return apiJson<{ priority: "steer" | "next" }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(sourceEventId)}/deliver`,
    { method: "POST", body: JSON.stringify({ actor_ids: [actorId], prioritize: true }) },
  );
}

export async function cancelReplyRequest(groupId: string, sourceEventId: string) {
  return apiJson(
    `/api/v1/groups/${encodeURIComponent(groupId)}/messages/${encodeURIComponent(sourceEventId)}/reply-request/cancel`,
    { method: "POST", body: JSON.stringify({}) },
  );
}

export async function relayMessage(
  dstGroupId: string,
  text: string,
  to: string[],
  src: { groupId: string; eventId: string },
  quoteText = "",
) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(dstGroupId)}/send`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      to,
      quote_text: quoteText,
      path: "",
      message_mode: "send",
      src_group_id: src.groupId,
      src_event_id: src.eventId,
    }),
  });
}

export async function sendCrossGroupMessage(
  srcGroupId: string,
  dstGroupId: string,
  text: string,
  to: string[],
  messageMode: MessageMode = "send",
  files?: File[],
  options?: { replyTo?: string; quoteText?: string; clientId?: string; signal?: AbortSignal },
) {
  const replyMetadata = {
    ...(options?.replyTo ? { reply_to: options.replyTo } : {}),
    ...(options?.quoteText ? { quote_text: options.quoteText } : {}),
    ...(options?.clientId ? { client_id: options.clientId } : {}),
  };
  if (files && files.length > 0) {
    const tooLarge = attachmentLimitError(files);
    if (tooLarge) return tooLarge;
    // The daemon copies the uploaded files into the destination Group.
    const form = new FormData();
    form.append("by", "user");
    form.append("text", text);
    form.append("dst_group_id", dstGroupId);
    form.append("to_json", JSON.stringify(to));
    form.append("message_mode", messageMode);
    for (const [key, value] of Object.entries(replyMetadata)) form.append(key, value);
    for (const file of files) form.append("files", file);
    return apiForm(`/api/v1/groups/${encodeURIComponent(srcGroupId)}/send_upload`, form, {
      signal: options?.signal,
    });
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(srcGroupId)}/send_cross_group`, {
    method: "POST",
    body: JSON.stringify({
      text,
      by: "user",
      dst_group_id: dstGroupId,
      to,
      message_mode: messageMode,
      ...replyMetadata,
    }),
  });
}
