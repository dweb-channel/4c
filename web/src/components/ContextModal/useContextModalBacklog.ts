import { useCallback, useEffect, useMemo, useState, type MutableRefObject } from "react";
import {
  fetchTaskById,
  moveCoordinationTask,
  updateCoordinationTask,
  type ApiResponse,
} from "../../services/api";
import { useGroupStore } from "../../stores";
import { useBacklogSignals } from "../../stores/backlogSignals";
import type { BacklogSource, Task } from "../../types";
import type { BacklogScopeState } from "./backlog/BacklogPanel";
import {
  backlogFormDirty,
  findEntryById,
  sameSource,
  sourceInFile,
  type BacklogForm,
  type BacklogIntent,
} from "./backlog/backlogModel";
import { loadTasksView, saveTasksView, type TasksView } from "./backlog/taskViewPreference";
import { useBacklog } from "./backlog/useBacklog";
import type { TaskBacklogLink } from "./coordination/TaskEditorPanel";
import { taskStatus, type ContextModalView, type TaskDraft } from "./model";
import type { ContextModalTranslate, ModalVisit } from "./contextModalHelpers";

interface UseContextModalBacklogParams {
  groupId: string;
  isOpen: boolean;
  activeView: ContextModalView;
  webReadOnly: boolean;
  modalVisitRef: MutableRefObject<ModalVisit>;
  taskOpenSeqRef: MutableRefObject<number>;
  selectedTaskIdRef: MutableRefObject<string>;
  taskDraftRef: MutableRefObject<TaskDraft | null>;
  selectedTask: Task | null;
  taskEditorMode: "none" | "create" | "edit";
  taskMap: Map<string, Task>;
  loadTaskDetail: (taskId: string) => Promise<Task | null>;
  readTaskNow: (taskId: string) => Promise<Task | null>;
  refreshTasks: () => Promise<void>;
  applyContextWriteback: <T>(response: ApiResponse<T>) => Promise<ApiResponse<T>>;
  taskWriteError: (
    error: { code?: string; message?: string } | undefined,
    fallback: string,
  ) => string;
  confirmDiscardTaskChanges: () => boolean;
  onEnterBacklogView: () => void;
  onSelectTask: (task: Task) => void;
  onBoardError: (message: string) => void;
  onExpandArchived: () => void;
  tr: ContextModalTranslate;
}

export function useContextModalBacklog({
  groupId,
  isOpen,
  activeView,
  webReadOnly,
  modalVisitRef,
  taskOpenSeqRef,
  selectedTaskIdRef,
  taskDraftRef,
  selectedTask,
  taskEditorMode,
  taskMap,
  loadTaskDetail,
  readTaskNow,
  refreshTasks,
  applyContextWriteback,
  taskWriteError,
  confirmDiscardTaskChanges,
  onEnterBacklogView,
  onSelectTask,
  onBoardError,
  onExpandArchived,
  tr,
}: UseContextModalBacklogParams) {
  const groupDocLoaded = useGroupStore((state) => state.groupDoc?.group_id === groupId);
  const backlogScopeKey = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? String(state.groupDoc.active_scope_key || "") : "",
  );
  const backlogScopeUrl = useGroupStore((state) => {
    const doc = state.groupDoc;
    if (doc?.group_id !== groupId || !doc.active_scope_key) return "";
    return String(doc.scopes?.find((scope) => scope.scope_key === doc.active_scope_key)?.url || "");
  });
  const backlogScopeState: BacklogScopeState = !groupDocLoaded
    ? "loading"
    : backlogScopeKey && backlogScopeUrl
      ? "ready"
      : "none";
  const backlogScope = useMemo(
    () =>
      backlogScopeState === "ready" && !webReadOnly
        ? { scopeKey: backlogScopeKey, scopeUrl: backlogScopeUrl }
        : null,
    [backlogScopeKey, backlogScopeState, backlogScopeUrl, webReadOnly],
  );
  const backlog = useBacklog(groupId, backlogScope);
  const backlogRevision = useBacklogSignals((state) => state.revisions[groupId] || 0);
  const [tasksView, setTasksView] = useState<TasksView>("board");
  const [backlogForm, setBacklogForm] = useState<BacklogForm | null>(null);
  const [backlogIntent, setBacklogIntent] = useState<BacklogIntent | null>(null);
  const showingBacklog = !webReadOnly && activeView === "tasks" && tasksView === "backlog";
  const hasBacklogUnsaved = backlogFormDirty(backlogForm);

  // The backlog is read when the modal opens, so a task can name the entry it came from, and
  // again when the backlog view is shown or its file changes while it is. Never on a timer.
  const reloadBacklog = backlog.reload;
  const backlogReadTrigger =
    !isOpen || !backlogScope ? "" : showingBacklog ? `shown:${backlogRevision}` : "hidden";
  useEffect(() => {
    if (backlogReadTrigger) void reloadBacklog();
  }, [backlogReadTrigger, reloadBacklog]);

  const chooseTasksView = useCallback(
    (view: TasksView) => {
      setTasksView(view);
      saveTasksView(groupId, view);
    },
    [groupId],
  );

  // From a task to the backlog view, which then does what the intent asks.
  const goToBacklog = useCallback(
    (intent: BacklogIntent) => {
      if (!confirmDiscardTaskChanges()) return;
      onEnterBacklogView();
      chooseTasksView("backlog");
      setBacklogIntent(intent);
    },
    [chooseTasksView, confirmDiscardTaskChanges, onEnterBacklogView],
  );

  // The backlog view calls back after its own writes, perhaps once the page has moved on. Each
  // call is bound to the Group it was made for: a late call from an earlier Group does nothing,
  // as task IDs repeat across Groups. The visit it returns marks when the call began.
  const backlogVisit = useCallback(() => {
    const visit = modalVisitRef.current;
    return visit.groupId === groupId ? visit : null;
  }, [groupId, modalVisitRef]);

  // Opens a task in the drawer over the backlog view, like a subtask link: only the latest
  // request applies, and a later selection or edit cancels it.
  const openTaskFromBacklog = useCallback(
    async (taskId: string, read: () => Promise<Task | null>) => {
      const visit = backlogVisit();
      if (!visit) return;
      const request = ++taskOpenSeqRef.current;
      const selected = selectedTaskIdRef.current;
      const draft = taskDraftRef.current;
      const task = await read();
      if (
        modalVisitRef.current !== visit ||
        taskOpenSeqRef.current !== request ||
        selectedTaskIdRef.current !== selected ||
        taskDraftRef.current !== draft
      ) {
        return;
      }
      if (!task) {
        onBoardError(
          tr("context.taskNotLoaded", "{{id}} could not be loaded. Try again.", { id: taskId }),
        );
        return;
      }
      if (taskStatus(task) === "archived") onExpandArchived();
      onSelectTask(task);
    },
    [
      backlogVisit,
      modalVisitRef,
      onBoardError,
      onExpandArchived,
      onSelectTask,
      selectedTaskIdRef,
      taskDraftRef,
      taskOpenSeqRef,
      tr,
    ],
  );

  const openTaskById = useCallback(
    (taskId: string) =>
      openTaskFromBacklog(
        taskId,
        async () =>
          taskMap.get(taskId) || (await loadTaskDetail(taskId)) || (await readTaskNow(taskId)),
      ),
    [loadTaskDetail, openTaskFromBacklog, readTaskNow, taskMap],
  );

  const showPromotedTask = useCallback(
    (taskId: string) => openTaskFromBacklog(taskId, () => readTaskNow(taskId)),
    [openTaskFromBacklog, readTaskNow],
  );

  // Links a task to the entry it was put back as. The task is read first: one that already
  // names this entry is done, perhaps by an earlier try, and one that names another is left
  // alone. The linked task is read again, so archiving it later is fenced on that version.
  const linkTaskSource = useCallback(
    async (taskId: string, source: BacklogSource): Promise<{ task: Task } | { error: string }> => {
      const visit = backlogVisit();
      if (!visit) return { error: "" };
      const isCurrent = () => modalVisitRef.current === visit;
      const fallback = tr("context.failedToApplyChanges", "Failed to apply changes");
      const linkedElsewhere = () => ({
        error: tr(
          "context.backlogTaskLinkedElsewhere",
          "{{id}} is already linked to another entry, so it was left as it is.",
          { id: taskId },
        ),
      });
      const read = await fetchTaskById(groupId, taskId);
      if (!isCurrent()) return { error: "" };
      if (!read.ok) return { error: taskWriteError(read.error, fallback) };
      const task = read.result.task;
      if (sameSource(task.source, source)) return { task };
      if (task.source) return linkedElsewhere();
      const resp = await updateCoordinationTask(groupId, taskId, { source }, task.rev);
      if (!isCurrent()) return { error: "" };
      if (!resp.ok) return { error: taskWriteError(resp.error, fallback) };
      await applyContextWriteback(resp);
      if (!isCurrent()) return { error: "" };
      await refreshTasks();
      const linked = await fetchTaskById(groupId, taskId);
      if (!isCurrent()) return { error: "" };
      // Without its new version, archiving it is refused rather than guessed.
      if (!linked.ok) return { task: { ...task, source, rev: undefined } };
      return sameSource(linked.result.task.source, source)
        ? { task: linked.result.task }
        : linkedElsewhere();
    },
    [applyContextWriteback, backlogVisit, groupId, modalVisitRef, refreshTasks, taskWriteError, tr],
  );

  // Archives the task as it was when the question was asked; a task changed since stays.
  const archiveTaskFromBacklog = useCallback(
    async (task: Task): Promise<string> => {
      const visit = backlogVisit();
      if (!visit) return "";
      const isCurrent = () => modalVisitRef.current === visit;
      const resp = await moveCoordinationTask(groupId, task.id, "archived", task.rev);
      if (!isCurrent()) return "";
      if (!resp.ok) {
        return resp.error?.code === "task_conflict"
          ? tr(
              "context.backlogArchiveChanged",
              "{{id}} has changed since, so it was not archived.",
              { id: task.id },
            )
          : taskWriteError(
              resp.error,
              tr("context.failedToApplyChanges", "Failed to apply changes"),
            );
      }
      await applyContextWriteback(resp);
      if (isCurrent()) await refreshTasks();
      return "";
    },
    [applyContextWriteback, backlogVisit, groupId, modalVisitRef, refreshTasks, taskWriteError, tr],
  );

  const clearBacklogIntent = useCallback(() => setBacklogIntent(null), []);
  const updateBacklogForm = useCallback(
    (update: (current: BacklogForm | null) => BacklogForm | null) => setBacklogForm(update),
    [],
  );

  const resetBacklogState = useCallback((nextGroupId: string) => {
    setTasksView(loadTasksView(nextGroupId));
    setBacklogForm(null);
    setBacklogIntent(null);
  }, []);

  // What the drawer shows of a task's backlog entry. An entry the file read cannot settle is
  // left out rather than guessed; a task goes back only to the entry it came from.
  const backlogSnapshot = backlog.snapshot;
  const backlogLoading = backlog.loading;
  const selectedTaskBacklogLink = useMemo<TaskBacklogLink | null>(() => {
    if (webReadOnly || taskEditorMode !== "edit" || !selectedTask) return null;
    const task = selectedTask;
    const status = taskStatus(task);
    const unfinished = status === "planned" || status === "active";
    const putBack = () => goToBacklog({ kind: "putBack", task });
    const source = task.source;
    if (source?.kind === "tracker") return null;
    if (!source) {
      return backlogSnapshot?.configured && backlogSnapshot.exists && unfinished
        ? { onPutBack: putBack }
        : null;
    }
    if (!backlogSnapshot) return backlogLoading ? { sourceTitle: "" } : null;
    const located = sourceInFile(backlogSnapshot, source)
      ? findEntryById(backlogSnapshot, source.entry_id)
      : null;
    if (!located) return { sourceTitle: null };
    return {
      sourceTitle: located.entry.title || source.entry_id,
      onShowSource: () => goToBacklog({ kind: "show", source }),
      onUpdateSource: () => goToBacklog({ kind: "return", task }),
      onPutBack: unfinished ? putBack : undefined,
    };
  }, [backlogLoading, backlogSnapshot, goToBacklog, selectedTask, taskEditorMode, webReadOnly]);

  return {
    groupDocLoaded,
    backlog,
    backlogScopeKey,
    backlogScopeUrl,
    backlogScopeState,
    tasksView,
    chooseTasksView,
    showingBacklog,
    backlogForm,
    updateBacklogForm,
    backlogIntent,
    clearBacklogIntent,
    hasBacklogUnsaved,
    openTaskById,
    showPromotedTask,
    linkTaskSource,
    archiveTaskFromBacklog,
    selectedTaskBacklogLink,
    resetBacklogState,
  };
}
