import type { Dispatch, RefObject, SetStateAction } from "react";
import { openTaskConversation } from "../../features/taskView/taskViewStore";
import { useModalStore } from "../../stores";
import type { Task } from "../../types";
import type { TaskTypeDefinition, TaskWorkflowCoverage } from "../../utils/taskWorkflow";
import { TrackerRefreshButton } from "./coordination/TrackerIssues";
import { TaskEditorPanel, type TaskBacklogLink } from "./coordination/TaskEditorPanel";
import type { BoardStatus, TaskDeleteInfo, TaskDraft, TaskStale } from "./model";
import type { ContextModalUi } from "./ui";
import type { ContextModalTranslate } from "./contextModalHelpers";

interface ContextModalTaskEditorProps {
  editorSessionKey: number;
  singlePane: boolean;
  groupId: string;
  webReadOnly: boolean;
  focusedTaskOnly: boolean;
  tr: ContextModalTranslate;
  ui: ContextModalUi;
  taskEditorMode: "none" | "create" | "edit";
  taskDraft: TaskDraft | null;
  hasTaskUnsaved: boolean;
  syncBusy: boolean;
  error: string;
  taskGone: boolean;
  taskStale: TaskStale;
  selectedTask: Task | null;
  subtasks: Task[];
  assigneeChoices: string[];
  parentChoices: Task[];
  selectedTaskDeleteInfo: TaskDeleteInfo;
  selectedTaskDeleteHint: string;
  taskWorkflowCoverage: TaskWorkflowCoverage;
  selectedTaskType: TaskTypeDefinition;
  titleRef: RefObject<HTMLTextAreaElement | null>;
  setTaskDraft: Dispatch<SetStateAction<TaskDraft | null>>;
  backlogLink: TaskBacklogLink | null;
  onResetTask: () => Promise<void>;
  onCloseModal: () => void;
  onCloseEditor: () => void;
  onOpenBoard: () => void;
  onDeleteTask: (task: Task) => void;
  onSaveTask: () => void;
  onOpenTask: (taskId: string) => void;
  onAddSubtask: (status: BoardStatus, parentId: string) => void;
}

export function ContextModalTaskEditor({
  editorSessionKey,
  singlePane,
  groupId,
  webReadOnly,
  focusedTaskOnly,
  tr,
  ui,
  taskEditorMode,
  taskDraft,
  hasTaskUnsaved,
  syncBusy,
  error,
  taskGone,
  taskStale,
  selectedTask,
  subtasks,
  assigneeChoices,
  parentChoices,
  selectedTaskDeleteInfo,
  selectedTaskDeleteHint,
  taskWorkflowCoverage,
  selectedTaskType,
  titleRef,
  setTaskDraft,
  backlogLink,
  onResetTask,
  onCloseModal,
  onCloseEditor,
  onOpenBoard,
  onDeleteTask,
  onSaveTask,
  onOpenTask,
  onAddSubtask,
}: ContextModalTaskEditorProps) {
  return (
    <TaskEditorPanel
      key={editorSessionKey}
      closeLabel={singlePane ? tr("context.backToTasks", "Back to tasks") : undefined}
      tr={tr}
      ui={ui}
      taskEditorMode={taskEditorMode}
      taskDraft={taskDraft}
      hasTaskUnsaved={hasTaskUnsaved}
      syncBusy={syncBusy}
      error={error}
      taskGone={taskGone}
      taskStale={taskStale}
      selectedTask={selectedTask}
      subtasks={subtasks}
      assigneeChoices={assigneeChoices}
      parentChoices={parentChoices}
      selectedTaskDeleteInfo={selectedTaskDeleteInfo}
      selectedTaskDeleteHint={selectedTaskDeleteHint}
      taskWorkflowCoverage={taskWorkflowCoverage}
      taskTypeId={taskDraft?.taskType || "standard"}
      selectedTaskType={selectedTaskType}
      titleRef={titleRef}
      setTaskDraft={setTaskDraft}
      onTaskTypeChange={(nextTaskTypeId) =>
        setTaskDraft((prev) => (prev ? { ...prev, taskType: nextTaskTypeId } : prev))
      }
      onResetTask={() => void onResetTask()}
      onClose={focusedTaskOnly ? onCloseModal : onCloseEditor}
      onOpenBoard={focusedTaskOnly ? onOpenBoard : undefined}
      onViewConversation={
        !webReadOnly && selectedTask && taskEditorMode !== "create"
          ? () => {
              // The guarded close asks about unsaved edits; the view opens only once it closed.
              const taskId = selectedTask.id;
              const title = String(selectedTask.title || "");
              onCloseModal();
              if (!useModalStore.getState().modals.context)
                openTaskConversation(
                  groupId,
                  taskId,
                  title,
                  selectedTask.assignee_inherited ? undefined : selectedTask.assignee,
                );
            }
          : undefined
      }
      onDeleteSelectedTask={() => {
        if (selectedTask) onDeleteTask(selectedTask);
      }}
      onSaveTask={onSaveTask}
      onOpenTask={onOpenTask}
      onAddSubtask={() => {
        if (selectedTask) onAddSubtask("planned", selectedTask.id);
      }}
      backlogLink={backlogLink}
      trackerActions={
        !webReadOnly && selectedTask?.source?.kind === "tracker" && taskEditorMode === "edit" ? (
          <TrackerRefreshButton
            key={groupId + selectedTask.id}
            groupId={groupId}
            task={selectedTask}
            tr={tr}
            ui={ui}
            disabled={syncBusy || hasTaskUnsaved}
            onChanged={onResetTask}
          />
        ) : null
      }
    />
  );
}
