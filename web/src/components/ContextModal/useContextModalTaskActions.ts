import {
  useCallback,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import {
  contextSync,
  deleteCoordinationTaskConfirmed,
  isTaskRevision,
  moveCoordinationTask,
  restoreCoordinationTask,
  updateCoordinationBrief,
  updateCoordinationTask,
  type ApiResponse,
} from "../../services/api";
import { reloadContextAfterWrite } from "../../features/contextModal/contextWriteback";
import type { TaskDeleteInfoById } from "../../features/contextModal/taskBoardData";
import type { Task } from "../../types";
import { newClientId } from "../../utils/clientId";
import {
  checklistToSave,
  parseLineList,
  parseLines,
  taskDraftPatch,
  taskHoldsDraftSave,
  taskStatus,
  taskToDraft,
  type BoardStatus,
  type BriefDraft,
  type TaskDraft,
  type TaskStale,
} from "./model";
import {
  ANSWER_UNCONFIRMED,
  REFUSED_BEFORE_WRITE,
  formatTaskWriteError,
  taskTitle,
  type ContextModalTranslate,
  type ModalVisit,
} from "./contextModalHelpers";

interface UseContextModalTaskActionsParams {
  groupId: string;
  onSyncContext: () => Promise<void>;
  modalVisitRef: MutableRefObject<ModalVisit>;
  editorSessionRef: MutableRefObject<number>;
  savingTaskSession: MutableRefObject<number | null>;
  taskDraftRef: MutableRefObject<TaskDraft | null>;
  briefDraft: BriefDraft;
  taskEditorMode: "none" | "create" | "edit";
  taskDraft: TaskDraft | null;
  selectedTaskId: string;
  selectedTask: Task | null;
  deleteInfoById: TaskDeleteInfoById;
  refreshTasks: () => Promise<void>;
  loadTaskDetail: (taskId: string) => Promise<Task | null>;
  forgetTask: (taskId: string) => void;
  confirmDiscardTaskChanges: () => boolean;
  setSyncBusy: Dispatch<SetStateAction<boolean>>;
  setSyncError: Dispatch<SetStateAction<string>>;
  setBoardError: Dispatch<SetStateAction<string>>;
  setEditingBrief: Dispatch<SetStateAction<boolean>>;
  setTaskStale: Dispatch<SetStateAction<TaskStale>>;
  setTaskEditorMode: Dispatch<SetStateAction<"none" | "create" | "edit">>;
  setSelectedTaskId: Dispatch<SetStateAction<string>>;
  setTaskDraft: Dispatch<SetStateAction<TaskDraft | null>>;
  setFocusedTaskOnly: Dispatch<SetStateAction<boolean>>;
  tr: ContextModalTranslate;
}

export function useContextModalTaskActions({
  groupId,
  onSyncContext,
  modalVisitRef,
  editorSessionRef,
  savingTaskSession,
  taskDraftRef,
  briefDraft,
  taskEditorMode,
  taskDraft,
  selectedTaskId,
  selectedTask,
  deleteInfoById,
  refreshTasks,
  loadTaskDetail,
  forgetTask,
  confirmDiscardTaskChanges,
  setSyncBusy,
  setSyncError,
  setBoardError,
  setEditingBrief,
  setTaskStale,
  setTaskEditorMode,
  setSelectedTaskId,
  setTaskDraft,
  setFocusedTaskOnly,
  tr,
}: UseContextModalTaskActionsParams) {
  // The last failed try to create the task open in the drawer, by what it sent.
  const lastCreateRef = useRef<{
    session: number;
    sent: string;
    requestId: string;
    mayExist: boolean;
  } | null>(null);

  const taskWriteError = useCallback(
    (error: { code?: string; message?: string } | undefined, fallback: string) =>
      formatTaskWriteError(tr, error, fallback),
    [tr],
  );

  const applyContextWriteback = useCallback(
    async <T>(response: ApiResponse<T>) => reloadContextAfterWrite(response, onSyncContext),
    [onSyncContext],
  );

  // A task as the daemon has it now. A detail read is dropped while the board
  // is behind the task list, so the board catches up first. A reload started
  // meanwhile, like the one the context sync after a task write sets off, takes
  // over from this one and the read is dropped again; one more round then reads
  // against the board it leaves.
  const readTaskNow = useCallback(
    async (taskId: string) => {
      for (let round = 0; round < 2; round += 1) {
        await refreshTasks();
        const task = await loadTaskDetail(taskId);
        if (task) return task;
      }
      return null;
    },
    [loadTaskDetail, refreshTasks],
  );

  // A move or a restore from the board is fenced on the revision the board
  // showed: a task changed since is left as it is, and the board is read
  // again instead. What it reports stays on the board, as an editor opened
  // while it ran is about another task.
  const writeFromBoard = useCallback(
    async (task: Task, write: (groupId: string) => Promise<ApiResponse<unknown>>) => {
      if (!groupId) return;
      const visit = modalVisitRef.current;
      const isCurrent = () => modalVisitRef.current === visit;
      setSyncBusy(true);
      setBoardError("");
      try {
        const resp = await write(groupId);
        if (!resp.ok) {
          const error = resp.error;
          if (isCurrent()) {
            setBoardError(
              error?.code === "task_conflict"
                ? tr(
                    "context.taskMoveConflict",
                    "{{id}} has changed since the board showed it, so it was not moved. Check its latest state and try again.",
                    { id: task.id },
                  )
                : taskWriteError(
                    error,
                    tr("context.failedToApplyChanges", "Failed to apply changes"),
                  ),
            );
          }
          // What became of the task, whatever became of the write.
          if (isCurrent()) await refreshTasks();
          return;
        }
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        await refreshTasks();
      } finally {
        if (isCurrent()) setSyncBusy(false);
      }
    },
    [
      applyContextWriteback,
      groupId,
      modalVisitRef,
      refreshTasks,
      setBoardError,
      setSyncBusy,
      taskWriteError,
      tr,
    ],
  );

  const moveTaskToStatus = useCallback(
    async (task: Task, nextStatus: BoardStatus) => {
      if (taskStatus(task) === nextStatus) return;
      await writeFromBoard(task, (id) => moveCoordinationTask(id, task.id, nextStatus, task.rev));
    },
    [writeFromBoard],
  );

  // Back to where it was before it was archived, which a move cannot know.
  const restoreTask = useCallback(
    (task: Task) => writeFromBoard(task, (id) => restoreCoordinationTask(id, task.id, task.rev)),
    [writeFromBoard],
  );

  const handleSaveBrief = useCallback(async () => {
    if (!groupId) return;
    const visit = modalVisitRef.current;
    const isCurrent = () => modalVisitRef.current === visit;
    setSyncBusy(true);
    setSyncError("");
    try {
      const resp = await updateCoordinationBrief(groupId, {
        objective: briefDraft.objective,
        current_focus: briefDraft.currentFocus,
        constraints: parseLines(briefDraft.constraints),
        project_brief: briefDraft.projectBrief,
        project_brief_stale: briefDraft.projectBriefStale,
      });
      const nextResp = await applyContextWriteback(resp);
      if (!nextResp.ok) {
        if (isCurrent()) {
          setSyncError(
            nextResp.error?.message ||
              resp.error?.message ||
              tr("context.failedToApplyChanges", "Failed to apply changes"),
          );
        }
        return;
      }
      if (isCurrent()) setEditingBrief(false);
    } finally {
      if (isCurrent()) setSyncBusy(false);
    }
  }, [
    applyContextWriteback,
    briefDraft,
    groupId,
    modalVisitRef,
    setEditingBrief,
    setSyncBusy,
    setSyncError,
    tr,
  ]);

  const handleSaveTask = useCallback(async () => {
    if (!groupId || !taskDraft) return;
    const title = taskDraft.title.trim();
    if (!title) {
      setSyncError(tr("context.taskTitleRequired", "Task title is required."));
      return;
    }

    const visit = modalVisitRef.current;
    const session = editorSessionRef.current;
    if (savingTaskSession.current === session) return;
    const isCurrent = () => modalVisitRef.current === visit;
    // The board is read again for any drawer; the draft, its errors and the
    // drawer itself only while it is the one that saved.
    const inEditor = () => isCurrent() && editorSessionRef.current === session;

    // A new task is sent with a request id the daemon knows it by. A try that
    // fails keeps its id for the task as sent: when it was written after all,
    // as when the answer was lost, sending the same again finds that task
    // instead of making another.
    let create: {
      op: Record<string, unknown>;
      sent: string;
      requestId: string;
      /** An earlier try under this id may have been written. */
      mayExist: boolean;
    } | null = null;
    if (taskEditorMode === "create") {
      const op = {
        op: "task.create",
        title,
        outcome: taskDraft.outcome,
        status: taskDraft.status || "planned",
        assignee: taskDraft.assignee.trim() || null,
        priority: taskDraft.priority.trim() || null,
        parent_id: taskDraft.parentId.trim() || null,
        blocked_by: parseLineList(taskDraft.blockedBy),
        waiting_on: taskDraft.waitingOn,
        handoff_to: taskDraft.handoffTo.trim() || null,
        task_type: taskDraft.taskType,
        notes: taskDraft.notes,
        checklist: checklistToSave(taskDraft.checklist),
      };
      const sent = JSON.stringify(op);
      const last = lastCreateRef.current?.session === session ? lastCreateRef.current : null;
      // Changed since: the old id names what was sent then, so a new one is
      // used, which makes a second task if that try went through. That is
      // asked first.
      if (
        last?.mayExist &&
        last.sent !== sent &&
        typeof window !== "undefined" &&
        !window.confirm(
          tr(
            "context.createMayExist",
            "Your last try may have created this task already. Create it with your changes anyway? That may make a second task.",
          ),
        )
      ) {
        return;
      }
      const again = last?.sent === sent ? last : null;
      create = {
        op,
        sent,
        requestId: again?.requestId || newClientId(),
        mayExist: again?.mayExist ?? false,
      };
    }

    // The editor holds still while saving, so the draft is what gets saved.
    savingTaskSession.current = session;
    setSyncBusy(true);
    setSyncError("");
    try {
      if (create) {
        const { op, sent, requestId, mayExist } = create;
        const resp = await contextSync(groupId, [{ ...op, client_request_id: requestId }]);
        if (!resp.ok) {
          if (!inEditor()) return;
          const code = String(resp.error?.code || "");
          const lost = ANSWER_UNCONFIRMED.has(code);
          // Only a refusal before the write shows nothing was made, and only
          // by this try: one refused under the same id says nothing about an
          // earlier one.
          lastCreateRef.current = {
            session,
            sent,
            requestId,
            mayExist: mayExist || !REFUSED_BEFORE_WRITE.has(code),
          };
          setSyncError(
            lost
              ? tr(
                  "context.createUnconfirmed",
                  "Creating the task could not be confirmed, so it may already exist. Create it again as it is to finish without making a second one.",
                )
              : resp.error?.message ||
                  tr("context.failedToApplyChanges", "Failed to apply changes"),
          );
          return;
        }
        // It exists now, made by this try or by an earlier one sent the same.
        lastCreateRef.current = null;
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        await refreshTasks();
        if (!inEditor()) return;
        editorSessionRef.current += 1;
        setTaskEditorMode("none");
        setSelectedTaskId("");
        setTaskDraft(null);
        return;
      }

      if (!selectedTask) {
        setSyncError(
          tr("context.taskGoneSave", "This task no longer exists, so it cannot be saved."),
        );
        return;
      }
      const taskId = selectedTask.id;
      // The task as the daemon has it now, read once the board has caught up
      // with the write.
      const readBack = async () => {
        if (!isCurrent()) return null;
        const latest = await readTaskNow(taskId);
        return inEditor() ? latest : null;
      };
      // Only what the draft changed is sent, fenced on the revision the draft
      // was made from: a task changed since is not overwritten.
      const resp = await updateCoordinationTask(
        groupId,
        taskId,
        taskDraftPatch(taskDraft),
        taskDraft.base.rev,
      );
      if (!resp.ok) {
        if (!inEditor()) return;
        const code = String(resp.error?.code || "");
        if (code === "task_conflict") {
          setTaskStale("changed");
          void readTaskNow(taskId);
          return;
        }
        // Gone, by the daemon's own word: the editor shows so at once,
        // keeping the draft, even if the board cannot be read again.
        if (code === "task_not_found") {
          forgetTask(taskId);
          void refreshTasks();
          return;
        }
        if (REFUSED_BEFORE_WRITE.has(code)) {
          setSyncError(
            taskWriteError(
              resp.error,
              tr("context.failedToApplyChanges", "Failed to apply changes"),
            ),
          );
          return;
        }
        // Whether it was saved is not known; the task as it is now tells, if
        // it is read with its revision. Saving again is safe either way: it is
        // fenced on the same revision.
        const latest = await readBack();
        if (!inEditor()) return;
        const read = latest && isTaskRevision(latest.rev) ? latest : null;
        if (read && taskHoldsDraftSave(read, taskDraft)) {
          setTaskDraft(taskToDraft(read));
        } else if (read && read.rev === taskDraft.base.rev) {
          setSyncError(tr("context.taskNotSaved", "Your changes were not saved. Try again."));
        } else if (read) {
          setTaskStale("changed");
        } else {
          setSyncError(
            tr(
              "context.taskSaveUnconfirmed",
              "It could not be confirmed whether your changes were saved. Saving again will not apply them twice.",
            ),
          );
        }
        return;
      }
      // Saved. Reading the context again can fail without undoing that.
      await applyContextWriteback(resp);
      const saved = await readBack();
      if (!inEditor()) return;
      // Saved, but not read with its revision: the draft keeps what was saved,
      // and saving again waits for a reload, as the next save is fenced on it.
      if (saved && isTaskRevision(saved.rev)) setTaskDraft(taskToDraft(saved));
      else setTaskStale("unconfirmed");
    } finally {
      if (savingTaskSession.current === session) savingTaskSession.current = null;
      if (isCurrent()) setSyncBusy(false);
    }
  }, [
    applyContextWriteback,
    editorSessionRef,
    forgetTask,
    groupId,
    modalVisitRef,
    readTaskNow,
    refreshTasks,
    savingTaskSession,
    selectedTask,
    setSelectedTaskId,
    setSyncBusy,
    setSyncError,
    setTaskDraft,
    setTaskEditorMode,
    setTaskStale,
    taskDraft,
    taskEditorMode,
    taskWriteError,
    tr,
  ]);

  // A deletion removes the task's whole subtree, so it is fenced on what the
  // user confirmed: the task and its subtree as one read showed them.
  const handleDeleteTask = useCallback(
    async (task: Task) => {
      if (!groupId) return;
      const deleteInfo = deleteInfoById[task.id];
      if (!deleteInfo?.allowed) return;
      if (!confirmDiscardTaskChanges()) return;
      if (typeof window !== "undefined") {
        // The subtree's total counts the task itself; the user is told of the ones below it.
        const confirmed = window.confirm(
          deleteInfo.total > 1
            ? tr(
                "context.deleteTaskCascadeConfirm",
                'Delete task "{{title}}" and its {{count}} unexecuted tasks?',
                { title: taskTitle(task) || task.id, count: deleteInfo.total - 1 },
              )
            : tr("context.deleteTaskConfirm", 'Delete task "{{title}}" permanently?', {
                title: taskTitle(task) || task.id,
              }),
        );
        if (!confirmed) return;
      }

      const visit = modalVisitRef.current;
      const session = editorSessionRef.current;
      const isCurrent = () => modalVisitRef.current === visit;
      const inEditor = () => isCurrent() && editorSessionRef.current === session;
      setSyncBusy(true);
      setSyncError("");
      try {
        const resp = await deleteCoordinationTaskConfirmed(groupId, task.id, {
          rev: deleteInfo.rev,
          total: deleteInfo.total,
          tasksVersion: deleteInfo.tasksVersion,
        });
        if (!resp.ok) {
          const error = resp.error;
          if (!inEditor()) return;
          if (error?.code === "task_changed" || error?.code === "task_conflict") {
            setSyncError(
              tr(
                "context.taskDeleteChanged",
                "Something changed after you confirmed, so nothing was deleted. Check the task and confirm again.",
              ),
            );
            void readTaskNow(task.id);
          } else if (error?.code === "task_not_found") {
            // Already gone, by the daemon's own word: the editor shows so.
            forgetTask(task.id);
            void refreshTasks();
          } else {
            setSyncError(
              taskWriteError(error, tr("context.failedToDeleteTask", "Failed to delete task")),
            );
            // Unless refused outright, it may be gone: reading it shows which.
            if (!REFUSED_BEFORE_WRITE.has(String(error?.code || ""))) void readTaskNow(task.id);
          }
          return;
        }
        await applyContextWriteback(resp);
        if (!isCurrent()) return;
        if (inEditor()) {
          setFocusedTaskOnly(false);
          editorSessionRef.current += 1;
          setTaskEditorMode("none");
          setSelectedTaskId("");
          setTaskDraft(null);
        }
        forgetTask(task.id);
        await refreshTasks();
      } finally {
        if (isCurrent()) setSyncBusy(false);
      }
    },
    [
      applyContextWriteback,
      confirmDiscardTaskChanges,
      deleteInfoById,
      editorSessionRef,
      forgetTask,
      groupId,
      modalVisitRef,
      readTaskNow,
      refreshTasks,
      setFocusedTaskOnly,
      setSelectedTaskId,
      setSyncBusy,
      setSyncError,
      setTaskDraft,
      setTaskEditorMode,
      taskWriteError,
      tr,
    ],
  );

  // Drop the edits. An existing task loads its latest version, which is also
  // the way out of a draft that went stale.
  const handleResetTask = useCallback(async () => {
    if (!taskDraft) return;
    setSyncError("");
    if (taskEditorMode === "create") {
      setTaskDraft({ ...taskDraft.base.fields, base: taskDraft.base });
      return;
    }
    if (!selectedTaskId) return;
    const visit = modalVisitRef.current;
    const draft = taskDraft;
    const latest = await readTaskNow(selectedTaskId);
    // A later edit, selection or visit wins over this reload.
    if (modalVisitRef.current !== visit || taskDraftRef.current !== draft) return;
    // Only a task just read, with its revision, replaces the draft: what is
    // cached may be what went stale, and a deleted task shows as such.
    if (!latest || !isTaskRevision(latest.rev)) {
      setSyncError(
        tr(
          "context.taskReloadFailed",
          "The latest version could not be loaded, so your edits are kept. Try again.",
        ),
      );
      return;
    }
    setTaskStale("");
    setTaskDraft(taskToDraft(latest));
  }, [
    modalVisitRef,
    readTaskNow,
    selectedTaskId,
    setSyncError,
    setTaskDraft,
    setTaskStale,
    taskDraft,
    taskDraftRef,
    taskEditorMode,
    tr,
  ]);

  return {
    taskWriteError,
    applyContextWriteback,
    readTaskNow,
    moveTaskToStatus,
    restoreTask,
    handleSaveBrief,
    handleSaveTask,
    handleDeleteTask,
    handleResetTask,
  };
}
