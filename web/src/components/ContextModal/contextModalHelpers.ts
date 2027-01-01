import type {
  TaskColumnPages,
  TaskDeleteInfoById,
} from "../../features/contextModal/taskBoardData";
import type { Actor, Task } from "../../types";
import type { BoardStatus, ContextModalView, TaskDeleteInfo, TaskFilterValue } from "./model";

export type ContextModalTranslate = (
  key: string,
  fallback: string,
  vars?: Record<string, unknown>,
) => string;

export type ModalVisit = { groupId: string; isOpen: boolean };

/** Errors that mean the answer to a write was lost, or did not read as an answer. */
export const ANSWER_UNCONFIRMED = new Set([
  "NETWORK_ERROR",
  "EMPTY_RESPONSE",
  "HTTP_ERROR",
  "PARSE_ERROR",
  "daemon_unavailable",
  "task_receipt_unconfirmed",
]);

/** Errors for a write refused before it was made. Any other may follow the write. */
export const REFUSED_BEFORE_WRITE = new Set([
  "invalid_args",
  "permission_denied",
  "group_not_found",
  "task_not_found",
  "task_conflict",
  "task_changed",
  "version_conflict",
  "task_revision_unavailable",
  "task_delete_check_unavailable",
]);

export function taskTitle(task: Task | null | undefined): string {
  if (!task) return "";
  return String(task.title || task.id || "").trim();
}

/** Why a task write was refused, in the user's terms. */
export function formatTaskWriteError(
  tr: ContextModalTranslate,
  error: { code?: string; message?: string } | undefined,
  fallback: string,
): string {
  if (error?.code === "task_revision_unavailable") {
    return tr(
      "context.taskRevisionUnavailable",
      "This task's version could not be read, so nothing was saved. Reload it and try again.",
    );
  }
  if (error?.code === "task_delete_check_unavailable") {
    return tr(
      "context.taskDeleteCheckUnavailable",
      "The task's current state could not be read, so nothing was deleted. Check your connection and try again.",
    );
  }
  if (ANSWER_UNCONFIRMED.has(String(error?.code || ""))) {
    return tr(
      "context.taskWriteUnconfirmed",
      "It could not be confirmed whether this went through. Check the task's current state before trying again.",
    );
  }
  return error?.message || fallback;
}

export function deriveSelectedTaskDeleteInfo(
  selectedTask: Task | null,
  deleteInfoById: TaskDeleteInfoById,
): TaskDeleteInfo {
  const info = selectedTask ? deleteInfoById[selectedTask.id] : null;
  const reason = info?.reason;
  return {
    allowed: Boolean(info?.allowed),
    total: Number(info?.total || 0),
    reason: reason === "self_history" || reason === "subtree_history" ? reason : "",
  };
}

export function deriveSelectedTaskDeleteHint(
  selectedTask: Task | null,
  selectedTaskDeleteInfo: TaskDeleteInfo,
  tr: ContextModalTranslate,
): string {
  if (!selectedTask || selectedTaskDeleteInfo.allowed || !selectedTaskDeleteInfo.reason) {
    return "";
  }
  if (selectedTaskDeleteInfo.reason === "subtree_history") {
    return tr(
      "context.deleteTaskBlockedSubtree",
      "This task has child tasks with execution history, so delete is blocked.",
    );
  }
  return tr(
    "context.deleteTaskBlockedSelf",
    "Only tasks that never left Planned can be deleted. Move it to Archived instead.",
  );
}

/**
 * Who a task can go to: the Group's members, whether or not they have reported
 * a state, and anyone tasks already name.
 */
export function deriveAssigneeChoices(
  groupDocLoaded: boolean,
  groupActors: Actor[],
  assigneeOptions: string[],
): string[] {
  return [
    ...new Set([
      ...(groupDocLoaded ? groupActors.map((actor) => String(actor.id || "").trim()) : []),
      ...assigneeOptions,
    ]),
  ]
    .filter((id) => id && id !== "__all__")
    .sort();
}

export function buildContextModalViews(
  tr: ContextModalTranslate,
): { value: ContextModalView; label: string }[] {
  return [
    { value: "tasks", label: tr("context.tasks", "Tasks") },
    { value: "instructions", label: tr("context.agentsMd", "AGENTS.md") },
    { value: "agents", label: tr("context.agents", "Agent State") },
    { value: "self_evolving_skills", label: tr("context.skillsTab", "Skills") },
  ];
}

export function deriveBoardVisibility(params: {
  board: Record<BoardStatus, Task[]>;
  taskColumnPages: TaskColumnPages;
  tasksSummary: { archived?: number };
  taskFilter: TaskFilterValue;
  assigneeFilter: string;
  taskQuery: string;
  archivedExpanded: boolean;
  taskLoading: boolean;
}) {
  const {
    board,
    taskColumnPages,
    tasksSummary,
    taskFilter,
    assigneeFilter,
    taskQuery,
    archivedExpanded,
    taskLoading,
  } = params;
  const hasTaskFilters =
    taskFilter !== "all" || assigneeFilter !== "__all__" || taskQuery.trim().length > 0;
  const hiddenArchivedMatches =
    archivedExpanded || hasTaskFilters ? 0 : Number(tasksSummary.archived || 0);
  const visibleTaskTotal =
    board.planned.length +
    board.active.length +
    board.done.length +
    (archivedExpanded ? board.archived.length : 0);
  const hasVisibleTasks = visibleTaskTotal > 0 || taskLoading;
  const archivedToggleCount = hasTaskFilters
    ? taskColumnPages.archived.totalCount
    : Number(tasksSummary.archived || 0);
  const hasArchivedTasks =
    archivedExpanded || archivedToggleCount > 0 || Number(tasksSummary.archived || 0) > 0;
  return { hiddenArchivedMatches, hasVisibleTasks, hasArchivedTasks };
}

export function confirmCloseContextModal(params: {
  tr: ContextModalTranslate;
  hasBacklogUnsaved: boolean;
  hasSteeringUnsaved: boolean;
  hasTaskUnsaved: boolean;
}): boolean {
  const { tr, hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved } = params;
  if (typeof window === "undefined") return true;
  if (hasBacklogUnsaved) {
    return window.confirm(
      hasSteeringUnsaved || hasTaskUnsaved
        ? tr("context.unsavedAnyConfirm", "You have unsaved changes here. Discard them and close?")
        : tr(
            "context.unsavedBacklogConfirm",
            "You have an unsaved backlog draft. Discard it and close?",
          ),
    );
  }
  if (hasSteeringUnsaved && hasTaskUnsaved) {
    return window.confirm(
      tr(
        "context.unsavedCloseConfirm",
        "You have unsaved project and task changes. Discard them and close?",
      ),
    );
  }
  if (hasSteeringUnsaved) {
    return window.confirm(
      tr(
        "context.unsavedChangesConfirm",
        "You have unsaved changes in project steering. Discard them and close?",
      ),
    );
  }
  if (hasTaskUnsaved) {
    return window.confirm(
      tr("context.unsavedTaskConfirm", "You have unsaved task edits. Discard them and continue?"),
    );
  }
  return true;
}
