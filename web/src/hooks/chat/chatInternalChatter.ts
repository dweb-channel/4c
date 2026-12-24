import type { ChatMessageData, LedgerEvent, Task } from "../../types";
import { isConnectMessage, isCrossInstanceInboundMessage } from "../../utils/crossInstanceMessages";
import { isInboundCopy } from "../../utils/inboundCopy";

export interface InternalChatterGroupMeta {
  /** 基于组内首条消息 ID 生成的稳定标识，用于单组展开/收起状态追踪。 */
  groupId: string;
  /** 该连续协作段包含的全部原始消息（保持原时间顺序）。 */
  events: LedgerEvent[];
  /** 去重后的参与发言者标识（含已格式化的跨群对象，按出现顺序）。 */
  senders: string[];
  /** 去重后的收件人标识（含已格式化的跨群对象，按出现顺序）。 */
  recipients: string[];
  /** 该折叠段是否包含跨群/跨设备协同消息。 */
  hasCrossGroup?: boolean;
  /** 该折叠段是否包含共享工作组内的旁路协作消息（非发给本人/非公屏）。 */
  hasSharedGroup?: boolean;
}

export interface InternalChatterExpandedHeader {
  groupId: string;
  count: number;
  senders: string[];
}

export type ChatDisplayEvent = LedgerEvent & {
  /** 折叠态占位行元数据；存在时列表渲染为紧凑折叠横条而非普通气泡。 */
  _chatterGroup?: InternalChatterGroupMeta;
  /** 展开态首条消息附带的轻收起栏元数据，便于看完后一键折回。 */
  _chatterExpandedHeader?: InternalChatterExpandedHeader;
};

const USER_VISIBLE_TARGETS = new Set(["user", "@user", "@all", "all"]);

function normalizeTarget(raw: unknown): string {
  return String(raw || "")
    .trim()
    .toLowerCase();
}

function normalizeStringList(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return raw.map((item) => String(item || "").trim()).filter(Boolean);
}

function hasUserVisibleTarget(targets: readonly string[]): boolean {
  return targets.some((target) => USER_VISIBLE_TARGETS.has(normalizeTarget(target)));
}

function isHumanSenderId(raw: unknown): boolean {
  const id = String(raw || "")
    .trim()
    .toLowerCase();
  return !id || id === "user" || id === "system" || id.startsWith("user:");
}

function isCrossGroupAgentEvent(event: LedgerEvent, data: ChatMessageData): boolean {
  const sender = String(event.by || "").trim();
  return (
    sender.includes("::") ||
    isInboundCopy(event) ||
    isCrossInstanceInboundMessage(sender, data) ||
    isConnectMessage(data) ||
    Boolean(String(data.dst_group_id || "").trim()) ||
    Boolean(data.connect_message)
  );
}

/**
 * 判断消息是否属于可折叠的 Agent 协作（本群纯 Agent 互发、跨群纯 Agent 协同、
 * 以及共享工作组内由 Agent 发给其他 Agent 或其他真人的非本人旁路消息）：
 * - 人类发言（user / user:*）、发给本人或全员（user / @user / @all）、共享群公屏群聊（group_chat）、
 *   待拍板问题卡片以及外部 IM 平台（如钉钉/飞书/企微）消息一律保持展开，宁漏勿误。
 */
export function isInternalAgentChatter(event: LedgerEvent): boolean {
  if (!event || event.kind !== "chat.message") return false;
  if (event._streaming) return false;
  const sender = String(event.by || "").trim();
  if (isHumanSenderId(sender)) return false;
  const data = event.data as (ChatMessageData & { _optimistic?: unknown }) | undefined;
  if (!data || data._optimistic) return false;
  if (data.question) return false;
  // 共享群公屏群聊面向全体成员，保留展开；外部 IM 平台桥接消息保留展开。
  if (data.group_chat === true) return false;
  const sourcePlatform = String(data.source_platform || "").trim();
  if (sourcePlatform && sourcePlatform !== "group_bridge_session") return false;

  const connectSenderId = data.connect_message?.sender?.id;
  if (connectSenderId && isHumanSenderId(connectSenderId)) return false;

  const to = normalizeStringList(data.to);
  const dstTo = normalizeStringList(data.dst_to);
  const hasDestination = Boolean(
    String(data.dst_group_id || "").trim() || String(data.dst_instance_id || "").trim(),
  );

  if (hasUserVisibleTarget(to) || hasUserVisibleTarget(dstTo)) return false;

  if (hasDestination) {
    return to.length > 0 || dstTo.length > 0;
  }

  return to.length > 0;
}

function buildGroupId(firstEvent: LedgerEvent, fallbackIndex: number): string {
  const rawId = String(firstEvent.id || "").trim();
  return rawId ? `chatter:${rawId}` : `chatter:idx:${fallbackIndex}`;
}

function shortGroupLabel(title: unknown, groupId: unknown): string {
  const cleanTitle = String(title || "").trim();
  if (cleanTitle) return cleanTitle;
  const cleanId = String(groupId || "").trim();
  return cleanId;
}

function formatEventSenderToken(event: LedgerEvent): string {
  const rawBy = String(event.by || "").trim();
  const data = event.data as ChatMessageData | undefined;
  const connectSender = data?.connect_message?.sender;
  const remoteSenderLabel = String(
    data?.sender_title || data?.source_user_name || connectSender?.id || "",
  ).trim();
  const srcGroup = shortGroupLabel(data?.src_group_title, data?.src_group_id);

  if (rawBy.startsWith("connect:") || rawBy.startsWith("group_bridge:")) {
    if (srcGroup && remoteSenderLabel) return `${srcGroup} · ${remoteSenderLabel}`;
    if (remoteSenderLabel) return remoteSenderLabel;
    if (srcGroup) return srcGroup;
  }
  if (rawBy.includes("::")) {
    const [groupPart, actorPart] = rawBy.split("::", 2);
    const label = shortGroupLabel(data?.src_group_title, groupPart);
    if (label && actorPart) return `${label} · ${actorPart}`;
  }
  return rawBy;
}

function formatEventRecipientTokens(event: LedgerEvent): string[] {
  const data = event.data as ChatMessageData | undefined;
  const dstGroup = shortGroupLabel(data?.dst_group_title, data?.dst_group_id);
  const dstTo = normalizeStringList(data?.dst_to);
  if (dstGroup) {
    if (dstTo.length > 0) {
      return dstTo.map((target) => `${dstGroup} · ${target}`);
    }
    const fallbackTo = normalizeStringList(data?.to);
    if (fallbackTo.length > 0) {
      return fallbackTo.map((target) => `${dstGroup} · ${target}`);
    }
    return [dstGroup];
  }
  return normalizeStringList(data?.to);
}

function collectParticipants(events: readonly LedgerEvent[]): {
  senders: string[];
  recipients: string[];
  hasCrossGroup: boolean;
  hasSharedGroup: boolean;
} {
  const senders: string[] = [];
  const seenSenders = new Set<string>();
  const recipients: string[] = [];
  const seenRecipients = new Set<string>();
  let hasCrossGroup = false;
  let hasSharedGroup = false;

  for (const event of events) {
    const data = event.data as ChatMessageData | undefined;
    if (data && isCrossGroupAgentEvent(event, data)) {
      hasCrossGroup = true;
    }
    if (data?.sg) {
      hasSharedGroup = true;
    }
    const by = formatEventSenderToken(event);
    if (by && !seenSenders.has(by)) {
      seenSenders.add(by);
      senders.push(by);
    }
    for (const target of formatEventRecipientTokens(event)) {
      if (target && !seenRecipients.has(target)) {
        seenRecipients.add(target);
        recipients.push(target);
      }
    }
  }
  return { senders, recipients, hasCrossGroup, hasSharedGroup };
}

/**
 * 将主时间线中连续的 Agent 内部协作消息（含跨群协同）折叠为轻量占位项。
 * - `enabled === false` 时直接原样返回；
 * - 命中 `expandedGroupIds` 或 `keepVisibleIds`（跳转/高亮目标）的协作段保持展开并附带轻收起头。
 */
export function collapseInternalAgentChatter(
  messages: readonly LedgerEvent[],
  options: {
    enabled: boolean;
    expandedGroupIds?: ReadonlySet<string>;
    keepVisibleIds?: ReadonlySet<string>;
  },
): ChatDisplayEvent[] {
  if (!options.enabled || messages.length === 0) {
    return messages as ChatDisplayEvent[];
  }
  const expanded = options.expandedGroupIds;
  const keepVisible = options.keepVisibleIds;
  const result: ChatDisplayEvent[] = [];

  let i = 0;
  while (i < messages.length) {
    if (!isInternalAgentChatter(messages[i])) {
      result.push(messages[i]);
      i += 1;
      continue;
    }
    const start = i;
    while (i < messages.length && isInternalAgentChatter(messages[i])) {
      i += 1;
    }
    const segment = messages.slice(start, i);
    const groupId = buildGroupId(segment[0], start);
    const { senders, recipients, hasCrossGroup, hasSharedGroup } = collectParticipants(segment);
    const forceReveal =
      Boolean(expanded?.has(groupId)) ||
      (keepVisible != null &&
        keepVisible.size > 0 &&
        segment.some((event) => {
          const id = String(event.id || "").trim();
          return id.length > 0 && keepVisible.has(id);
        }));

    if (forceReveal) {
      result.push({
        ...segment[0],
        _chatterExpandedHeader: { groupId, count: segment.length, senders },
      });
      for (let j = 1; j < segment.length; j += 1) {
        result.push(segment[j]);
      }
    } else {
      const first = segment[0];
      const last = segment[segment.length - 1];
      result.push({
        id: groupId,
        ts: last.ts ?? first.ts,
        kind: "chat.message",
        group_id: first.group_id,
        by: first.by,
        data: { text: "", to: recipients },
        _chatterGroup: {
          groupId,
          events: segment,
          senders,
          recipients,
          hasCrossGroup,
          hasSharedGroup,
        },
      });
    }
  }
  return result;
}

/** 统计当前消息列表中存在多少个可折叠的 Agent 内部协作段和总条数。 */
export function countInternalAgentChatter(messages: readonly LedgerEvent[]): {
  groups: number;
  messages: number;
} {
  let groups = 0;
  let count = 0;
  let i = 0;
  while (i < messages.length) {
    if (!isInternalAgentChatter(messages[i])) {
      i += 1;
      continue;
    }
    groups += 1;
    while (i < messages.length && isInternalAgentChatter(messages[i])) {
      count += 1;
      i += 1;
    }
  }
  return { groups, messages: count };
}

/** 根据目标消息 ID 查找其所属的内部协作折叠组 ID（用于引用跳转自动展开）。 */
export function findChatterGroupIdForEvent(
  messages: readonly LedgerEvent[],
  targetEventId: string,
): string | null {
  const target = String(targetEventId || "").trim();
  if (!target) return null;
  let i = 0;
  while (i < messages.length) {
    if (!isInternalAgentChatter(messages[i])) {
      i += 1;
      continue;
    }
    const start = i;
    const groupId = buildGroupId(messages[start], start);
    while (i < messages.length && isInternalAgentChatter(messages[i])) {
      if (String(messages[i].id || "").trim() === target) {
        return groupId;
      }
      i += 1;
    }
  }
  return null;
}

function buildEventTitleFallbackMap(
  events: readonly LedgerEvent[] | undefined,
  displayNameMap: ReadonlyMap<string, string>,
): ReadonlyMap<string, string> {
  if (!events || events.length === 0) return displayNameMap;
  let merged: Map<string, string> | null = null;
  for (const event of events) {
    const id = String(event.by || "").trim();
    if (!id || displayNameMap.has(id)) continue;
    const data = event.data as ChatMessageData | undefined;
    const title = String(data?.sender_title || data?.source_user_name || "").trim();
    if (!title) continue;
    if (!merged) merged = new Map(displayNameMap);
    if (!merged.has(id)) merged.set(id, title);
  }
  return merged ?? displayNameMap;
}

function resolveActorLabel(id: string, displayNameMap: ReadonlyMap<string, string>): string {
  const clean = String(id || "").trim();
  if (!clean) return "";
  const mapped = displayNameMap.get(clean);
  if (mapped) return mapped;
  if (clean.startsWith("user:")) {
    const handle = clean.slice(5).trim();
    if (handle) return handle;
  }
  return clean;
}

function uniqueLabels(
  ids: readonly string[],
  displayNameMap: ReadonlyMap<string, string>,
): string[] {
  const result: string[] = [];
  const seen = new Set<string>();
  for (const id of ids) {
    const label = resolveActorLabel(id, displayNameMap);
    if (label && !seen.has(label)) {
      seen.add(label);
      result.push(label);
    }
  }
  return result;
}

function formatNameList(names: readonly string[], maxVisible: number, separator: string): string {
  if (names.length <= maxVisible) return names.join(separator);
  return `${names.slice(0, maxVisible).join(separator)} +${names.length - maxVisible}`;
}

/**
 * 格式化折叠横条上的「谁发给谁」摘要：
 * - 单发信人发给一个或多个收件人：`A → B` / `A → B、C`
 * - 多人发给同一收件人：`A、B → C`
 * - 两人互发：`A ↔ B`
 * - 多人多向协作：汇总全部参与的发/收件人（含仅收未回者）。
 */
export function formatInternalChatterParticipants(
  group: Pick<InternalChatterGroupMeta, "senders" | "recipients"> & {
    events?: readonly LedgerEvent[];
  },
  displayNameMap: ReadonlyMap<string, string>,
  separator = "、",
): string {
  const effectiveNames = buildEventTitleFallbackMap(group.events, displayNameMap);
  const senderLabels = uniqueLabels(group.senders, effectiveNames);
  const recipientLabels = uniqueLabels(group.recipients, effectiveNames);

  if (senderLabels.length === 1 && recipientLabels.length >= 1) {
    return `${senderLabels[0]} → ${formatNameList(recipientLabels, 2, separator)}`;
  }

  if (
    recipientLabels.length === 1 &&
    senderLabels.length >= 2 &&
    !senderLabels.includes(recipientLabels[0])
  ) {
    return `${formatNameList(senderLabels, 2, separator)} → ${recipientLabels[0]}`;
  }

  const allLabels: string[] = [];
  const seen = new Set<string>();
  for (const label of [...senderLabels, ...recipientLabels]) {
    if (!seen.has(label)) {
      seen.add(label);
      allLabels.push(label);
    }
  }

  if (allLabels.length === 2) {
    const bidirectional = senderLabels.length >= 2;
    return `${allLabels[0]} ${bidirectional ? "↔" : "→"} ${allLabels[1]}`;
  }

  return formatNameList(allLabels, 3, separator);
}

/** 构造悬停提示，按顺序列出每条折叠消息的「发件人 → 收件人」明细。 */
export function formatInternalChatterTooltip(
  group: Pick<InternalChatterGroupMeta, "events">,
  displayNameMap: ReadonlyMap<string, string>,
  separator = "、",
): string | undefined {
  const effectiveNames = buildEventTitleFallbackMap(group.events, displayNameMap);
  const lines: string[] = [];
  const maxLines = 6;
  for (const event of group.events.slice(0, maxLines)) {
    const by = resolveActorLabel(formatEventSenderToken(event), effectiveNames);
    const targets = uniqueLabels(formatEventRecipientTokens(event), effectiveNames);
    if (by && targets.length > 0) {
      lines.push(`${by} → ${targets.join(separator)}`);
    } else if (by) {
      lines.push(by);
    }
  }
  if (group.events.length > maxLines) {
    lines.push(`+${group.events.length - maxLines}`);
  }
  return lines.length > 0 ? lines.join("\n") : undefined;
}

const MAX_SUMMARY_CHARS = 42;

function cleanSnippetText(raw: string): string {
  const firstLine = raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0 && !line.startsWith("```") && !line.startsWith("---"));
  if (!firstLine) return "";
  const stripped = firstLine
    .replace(/^#{1,6}\s+/, "")
    .replace(/^[-*+]\s+/, "")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  if (stripped.length <= MAX_SUMMARY_CHARS) return stripped;
  return `${stripped.slice(0, MAX_SUMMARY_CHARS - 1).trimEnd()}…`;
}

/**
 * 为内部协作折叠横条提炼一句极简上下文预览：
 * 优先取最近一条消息关联的任务（如 `T1210 · 标题`），否则取最新一条非空正文的首句摘要。
 */
export function summarizeInternalChatter(
  group: Pick<InternalChatterGroupMeta, "events">,
  taskById?: ReadonlyMap<string, Task>,
): string | null {
  for (let i = group.events.length - 1; i >= 0; i -= 1) {
    const data = group.events[i]?.data as ChatMessageData | undefined;
    const refs = Array.isArray(data?.refs) ? data.refs : [];
    for (const ref of refs) {
      if (ref && typeof ref === "object" && (ref as { kind?: unknown }).kind === "task_ref") {
        const taskId = String((ref as { task_id?: unknown }).task_id || "").trim();
        if (!taskId) continue;
        const refTitle = String((ref as { title?: unknown }).title || "").trim();
        const taskTitle = refTitle || String(taskById?.get(taskId)?.title || "").trim();
        if (!taskTitle) return taskId;
        const trimmedTitle =
          taskTitle.length > MAX_SUMMARY_CHARS - taskId.length - 3
            ? `${taskTitle.slice(0, Math.max(8, MAX_SUMMARY_CHARS - taskId.length - 4)).trimEnd()}…`
            : taskTitle;
        return `${taskId} · ${trimmedTitle}`;
      }
    }
  }

  for (let i = group.events.length - 1; i >= 0; i -= 1) {
    const data = group.events[i]?.data as ChatMessageData | undefined;
    const text = typeof data?.text === "string" ? data.text : "";
    const snippet = cleanSnippetText(text);
    if (snippet) return snippet;
  }

  return null;
}
