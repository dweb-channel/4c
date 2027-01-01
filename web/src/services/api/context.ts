import type {
  AutomationRuleSet,
  AutomationRunResult,
  ContextDetailLevel,
  CoordinationBrief,
  GroupAutomation,
  GroupContext,
  GroupSettings,
  TaskChecklistItem,
  TaskSource,
  TaskWaitingOn,
} from "../../types";
import {
  apiJson,
  type ApiResponse,
  asRecord,
  clearContextRequest,
  contextRequestKey,
  type FetchContextOptions,
  isTaskRevision,
  normalizeContext,
  reuseSharedReadRequest,
} from "./base";
import { fetchTaskById } from "./tasks";

export * from "./capabilities";
export * from "./chatMessages";

export async function fetchContext(groupId: string, opts?: FetchContextOptions) {
  const gid = String(groupId || "").trim();
  const detail: ContextDetailLevel = opts?.detail || "summary";
  const params = new URLSearchParams();
  if (detail !== "summary") {
    params.set("detail", detail);
  }
  if (opts?.fresh) {
    clearContextRequest(gid);
    params.set("fresh", "1");
    params.set("_", String(Date.now()));
    if (opts?.noCache || opts?.signal) {
      return apiJson<unknown>(
        `/api/v1/groups/${encodeURIComponent(gid)}/context?${params.toString()}`,
        { signal: opts?.signal, cache: "no-store" },
      ).then((resp) => {
        if (!resp.ok) return resp as ApiResponse<GroupContext>;
        return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
      });
    }
    return reuseSharedReadRequest(contextRequestKey(gid, detail), async () => {
      const resp = await apiJson<unknown>(
        `/api/v1/groups/${encodeURIComponent(gid)}/context?${params.toString()}`,
        { cache: "no-store" },
      );
      if (!resp.ok) return resp as ApiResponse<GroupContext>;
      return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
    });
  }
  if (opts?.noCache || opts?.signal) {
    const suffix = params.toString();
    return apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(gid)}/context${suffix ? `?${suffix}` : ""}`,
      { signal: opts?.signal },
    ).then((resp) => {
      if (!resp.ok) return resp as ApiResponse<GroupContext>;
      return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
    });
  }
  return reuseSharedReadRequest(contextRequestKey(gid, detail), async () => {
    const suffix = params.toString();
    const resp = await apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(gid)}/context${suffix ? `?${suffix}` : ""}`,
    );
    if (!resp.ok) return resp as ApiResponse<GroupContext>;
    return { ok: true, result: normalizeContext(resp.result) } as ApiResponse<GroupContext>;
  });
}

export async function contextSync(
  groupId: string,
  ops: Array<Record<string, unknown>>,
  dryRun: boolean = false,
  ifVersion?: string,
) {
  clearContextRequest(groupId);
  try {
    const response = await apiJson<unknown>(
      `/api/v1/groups/${encodeURIComponent(groupId)}/context`,
      {
        method: "POST",
        body: JSON.stringify({
          ops,
          by: "user",
          dry_run: dryRun,
          ...(ifVersion !== undefined ? { if_version: ifVersion } : {}),
        }),
      },
    );
    // A successful HTTP status alone cannot prove a task write. In particular,
    // an empty response must not cause an editor to discard its draft.
    if (
      response.ok &&
      ops.some((op) => typeof op.op === "string" && op.op.startsWith("task.")) &&
      !taskReceiptConfirmed(response.result, ops, dryRun)
    ) {
      return {
        ok: false,
        error: {
          code: "task_receipt_unconfirmed",
          message:
            "The task change could not be confirmed. It may have been applied; check the latest state before trying again.",
        },
      } as ApiResponse<never>;
    }
    return response;
  } finally {
    clearContextRequest(groupId);
  }
}

function taskReceiptConfirmed(
  value: unknown,
  ops: Array<Record<string, unknown>>,
  dryRun: boolean,
): boolean {
  const result = asRecord(value);
  if (
    result?.success !== true ||
    result.dry_run !== dryRun ||
    !Array.isArray(result.changes) ||
    result.changes.length !== ops.length
  )
    return false;
  const changes = result.changes;
  return ops.every((op, index) => {
    const change = asRecord(changes[index]);
    return (
      change?.index === index &&
      change.op === op.op &&
      (op.op !== "task.create" ||
        (typeof change.task_id === "string" && change.task_id.trim().length > 0))
    );
  });
}

export async function updateCoordinationBrief(groupId: string, brief: CoordinationBrief) {
  const op: Record<string, unknown> = { op: "coordination.brief.update" };
  if (brief.objective !== undefined) op.objective = String(brief.objective || "");
  if (brief.current_focus !== undefined) op.current_focus = String(brief.current_focus || "");
  if (brief.constraints !== undefined)
    op.constraints = Array.isArray(brief.constraints) ? brief.constraints : [];
  if (brief.project_brief !== undefined) op.project_brief = String(brief.project_brief || "");
  if (brief.project_brief_stale !== undefined) op.project_brief_stale = !!brief.project_brief_stale;
  return contextSync(groupId, [op]);
}

function revisionUnavailable(): ApiResponse<never> {
  return {
    ok: false,
    error: {
      code: "task_revision_unavailable",
      message: "The task revision is unavailable. Reload the task before trying again.",
    },
  };
}

function deleteReadFailure(error: {
  code: string;
  message: string;
  details?: unknown;
}): ApiResponse<never> {
  if (["task_not_found", "permission_denied", "group_not_found"].includes(error.code)) {
    return { ok: false, error };
  }
  return {
    ok: false,
    error: {
      code: "task_delete_check_unavailable",
      message: "Could not check the task before deletion. Nothing was deleted; try again.",
    },
  };
}

export type TaskUpdatePatch = Partial<{
  title: string;
  outcome: string;
  assignee: string | null;
  priority: string | null;
  parent_id: string | null;
  blocked_by: string[];
  waiting_on: TaskWaitingOn;
  handoff_to: string | null;
  task_type: string;
  notes: string;
  checklist: TaskChecklistItem[];
  status: string;
  /** null removes the link; the entry itself is not changed. */
  source: TaskSource | null;
}>;

export async function updateCoordinationTask(
  groupId: string,
  taskId: string,
  patch: TaskUpdatePatch,
  expectedRev: number | undefined,
): Promise<ApiResponse<unknown>> {
  const fields = [
    "title",
    "outcome",
    "assignee",
    "priority",
    "parent_id",
    "blocked_by",
    "waiting_on",
    "handoff_to",
    "task_type",
    "notes",
    "checklist",
    "source",
  ] as const;
  const update: Record<string, unknown> = {};
  for (const field of fields) {
    if (patch[field] !== undefined) {
      // The task.update contract uses a string, including "" for no priority.
      update[field] = field === "priority" ? patch.priority || "" : patch[field];
    }
  }
  if (Object.keys(update).length === 0 && patch.status === undefined) {
    return { ok: true, result: {} };
  }
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();

  const ops: Array<Record<string, unknown>> = [];
  if (Object.keys(update).length > 0) {
    ops.push({ op: "task.update", task_id: taskId, if_task_rev: expectedRev, ...update });
  }
  if (patch.status !== undefined) {
    ops.push({
      op: "task.move",
      task_id: taskId,
      status: patch.status,
      ...(ops.length === 0 ? { if_task_rev: expectedRev } : {}),
    });
  }
  return contextSync(groupId, ops);
}

export async function moveCoordinationTask(
  groupId: string,
  taskId: string,
  status: string,
  expectedRev: number | undefined,
) {
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();
  return contextSync(groupId, [
    { op: "task.move", task_id: String(taskId || ""), status, if_task_rev: expectedRev },
  ]);
}

export async function restoreCoordinationTask(
  groupId: string,
  taskId: string,
  expectedRev: number | undefined,
) {
  if (!isTaskRevision(expectedRev)) return revisionUnavailable();
  return contextSync(groupId, [
    { op: "task.restore", task_id: String(taskId || ""), if_task_rev: expectedRev },
  ]);
}

export async function deleteCoordinationTaskConfirmed(
  groupId: string,
  taskId: string,
  confirmed: { rev: number | undefined; total: number; tasksVersion: string },
) {
  if (
    !isTaskRevision(confirmed.rev) ||
    !Number.isSafeInteger(confirmed.total) ||
    confirmed.total < 1 ||
    !confirmed.tasksVersion
  )
    return revisionUnavailable();

  const changed = (): ApiResponse<never> => ({
    ok: false,
    error: {
      code: "task_changed",
      message: "The state changed. Reload the task and confirm again.",
    },
  });

  // The confirmation came from one task-list snapshot. A root revision by
  // itself cannot detect a new or replaced child in its deletion subtree.
  const task = await fetchTaskById(groupId, taskId);
  if (!task.ok) return deleteReadFailure(task.error);
  if (
    task.result.tasksVersion !== confirmed.tasksVersion ||
    task.result.task.rev !== confirmed.rev ||
    task.result.deleteInfo.total !== confirmed.total ||
    !task.result.deleteInfo.allowed
  )
    return changed();

  // Pair that task snapshot with a whole-context revision from the same task
  // generation. The daemon checks if_version and if_task_rev under one lock.
  const context = await fetchContext(groupId, { fresh: true, detail: "summary", noCache: true });
  if (!context.ok) return deleteReadFailure(context.error);
  if (!context.result.version || !context.result.tasks_version) return revisionUnavailable();
  if (context.result.tasks_version !== task.result.tasksVersion) return changed();
  const response = await contextSync(
    groupId,
    [{ op: "task.delete", task_id: String(taskId || ""), if_task_rev: confirmed.rev }],
    false,
    context.result.version,
  );
  return !response.ok && response.error.code === "version_conflict" ? changed() : response;
}

export async function fetchSettings(groupId: string, init?: RequestInit & { noCache?: boolean }) {
  return apiJson<{ settings: GroupSettings }>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/settings`,
    init,
  );
}

export async function updateSettings(groupId: string, settings: Partial<GroupSettings>) {
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/settings`, {
    method: "PUT",
    body: JSON.stringify({ ...settings, by: "user" }),
  });
}

export async function fetchAutomation(groupId: string) {
  return apiJson<GroupAutomation>(`/api/v1/groups/${encodeURIComponent(groupId)}/automation`);
}

export async function updateAutomation(
  groupId: string,
  ruleset: AutomationRuleSet,
  expectedVersion?: number,
) {
  const body: Record<string, unknown> = {
    rules: ruleset.rules,
    snippets: ruleset.snippets,
    by: "user",
  };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/automation`, {
    method: "PUT",
    body: JSON.stringify(body),
  });
}

export async function manageAutomation(
  groupId: string,
  actions: Array<Record<string, unknown>>,
  expectedVersion?: number,
) {
  const body: Record<string, unknown> = { actions, by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<GroupAutomation>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/manage`,
    { method: "POST", body: JSON.stringify(body) },
  );
}

export async function runAutomationRule(groupId: string, ruleId: string, expectedVersion?: number) {
  const body: Record<string, unknown> = { rule_id: ruleId, by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<AutomationRunResult>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/run`,
    { method: "POST", body: JSON.stringify(body) },
  );
}

export async function resetAutomationBaseline(groupId: string, expectedVersion?: number) {
  const body: Record<string, unknown> = { by: "user" };
  if (typeof expectedVersion === "number" && Number.isFinite(expectedVersion)) {
    body.expected_version = Math.trunc(expectedVersion);
  }
  return apiJson<GroupAutomation>(
    `/api/v1/groups/${encodeURIComponent(groupId)}/automation/reset_baseline`,
    { method: "POST", body: JSON.stringify(body) },
  );
}
