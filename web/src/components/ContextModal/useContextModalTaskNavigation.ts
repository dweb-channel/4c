import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";
import {
  type DragEndEvent,
  type DragStartEvent,
  KeyboardSensor,
  PointerSensor,
  TouchSensor,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import { isTaskRevision } from "../../services/api";
import type { Task } from "../../types";
import {
  emptyTaskDraft,
  taskDraftChanged,
  taskHoldsDraftSave,
  taskMatchesDraftBase,
  taskStatus,
  taskToDraft,
  type BoardStatus,
  type ContextModalView,
  type TaskDraft,
  type TaskFilterValue,
  type TaskStale,
} from "./model";
import type { ContextModalTranslate, ModalVisit } from "./contextModalHelpers";

interface UseContextModalTaskNavigationParams {
  groupId: string;
  isOpen: boolean;
  initialTaskId?: string | null;
  onInitialTaskHandled?: () => void;
  board: Record<BoardStatus, Task[]>;
  taskMap: Map<string, Task>;
  selectedTaskId: string;
  selectedTask: Task | null;
  taskEditorMode: "none" | "create" | "edit";
  taskDraft: TaskDraft | null;
  taskStale: TaskStale;
  syncBusy: boolean;
  modalVisitRef: MutableRefObject<ModalVisit>;
  editorSessionRef: MutableRefObject<number>;
  savingTaskSession: MutableRefObject<number | null>;
  taskOpenSeqRef: MutableRefObject<number>;
  selectedTaskIdRef: MutableRefObject<string>;
  taskDraftRef: MutableRefObject<TaskDraft | null>;
  loadTaskDetail: (taskId: string) => Promise<Task | null>;
  moveTaskToStatus: (task: Task, nextStatus: BoardStatus) => Promise<void>;
  confirmDiscardTaskChanges: () => boolean;
  canSwitchTask: () => boolean;
  showTask: (task: Task) => void;
  selectTask: (task: Task) => void;
  setActiveView: Dispatch<SetStateAction<ContextModalView>>;
  setTaskFilter: Dispatch<SetStateAction<TaskFilterValue>>;
  setAssigneeFilter: Dispatch<SetStateAction<string>>;
  setTaskQuery: Dispatch<SetStateAction<string>>;
  setDragTaskId: Dispatch<SetStateAction<string>>;
  setArchivedExpanded: Dispatch<SetStateAction<boolean>>;
  setFocusedTaskOnly: Dispatch<SetStateAction<boolean>>;
  setTaskEditorMode: Dispatch<SetStateAction<"none" | "create" | "edit">>;
  setSelectedTaskId: Dispatch<SetStateAction<string>>;
  setTaskDraft: Dispatch<SetStateAction<TaskDraft | null>>;
  setTaskStale: Dispatch<SetStateAction<TaskStale>>;
  setSyncError: Dispatch<SetStateAction<string>>;
  setBoardError: Dispatch<SetStateAction<string>>;
  tr: ContextModalTranslate;
}

export function useContextModalTaskNavigation({
  groupId,
  isOpen,
  initialTaskId,
  onInitialTaskHandled,
  board,
  taskMap,
  selectedTaskId,
  selectedTask,
  taskEditorMode,
  taskDraft,
  taskStale,
  syncBusy,
  modalVisitRef,
  editorSessionRef,
  savingTaskSession,
  taskOpenSeqRef,
  selectedTaskIdRef,
  taskDraftRef,
  loadTaskDetail,
  moveTaskToStatus,
  confirmDiscardTaskChanges,
  canSwitchTask,
  showTask,
  selectTask,
  setActiveView,
  setTaskFilter,
  setAssigneeFilter,
  setTaskQuery,
  setDragTaskId,
  setArchivedExpanded,
  setFocusedTaskOnly,
  setTaskEditorMode,
  setSelectedTaskId,
  setTaskDraft,
  setTaskStale,
  setSyncError,
  setBoardError,
  tr,
}: UseContextModalTaskNavigationParams) {
  const failedInitialTask = useRef<string | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    if (selectedTask && taskStatus(selectedTask) === "archived") {
      setArchivedExpanded(true);
    }
  }, [isOpen, selectedTask, setArchivedExpanded]);

  useEffect(() => {
    if (!isOpen || !selectedTaskId) return;
    void loadTaskDetail(selectedTaskId);
  }, [isOpen, loadTaskDetail, selectedTaskId]);

  useEffect(() => {
    if (taskEditorMode !== "edit") return;
    if (!selectedTaskId) {
      setTaskEditorMode("none");
      if (taskDraft) setTaskDraft(null);
      return;
    }
    if (!selectedTask) {
      // A task deleted while open keeps its draft until the editor is closed.
      if (!taskDraft) {
        setSelectedTaskId("");
        setTaskEditorMode("none");
      }
      return;
    }
    if (!taskDraft) setTaskDraft(taskToDraft(selectedTask));
  }, [
    selectedTaskId,
    selectedTask,
    setSelectedTaskId,
    setTaskDraft,
    setTaskEditorMode,
    taskDraft,
    taskEditorMode,
  ]);

  // A draft without edits follows the task as it changes. One with edits
  // stays as it is, and saving it is refused until it is reloaded, unless the
  // task now holds exactly those edits, as after a save whose answer was lost:
  // then they are saved, and the draft is the task again.
  useEffect(() => {
    if (taskEditorMode !== "edit" || !taskDraft || !selectedTask || syncBusy) return;
    if (taskMatchesDraftBase(selectedTask, taskDraft)) return;
    // Only forward: a list read before the last save can arrive after it.
    if ((selectedTask.rev ?? 0) < (taskDraft.base.rev ?? 0)) return;
    if (taskDraftChanged(taskDraft)) {
      if (!isTaskRevision(selectedTask.rev) || !taskHoldsDraftSave(selectedTask, taskDraft)) return;
      setSyncError("");
    } else if (taskStale) {
      return;
    }
    setTaskStale("");
    setTaskDraft(taskToDraft(selectedTask));
  }, [
    selectedTask,
    setSyncError,
    setTaskDraft,
    setTaskStale,
    syncBusy,
    taskDraft,
    taskEditorMode,
    taskStale,
  ]);

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 8 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 180, tolerance: 6 } }),
    useSensor(KeyboardSensor),
  );

  const handleDragStart = useCallback(
    (event: DragStartEvent) => {
      const id = String(event.active.id || "");
      if (id.startsWith("task:")) setDragTaskId(id.slice(5));
    },
    [setDragTaskId],
  );

  const handleDragEnd = useCallback(
    (event: DragEndEvent) => {
      setDragTaskId("");
      const activeId = String(event.active.id || "");
      if (!activeId.startsWith("task:")) return;
      const boardTasks = Object.values(board).flat();
      const task = boardTasks.find((candidate) => candidate.id === activeId.slice(5));
      if (!task || !event.over) return;
      const overId = String(event.over.id || "");
      let nextStatus: BoardStatus | null = null;
      if (overId.startsWith("column:")) {
        nextStatus = overId.slice(7) as BoardStatus;
      } else if (overId.startsWith("task:")) {
        const overTask = boardTasks.find((candidate) => candidate.id === overId.slice(5));
        if (overTask) nextStatus = taskStatus(overTask) as BoardStatus;
      }
      if (nextStatus && nextStatus !== taskStatus(task)) {
        void moveTaskToStatus(task, nextStatus);
      }
    },
    [board, moveTaskToStatus, setDragTaskId],
  );

  // Read fresh full details before drafting, since cached subtasks may have changed elsewhere.
  // Unsaved edits are confirmed at click time; only the newest click applies, and a later edit,
  // selection or modal visit cancels a pending one instead of being overwritten by it.
  const openSubtask = useCallback(
    (taskId: string) => {
      const request = ++taskOpenSeqRef.current;
      if (!canSwitchTask()) return;
      const visit = modalVisitRef.current;
      const parentId = selectedTaskIdRef.current;
      const draft = taskDraftRef.current;
      void loadTaskDetail(taskId).then((task) => {
        if (
          task &&
          taskOpenSeqRef.current === request &&
          modalVisitRef.current === visit &&
          savingTaskSession.current !== editorSessionRef.current &&
          selectedTaskIdRef.current === parentId &&
          taskDraftRef.current === draft
        ) {
          showTask(task);
        }
      });
    },
    [
      canSwitchTask,
      editorSessionRef,
      loadTaskDetail,
      modalVisitRef,
      savingTaskSession,
      selectedTaskIdRef,
      showTask,
      taskDraftRef,
      taskOpenSeqRef,
    ],
  );

  useEffect(() => {
    if (!isOpen || !initialTaskId?.trim()) {
      failedInitialTask.current = null;
      if (!isOpen) setFocusedTaskOnly(false);
      return;
    }
    if (savingTaskSession.current === editorSessionRef.current) return;
    const targetTaskId = initialTaskId.trim();
    const targetKey = JSON.stringify([groupId, targetTaskId]);
    if (failedInitialTask.current === targetKey) return;
    failedInitialTask.current = null;
    if (selectedTaskId === targetTaskId && taskEditorMode === "edit") return;
    setFocusedTaskOnly(true);
    setTaskFilter("all");
    setAssigneeFilter("__all__");
    setTaskQuery("");
    let cancelled = false;
    void (async () => {
      const task =
        taskMap.get(targetTaskId) ?? (await loadTaskDetail(targetTaskId).catch(() => null));
      if (cancelled || savingTaskSession.current === editorSessionRef.current) return;
      if (!task) {
        failedInitialTask.current = targetKey;
        setFocusedTaskOnly(false);
        setBoardError(
          tr("context.taskNotLoaded", "{{id}} could not be loaded. Try again.", {
            id: targetTaskId,
          }),
        );
        onInitialTaskHandled?.();
        return;
      }
      if (taskStatus(task) === "archived") setArchivedExpanded(true);
      selectTask(task);
      onInitialTaskHandled?.();
    })();
    return () => {
      cancelled = true;
    };
  }, [
    editorSessionRef,
    groupId,
    initialTaskId,
    isOpen,
    loadTaskDetail,
    onInitialTaskHandled,
    savingTaskSession,
    selectTask,
    selectedTaskId,
    setArchivedExpanded,
    setAssigneeFilter,
    setBoardError,
    setFocusedTaskOnly,
    setTaskFilter,
    setTaskQuery,
    syncBusy,
    taskEditorMode,
    taskMap,
    tr,
  ]);

  const closeTaskEditor = useCallback(() => {
    if (!confirmDiscardTaskChanges()) return;
    editorSessionRef.current += 1;
    setTaskStale("");
    setTaskEditorMode("none");
    setSelectedTaskId("");
    setTaskDraft(null);
    setSyncError("");
  }, [
    confirmDiscardTaskChanges,
    editorSessionRef,
    setSelectedTaskId,
    setSyncError,
    setTaskDraft,
    setTaskEditorMode,
    setTaskStale,
  ]);

  const handleOpenCreate = useCallback(
    (status: BoardStatus = "planned", parentId = "") => {
      if (!canSwitchTask()) return;
      editorSessionRef.current += 1;
      setTaskStale("");
      setTaskEditorMode("create");
      setSelectedTaskId("");
      setTaskDraft(emptyTaskDraft(status, parentId));
      setSyncError("");
      setBoardError("");
      setActiveView("tasks");
    },
    [
      canSwitchTask,
      editorSessionRef,
      setActiveView,
      setBoardError,
      setSelectedTaskId,
      setSyncError,
      setTaskDraft,
      setTaskEditorMode,
      setTaskStale,
    ],
  );

  return {
    sensors,
    handleDragStart,
    handleDragEnd,
    openSubtask,
    closeTaskEditor,
    handleOpenCreate,
  };
}
