import type { StreamingActivity } from "../../types";

export const DEFAULT_CCCC_TOOL_LABELS: Record<string, string> = {
  actor: "Inspect members",
  actor_notes: "Member notes",
  agent_state: "Update state",
  backlog: "Update backlog",
  capability_search: "Search skills",
  capability_use: "Load skill",
  connect: "Cross-group link",
  context_get: "Read context",
  coordination: "Sync coordination",
  debug: "Diagnostics",
  file: "Read file",
  file_send: "Send attachment",
  group: "Group info",
  help: "Protocol help",
  message_deliver: "Deliver message",
  message_history: "Message history",
  presentation: "Update board",
  repo: "Repository",
  runtime_list: "Detect runtimes",
  task: "Update tasks",
  terminal: "Inspect terminal",
  tracker: "Track status",
};

export type WorkRhythmLevel = 1 | 2 | 3 | 4;

export const RHYTHM_LEVEL_HEIGHT_PX: Record<WorkRhythmLevel, number> = { 1: 2, 2: 5, 3: 9, 4: 13 };

export const MAX_WORK_RHYTHM_BEATS = 24;

export type WorkRhythmBeat = { level: WorkRhythmLevel; failed: boolean };

export type WorkTimelineStep = {
  id: string;
  kind: string;
  status: "running" | "completed" | "failed";
  /** 人话动词或概括短语（如「读取」「修改」「运行」或人类可读工具名）。 */
  verb: string;
  /** 紧跟动词后的简短目标（如文件名、单行命令或查询词）。 */
  target: string;
  /** 仅用于摘要汇总的展示文案（不含冗长路径）。 */
  summaryLabel: string;
  diffAdded?: number;
  diffRemoved?: number;
  /** 展开详情区上半部分的输入/命令/完整路径文本。 */
  inputDetail: string;
  /** 展开详情区下半部分的输出摘录文本（保留原始换行）。 */
  outputPreview: string;
};

export type WorkTimelineTranslator = {
  toolLabel?: (toolKey: string, fallback: string) => string;
  verbLabel?: (
    verbKey: "read" | "patch" | "command" | "search" | "web",
    fallback: string,
  ) => string;
  failedLabel?: (label: string) => string;
};

function oneLine(value: string | undefined | null): string {
  return String(value || "")
    .replace(/\s+/g, " ")
    .trim();
}

function truncateLine(value: string, maxChars: number): string {
  const cleaned = oneLine(value);
  if (cleaned.length <= maxChars) return cleaned;
  return `${cleaned.slice(0, Math.max(0, maxChars - 1)).trimEnd()}…`;
}

function basenameOf(pathValue: string): string {
  const trimmed = String(pathValue || "")
    .trim()
    .replace(/[\\/]+$/, "");
  if (!trimmed) return "";
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] || trimmed;
}

function formatShortFileTarget(filePaths: readonly string[]): string {
  const clean = filePaths.map((p) => String(p || "").trim()).filter(Boolean);
  if (clean.length === 0) return "";
  const first = basenameOf(clean[0]);
  if (clean.length === 1) return first;
  return `${first} +${clean.length - 1}`;
}

export function isInternalReplyToolActivity(item: StreamingActivity): boolean {
  const raw = `${item.tool_name || ""} ${item.summary || ""}`.toLowerCase();
  return /cccc_message_(?:reply|send)|cccc_inbox_read|cccc_bootstrap/.test(raw);
}

export function isPureThinkingActivity(item: StreamingActivity): boolean {
  const kind = String(item.kind || "")
    .trim()
    .toLowerCase();
  const rawType = String(item.raw_item_type || "")
    .trim()
    .toLowerCase();
  const hasToolTarget = Boolean(
    String(item.tool_name || "").trim() ||
    String(item.command || "").trim() ||
    String(item.query || "").trim() ||
    (Array.isArray(item.file_paths) && item.file_paths.length > 0),
  );
  if (hasToolTarget) return false;
  return kind === "thinking" || rawType === "reasoning";
}

export function cleanWorkToolSummary(
  value: string | undefined,
  resolveToolLabel?: (key: string, fallback: string) => string,
): { label: string; failed: boolean } {
  const raw = oneLine(value);
  if (!raw) return { label: "", failed: false };
  const failedMatch = /^failed:\s*(.+)$/i.exec(raw);
  const failed = Boolean(failedMatch);
  let body = (failedMatch ? failedMatch[1] : raw).trim();
  body = body.replace(/^run\s+/i, "").trim();

  const ccccMatch = /^(?:mcp__?cccc__?)?cccc_([a-z0-9_]+)$/i.exec(body);
  if (ccccMatch) {
    const key = ccccMatch[1].toLowerCase();
    const fallback = DEFAULT_CCCC_TOOL_LABELS[key] || key.replace(/_/g, " ");
    return { label: resolveToolLabel ? resolveToolLabel(key, fallback) : fallback, failed };
  }
  const genericMcp = /^mcp__?([a-z0-9_-]+)__([a-z0-9_-]+)$/i.exec(body);
  if (genericMcp) {
    return { label: `${genericMcp[1]}:${genericMcp[2]}`, failed };
  }
  return { label: body, failed };
}

function normalizeStepStatus(
  status: string | undefined,
  kind: string,
  parsedFailed: boolean,
  isLive = false,
): WorkTimelineStep["status"] {
  const norm = String(status || "")
    .trim()
    .toLowerCase();
  if (norm === "failed" || norm === "error" || kind === "error" || parsedFailed) {
    return "failed";
  }
  if (isLive && norm !== "completed") {
    return "running";
  }
  if (norm === "started" || norm === "updated" || norm === "running") {
    return "running";
  }
  return "completed";
}

function inferSemanticKind(activity: {
  kind?: string;
  toolName?: string;
  command?: string;
  filePaths?: readonly string[];
  query?: string;
}): string {
  const kind = String(activity.kind || "")
    .trim()
    .toLowerCase();
  if (
    kind === "read" ||
    kind === "patch" ||
    kind === "command" ||
    kind === "search" ||
    kind === "web" ||
    kind === "thinking" ||
    kind === "commentary" ||
    kind === "error"
  ) {
    return kind;
  }
  const tool = String(activity.toolName || "")
    .trim()
    .toLowerCase();
  if (activity.command) return "command";
  if (/^(?:read|view|cat|get_file|read_file)/.test(tool)) return "read";
  if (/^(?:edit|write|patch|replace|apply_patch|multiedit)/.test(tool)) return "patch";
  if (/^(?:web_?search|web_?fetch|fetch_?url|search_?web)/.test(tool)) return "web";
  if (/^(?:grep|glob|find|search|ripgrep)/.test(tool)) return "search";
  return kind || "tool";
}

function resolveHumanVerbAndTarget(args: {
  kind: string;
  summary: string;
  toolName?: string;
  command?: string;
  filePaths?: readonly string[];
  query?: string;
  detail?: string;
  translator?: WorkTimelineTranslator;
}): { verb: string; target: string; summaryLabel: string; parsedFailed: boolean } {
  const parsed = cleanWorkToolSummary(args.summary || args.toolName, args.translator?.toolLabel);
  const verbOf = (key: "read" | "patch" | "command" | "search" | "web", fallback: string) =>
    args.translator?.verbLabel ? args.translator.verbLabel(key, fallback) : fallback;

  const filePaths = Array.isArray(args.filePaths)
    ? args.filePaths.map((p) => String(p || "").trim()).filter(Boolean)
    : [];
  const command = oneLine(args.command);
  const query = oneLine(args.query);
  const detailLine = oneLine(args.detail);

  if (args.kind === "read" && filePaths.length > 0) {
    const verb = verbOf("read", "Read");
    return {
      verb,
      target: formatShortFileTarget(filePaths),
      summaryLabel: `${verb} ${basenameOf(filePaths[0])}`,
      parsedFailed: parsed.failed,
    };
  }
  if (args.kind === "patch" && filePaths.length > 0) {
    const verb = verbOf("patch", "Edit");
    return {
      verb,
      target: formatShortFileTarget(filePaths),
      summaryLabel: `${verb} ${basenameOf(filePaths[0])}`,
      parsedFailed: parsed.failed,
    };
  }
  if (args.kind === "command" && command) {
    const verb = verbOf("command", "Run");
    return {
      verb,
      target: truncateLine(command, 68),
      summaryLabel: `${verb} ${truncateLine(command, 22)}`,
      parsedFailed: parsed.failed,
    };
  }
  if (args.kind === "search" && query) {
    const verb = verbOf("search", "Search");
    return {
      verb,
      target: truncateLine(query, 64),
      summaryLabel: `${verb} ${truncateLine(query, 20)}`,
      parsedFailed: parsed.failed,
    };
  }
  if (args.kind === "web" && (query || detailLine)) {
    const verb = verbOf("web", "Web");
    const rawTarget = query || detailLine;
    return {
      verb,
      target: truncateLine(rawTarget, 64),
      summaryLabel: `${verb} ${truncateLine(rawTarget, 20)}`,
      parsedFailed: parsed.failed,
    };
  }

  // 通用工具与旧格式活动：保持原始人类可读摘要，目标取命令/文件/查询/详情之一。
  let target = "";
  if (command) {
    target = truncateLine(command, 68);
  } else if (filePaths.length > 0) {
    target = formatShortFileTarget(filePaths);
  } else if (query) {
    target = truncateLine(query, 64);
  } else if (detailLine && detailLine !== parsed.label) {
    target = truncateLine(detailLine, 68);
  }
  return {
    verb: parsed.label || args.kind || "Working",
    target,
    summaryLabel: parsed.label || args.kind || "Working",
    parsedFailed: parsed.failed,
  };
}

function buildInputDetail(args: {
  command?: string;
  filePaths?: readonly string[];
  query?: string;
  detail?: string;
  target: string;
  verb: string;
}): string {
  const lines: string[] = [];
  const command = String(args.command || "").trim();
  const filePaths = Array.isArray(args.filePaths)
    ? args.filePaths.map((p) => String(p || "").trim()).filter(Boolean)
    : [];
  const query = String(args.query || "").trim();
  const detail = String(args.detail || "").trim();

  if (command) lines.push(`$ ${command}`);
  if (filePaths.length > 0) {
    const joined = filePaths.join("\n");
    // 只有路径比短目标提供更多信息（带目录或多文件）或已有命令/输出时才展示完整路径。
    if (filePaths.length > 1 || joined !== args.target || command) {
      lines.push(joined);
    }
  }
  if (query && query !== args.target) {
    lines.push(query);
  }
  if (
    detail &&
    detail !== args.verb &&
    detail !== args.target &&
    detail !== command &&
    detail !== query
  ) {
    lines.push(detail);
  }
  return lines.join("\n").trim();
}

export function buildWorkTimelineStepFromActivity(
  activity: StreamingActivity,
  translator?: WorkTimelineTranslator,
  options?: { isLive?: boolean },
): WorkTimelineStep {
  const kind = inferSemanticKind({
    kind: activity.kind,
    toolName: activity.tool_name,
    command: activity.command,
    filePaths: activity.file_paths,
    query: activity.query,
  });
  const { verb, target, summaryLabel, parsedFailed } = resolveHumanVerbAndTarget({
    kind,
    summary: activity.summary,
    toolName: activity.tool_name,
    command: activity.command,
    filePaths: activity.file_paths,
    query: activity.query,
    detail: activity.detail,
    translator,
  });
  const status = normalizeStepStatus(activity.status, kind, parsedFailed, options?.isLive);
  const inputDetail = buildInputDetail({
    command: activity.command,
    filePaths: activity.file_paths,
    query: activity.query,
    detail: activity.detail,
    target,
    verb,
  });
  const outputPreview = String(activity.output_preview || "").trim();
  const displayVerb =
    status === "failed" && translator?.failedLabel && !/^failed[:：]/i.test(verb)
      ? translator.failedLabel(verb)
      : verb;

  return {
    id: activity.id,
    kind,
    status,
    verb: displayVerb,
    target,
    summaryLabel,
    diffAdded: activity.diff_added,
    diffRemoved: activity.diff_removed,
    inputDetail,
    outputPreview,
  };
}

/**
 * 过滤掉内部协议噪声与重复失败重试，生成用于落盘 `WorkRhythmBar` 展示的干净步骤列表。
 */
export function buildSettledWorkTimelineSteps(
  activities: readonly StreamingActivity[],
  translator?: WorkTimelineTranslator,
): { steps: WorkTimelineStep[]; rawToolActivities: StreamingActivity[] } {
  const rawToolActivities = Array.isArray(activities)
    ? activities.filter(
        (item) =>
          item &&
          item.kind !== "plan" &&
          item.kind !== "queued" &&
          !isPureThinkingActivity(item) &&
          !isInternalReplyToolActivity(item) &&
          cleanWorkToolSummary(item.summary || item.tool_name, translator?.toolLabel).label,
      )
    : [];

  const allSteps = rawToolActivities.map((item) =>
    buildWorkTimelineStepFromActivity(item, translator, { isLive: false }),
  );
  const succeededLabels = new Set<string>();
  for (const step of allSteps) {
    if (step.status !== "failed") succeededLabels.add(step.summaryLabel);
  }
  // 同一步工具在回合内重试成功后，隐去瞬时失败记录，避免界面噪音。
  const steps = allSteps.filter(
    (step) => !(step.status === "failed" && succeededLabels.has(step.summaryLabel)),
  );
  return { steps, rawToolActivities };
}

function levelForActivity(activity: StreamingActivity): WorkRhythmBeat {
  const kind = inferSemanticKind({
    kind: activity.kind,
    toolName: activity.tool_name,
    command: activity.command,
    filePaths: activity.file_paths,
    query: activity.query,
  });
  const statusNorm = String(activity.status || "")
    .trim()
    .toLowerCase();
  const failed =
    statusNorm === "failed" ||
    statusNorm === "error" ||
    kind === "error" ||
    /^failed:/i.test(String(activity.summary || "").trim());

  let level: WorkRhythmLevel;
  if (kind === "patch") {
    level = 4;
  } else if (kind === "command" || kind === "tool" || kind === "error") {
    level = 3;
  } else if (kind === "read" || kind === "search" || kind === "web") {
    level = 2;
  } else {
    level = 1;
  }
  return { level, failed };
}

/**
 * 参考 Cindy `buildWorkRhythm`：根据本轮真实步骤映射 4 级柱高（最多采样 24 根）。
 * - Level 1 (2px)：思考 / 过渡说明
 * - Level 2 (5px)：读文件 / 搜索 / 联网检索
 * - Level 3 (9px)：执行命令 / 工具调用
 * - Level 4 (13px)：修改文件（patch）
 * 失败步骤额外保留 `failed: true` 以玫瑰红提示；采样超 24 根时等距抽样保留尾步与失败信号。
 */
export function buildWorkRhythm(
  activities: readonly StreamingActivity[],
  hasThought = false,
): WorkRhythmBeat[] {
  const rawBeats: WorkRhythmBeat[] = [];
  if (hasThought) {
    rawBeats.push({ level: 1, failed: false });
  }
  for (const item of Array.isArray(activities) ? activities : []) {
    if (!item) continue;
    if (item.kind === "plan" || item.kind === "queued" || isInternalReplyToolActivity(item)) {
      continue;
    }
    if (isPureThinkingActivity(item)) {
      // 避免把已注入的首个思考节拍重复叠加过多
      if (rawBeats.length === 0 || rawBeats[rawBeats.length - 1]?.level !== 1) {
        rawBeats.push({ level: 1, failed: false });
      }
      continue;
    }
    rawBeats.push(levelForActivity(item));
  }

  if (rawBeats.length === 0) {
    return hasThought
      ? [
          { level: 1, failed: false },
          { level: 1, failed: false },
          { level: 1, failed: false },
        ]
      : [];
  }

  // 仅有极少步骤（1 步纯思考）时补足至 3 根低矮静默柱，避免单根 2px 像素点显得像噪点。
  if (rawBeats.length === 1 && rawBeats[0].level === 1 && !rawBeats[0].failed) {
    return [
      { level: 1, failed: false },
      { level: 1, failed: false },
      { level: 1, failed: false },
    ];
  }

  if (rawBeats.length <= MAX_WORK_RHYTHM_BEATS) {
    return rawBeats;
  }

  // 超过 24 根时按桶均匀降采样，每桶取最高强度与错误标记（保证高价值动作与失败不被吞掉）。
  const sampled: WorkRhythmBeat[] = [];
  const bucketSize = rawBeats.length / MAX_WORK_RHYTHM_BEATS;
  for (let i = 0; i < MAX_WORK_RHYTHM_BEATS; i += 1) {
    const start = Math.floor(i * bucketSize);
    const end = Math.max(start + 1, Math.floor((i + 1) * bucketSize));
    let maxLevel: WorkRhythmLevel = 1;
    let anyFailed = false;
    for (let j = start; j < end && j < rawBeats.length; j += 1) {
      if (rawBeats[j].level > maxLevel) maxLevel = rawBeats[j].level;
      if (rawBeats[j].failed) anyFailed = true;
    }
    sampled.push({ level: maxLevel, failed: anyFailed });
  }
  return sampled;
}
