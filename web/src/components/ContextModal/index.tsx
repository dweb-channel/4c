import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useGroupStore, useUIStore } from "../../stores";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { BacklogPanel } from "./backlog/BacklogPanel";
import { useTaskBoardData } from "../../features/contextModal/useTaskBoardData";
import type { GroupContext, Task } from "../../types";
import { evaluateTaskWorkflow, getTaskTypeDefinition } from "../../utils/taskWorkflow";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { setWorkspaceDirty } from "../../stores/workspaceNavigation";
import { ModalFrame } from "../modals/ModalFrame";
import { AgentsView } from "./agents/AgentsView";
import { AgentsMdPanel } from "./coordination/AgentsMdPanel";
import { WorkingSummaryPanel } from "./coordination/WorkingSummaryPanel";
import { TaskBoard } from "./coordination/TaskBoard";
import { TaskDetailLayout } from "./coordination/TaskDetailLayout";
import { CapabilitiesTab } from "../modals/settings/CapabilitiesTab";
import { AgentsMdExpandedDialog } from "./AgentsMdExpandedDialog";
import {
  ContextModalNavigation,
  ContextModalTasksViewSwitch,
  ContextModalTitle,
} from "./ContextModalHeader";
import { ContextModalTaskEditor } from "./ContextModalTaskEditor";
import {
  buildContextModalViews,
  confirmCloseContextModal,
  deriveAssigneeChoices,
  deriveBoardVisibility,
  deriveSelectedTaskDeleteHint,
  deriveSelectedTaskDeleteInfo,
} from "./contextModalHelpers";
import { useContextModalAgentsMd } from "./useContextModalAgentsMd";
import { useContextModalBacklog } from "./useContextModalBacklog";
import { useContextModalTaskActions } from "./useContextModalTaskActions";
import { useContextModalTaskNavigation } from "./useContextModalTaskNavigation";
import {
  briefDraftMatches,
  briefToDraft,
  directSubtasks,
  isVisibleContextAgent,
  subtaskProgressByParent,
  taskDraftChanged,
  taskMatchesDraftBase,
  taskStatus,
  taskToDraft,
  type BriefDraft,
  type ContextModalView,
  type TaskDraft,
  type TaskFilterValue,
  type TaskStale,
} from "./model";
import { createContextModalUi } from "./ui";

interface ContextModalProps {
  isOpen: boolean;
  onClose: () => void;
  groupId: string;
  groupTitle?: string;
  context: GroupContext | null;
  initialTaskId?: string | null;
  onInitialTaskHandled?: () => void;
  onOpenContext: () => Promise<void>;
  onSyncContext: () => Promise<void>;
  isDark: boolean;
}

export function ContextModal({
  isOpen,
  onClose,
  groupId,
  groupTitle,
  context,
  initialTaskId,
  onInitialTaskHandled,
  onOpenContext,
  onSyncContext,
  isDark,
}: ContextModalProps) {
  const { t } = useTranslation("modals");
  const tr = useCallback(
    (key: string, fallback: string, vars?: Record<string, unknown>) =>
      String(t(key as never, { defaultValue: fallback, ...(vars || {}) } as never)),
    [t],
  );
  const ui = useMemo(() => createContextModalUi(isDark), [isDark]);

  const [activeView, setActiveView] = useState<ContextModalView>("tasks");
  const navigationId = useId();
  const navigationRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const [taskFilter, setTaskFilter] = useState<TaskFilterValue>("all");
  const [assigneeFilter, setAssigneeFilter] = useState<string>("__all__");
  const [taskQuery, setTaskQuery] = useState("");
  const [dragTaskId, setDragTaskId] = useState("");
  const [archivedExpanded, setArchivedExpanded] = useState(false);
  const [editingBrief, setEditingBrief] = useState(false);
  const [briefDraft, setBriefDraft] = useState<BriefDraft>(briefToDraft(null));
  const [taskEditorMode, setTaskEditorMode] = useState<"none" | "create" | "edit">("none");
  const [focusedTaskOnly, setFocusedTaskOnly] = useState(() =>
    Boolean(isOpen && initialTaskId?.trim()),
  );
  const [selectedTaskId, setSelectedTaskId] = useState("");
  const selectedTaskIdRef = useRef(selectedTaskId);
  selectedTaskIdRef.current = selectedTaskId;
  const [taskDraft, setTaskDraft] = useState<TaskDraft | null>(null);
  const taskDraftRef = useRef(taskDraft);
  taskDraftRef.current = taskDraft;
  const taskOpenSeqRef = useRef(0);
  // A save or delete answers only the editing session that made it.
  const editorSessionRef = useRef(0);
  const savingTaskSession = useRef<number | null>(null);
  // A save or delete was refused because the task changed, or a saved task
  // could not be read back: the draft no longer matches what is stored.
  const [taskStale, setTaskStale] = useState<TaskStale>("");
  const taskTitleRef = useRef<HTMLTextAreaElement>(null);
  const [syncBusy, setSyncBusy] = useState(false);
  const [syncError, setSyncError] = useState("");
  const [boardError, setBoardError] = useState("");
  const lastOpenedGroupRef = useRef("");
  const modalVisitRef = useRef({ groupId, isOpen });

  // The backlog belongs to the project folder the Group shows. The read-only public page has
  // none: the daemon refuses it there, so nothing offers it.
  const webReadOnly = useUIStore((state) => state.webReadOnly);
  // The store keeps the selected Group's members beside its document.
  const groupActors = useGroupStore((state) => state.actors);

  const {
    columns: taskColumnPages,
    board,
    taskIndex,
    taskMap,
    tasksSummary,
    facets: taskFacets,
    error: taskLoadError,
    loading: taskLoading,
    matchingCount: taskMatchingCount,
    searchQuery: taskSearchQuery,
    deleteInfoById,
    refresh: refreshTasks,
    loadMore: loadMoreTasks,
    loadTaskDetail,
    forgetTask,
  } = useTaskBoardData({
    groupId,
    isOpen,
    query: taskQuery,
    assignee: assigneeFilter,
    filter: taskFilter,
    includeArchived: archivedExpanded,
    contextTasksVersion: context?.tasks_version,
    selectedTaskId,
  });

  const agentsMdState = useContextModalAgentsMd({ groupId, isOpen, activeView, modalVisitRef, tr });

  const brief = context?.coordination?.brief || null;
  const agents = useMemo(
    () =>
      Array.isArray(context?.agent_states)
        ? context.agent_states.filter((agent) => isVisibleContextAgent(agent))
        : [],
    [context],
  );
  const selectedTask = selectedTaskId ? taskMap.get(selectedTaskId) || null : null;
  const taskWorkflowCoverage = useMemo(() => evaluateTaskWorkflow(taskDraft ?? {}), [taskDraft]);
  const selectedTaskType = useMemo(
    () => getTaskTypeDefinition(taskDraft?.taskType || "standard"),
    [taskDraft?.taskType],
  );
  const attentionCounts = useMemo(
    () => ({
      blocked: taskFacets.blocked,
      waitingUser: taskFacets.waitingUser,
      pendingHandoffs: taskFacets.pendingHandoffs,
    }),
    [taskFacets],
  );
  const assigneeOptions = taskFacets.assignees;
  const unassignedCount = taskFacets.unassigned;
  const activeTaskOptions = useMemo(
    () => taskIndex.filter((task) => taskStatus(task) !== "archived"),
    [taskIndex],
  );
  // The index covers every live task regardless of board paging and filters.
  const subtaskProgress = useMemo(() => subtaskProgressByParent(taskIndex), [taskIndex]);
  const selectedSubtasks = useMemo(
    () => directSubtasks(selectedTaskId, taskIndex),
    [selectedTaskId, taskIndex],
  );
  const hasBriefUnsaved = useMemo(
    () => editingBrief && !briefDraftMatches(brief, briefDraft),
    [brief, briefDraft, editingBrief],
  );
  const hasSteeringUnsaved = hasBriefUnsaved || agentsMdState.hasAgentsMdUnsaved;
  const hasTaskUnsaved = taskEditorMode !== "none" && taskDraftChanged(taskDraft);
  // Deleted while it was open: the draft stays, so nothing typed is lost.
  const taskGone = taskEditorMode === "edit" && !!taskDraft && !!selectedTaskId && !selectedTask;
  const taskChangedElsewhere =
    taskEditorMode === "edit" &&
    !!taskDraft &&
    !!selectedTask &&
    !taskMatchesDraftBase(selectedTask, taskDraft);
  const selectedTaskDeleteInfo = useMemo(
    () => deriveSelectedTaskDeleteInfo(selectedTask, deleteInfoById),
    [deleteInfoById, selectedTask],
  );
  const selectedTaskDeleteHint = useMemo(
    () => deriveSelectedTaskDeleteHint(selectedTask, selectedTaskDeleteInfo, tr),
    [selectedTask, selectedTaskDeleteInfo, tr],
  );
  const taskEditorVisible = taskEditorMode !== "none" && !!taskDraft;

  const confirmDiscardTaskChanges = useCallback(() => {
    if (!hasTaskUnsaved || typeof window === "undefined") return true;
    return window.confirm(
      tr("context.unsavedTaskConfirm", "You have unsaved task edits. Discard them and continue?"),
    );
  }, [hasTaskUnsaved, tr]);

  const canSwitchTask = useCallback(
    () => savingTaskSession.current !== editorSessionRef.current && confirmDiscardTaskChanges(),
    [confirmDiscardTaskChanges],
  );

  const showTask = useCallback((task: Task) => {
    editorSessionRef.current += 1;
    setTaskStale("");
    setSelectedTaskId(task.id);
    setTaskDraft(taskToDraft(task));
    setTaskEditorMode("edit");
    setSyncError("");
    setBoardError("");
    setActiveView("tasks");
  }, []);

  const selectTask = useCallback(
    (task: Task) => {
      if (selectedTaskId === task.id && taskEditorMode === "edit") return;
      if (!canSwitchTask()) return;
      showTask(task);
    },
    [canSwitchTask, selectedTaskId, showTask, taskEditorMode],
  );

  const taskActions = useContextModalTaskActions({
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
  });

  const enterBacklogView = useCallback(() => {
    editorSessionRef.current += 1;
    setFocusedTaskOnly(false);
    setTaskStale("");
    setTaskEditorMode("none");
    setSelectedTaskId("");
    setTaskDraft(null);
    setSyncError("");
    setActiveView("tasks");
  }, []);

  const expandArchived = useCallback(() => setArchivedExpanded(true), []);

  const backlogState = useContextModalBacklog({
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
    readTaskNow: taskActions.readTaskNow,
    refreshTasks,
    applyContextWriteback: taskActions.applyContextWriteback,
    taskWriteError: taskActions.taskWriteError,
    confirmDiscardTaskChanges,
    onEnterBacklogView: enterBacklogView,
    onSelectTask: selectTask,
    onBoardError: setBoardError,
    onExpandArchived: expandArchived,
    tr,
  });

  const assigneeChoices = useMemo(
    () => deriveAssigneeChoices(backlogState.groupDocLoaded, groupActors, assigneeOptions),
    [assigneeOptions, backlogState.groupDocLoaded, groupActors],
  );

  const { bumpAgentsMdReadSeq, resetAgentsMdState } = agentsMdState;
  const { resetBacklogState } = backlogState;

  useEffect(() => {
    modalVisitRef.current = { groupId, isOpen };
    bumpAgentsMdReadSeq();
    if (!isOpen || !groupId) return;

    setActiveView("tasks");
    setTaskFilter("all");
    setAssigneeFilter("__all__");
    setTaskQuery("");
    setArchivedExpanded(false);
    setDragTaskId("");
    setTaskStale("");
    editorSessionRef.current += 1;
    setTaskEditorMode("none");
    setSelectedTaskId("");
    setTaskDraft(null);
    setSyncBusy(false);
    setSyncError("");
    setBoardError("");
    setEditingBrief(false);
    resetAgentsMdState();
    resetBacklogState(groupId);
    return () => {
      modalVisitRef.current = { groupId, isOpen };
      bumpAgentsMdReadSeq();
    };
  }, [bumpAgentsMdReadSeq, groupId, isOpen, resetAgentsMdState, resetBacklogState]);

  useEffect(() => {
    if (!isOpen || !groupId) {
      lastOpenedGroupRef.current = "";
      return;
    }
    if (lastOpenedGroupRef.current === groupId) return;
    lastOpenedGroupRef.current = groupId;
    void onOpenContext();
  }, [groupId, isOpen, onOpenContext]);

  useEffect(() => {
    if (isOpen) {
      if (contentRef.current) contentRef.current.scrollTop = 0;
      navigationRef.current
        ?.querySelector('[aria-selected="true"]')
        ?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }
  }, [activeView, isOpen]);

  // Registered after the open/group reset effect so initialTaskId selection is never cleared.
  const taskNav = useContextModalTaskNavigation({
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
    moveTaskToStatus: taskActions.moveTaskToStatus,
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
  });

  const filteredBoard = board;
  const { hiddenArchivedMatches, hasVisibleTasks, hasArchivedTasks } = useMemo(
    () =>
      deriveBoardVisibility({
        board: filteredBoard,
        taskColumnPages,
        tasksSummary,
        taskFilter,
        assigneeFilter,
        taskQuery,
        archivedExpanded,
        taskLoading,
      }),
    [
      archivedExpanded,
      assigneeFilter,
      filteredBoard,
      taskColumnPages,
      taskFilter,
      taskLoading,
      taskQuery,
      tasksSummary,
    ],
  );

  const { agentsMdBusy, editingAgentsMd, loadAgentsMd } = agentsMdState;
  const handleSwitchActiveView = useCallback(
    (next: ContextModalView) => {
      if (next !== "tasks") {
        if (!confirmDiscardTaskChanges()) return;
        editorSessionRef.current += 1;
        setTaskStale("");
        setTaskEditorMode("none");
        setSelectedTaskId("");
        setTaskDraft(null);
      }
      setActiveView(next);
      if (next === "instructions" && !agentsMdBusy && !editingAgentsMd) void loadAgentsMd();
    },
    [agentsMdBusy, confirmDiscardTaskChanges, editingAgentsMd, loadAgentsMd],
  );

  const { hasBacklogUnsaved } = backlogState;
  const handleModalClose = useCallback(() => {
    if (!confirmCloseContextModal({ tr, hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved })) {
      return;
    }
    onClose();
  }, [hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved, onClose, tr]);

  const { closeTaskEditor } = taskNav;
  // Escape during a keyboard drag cancels the drag alone. The board's drag
  // handling hears it after this modal does, whatever the modal does with it.
  const handleModalEscape = useCallback(() => {
    if (dragTaskId) return;
    if (!focusedTaskOnly && taskEditorVisible && activeView === "tasks") closeTaskEditor();
    else handleModalClose();
  }, [
    activeView,
    closeTaskEditor,
    dragTaskId,
    focusedTaskOnly,
    handleModalClose,
    taskEditorVisible,
  ]);
  const { modalRef } = useModalA11y(isOpen, handleModalEscape);
  useChatObscuringView(isOpen);

  // Navigation that replaces this Group's context, such as opening a
  // notification for another Group, asks before unsaved edits are dropped.
  const dirtyOwner = useRef(Symbol("project context"));
  useEffect(() => {
    setWorkspaceDirty(
      dirtyOwner.current,
      isOpen && (hasTaskUnsaved || hasSteeringUnsaved || hasBacklogUnsaved),
    );
  }, [hasBacklogUnsaved, hasSteeringUnsaved, hasTaskUnsaved, isOpen]);
  useEffect(() => {
    const owner = dirtyOwner.current;
    return () => setWorkspaceDirty(owner, false);
  }, []);

  const startBriefEdit = useCallback(() => {
    if (!editingBrief) setBriefDraft(briefToDraft(brief));
    setEditingBrief(true);
  }, [brief, editingBrief]);

  const cancelBriefEdit = useCallback(() => {
    setEditingBrief(false);
    setBriefDraft(briefToDraft(brief));
  }, [brief]);

  if (!isOpen) return null;

  const effectiveTaskStale: TaskStale =
    taskStale || (!syncBusy && hasTaskUnsaved && taskChangedElsewhere ? "changed" : "");

  const agentsMdSharedProps = {
    isDark,
    tr,
    ui,
    agentsMdBusy: agentsMdState.agentsMdBusy,
    agentsMdError: agentsMdState.agentsMdError,
    agentsMdNoScope: agentsMdState.agentsMdNoScope,
    notifyError: agentsMdState.notifyError,
    agentsMdNotice: agentsMdState.agentsMdNotice,
    agentsMdPathLabel: agentsMdState.agentsMdPathLabel,
    editingAgentsMd: agentsMdState.editingAgentsMd,
    agentsMd: agentsMdState.agentsMd,
    agentsMdText: agentsMdState.agentsMdText,
    notifyAgents: agentsMdState.notifyAgents,
    onCancelEdit: agentsMdState.cancelEditAgentsMd,
    onEditAgentsMd: () => void agentsMdState.handleEditAgentsMd(),
    onAgentsMdTextChange: agentsMdState.setAgentsMdText,
    onNotifyAgentsChange: agentsMdState.setNotifyAgents,
    onSaveAgentsMd: () => void agentsMdState.handleSaveAgentsMd(),
  };

  const renderTaskEditor = (singlePane: boolean) => (
    <ContextModalTaskEditor
      editorSessionKey={editorSessionRef.current}
      singlePane={singlePane}
      groupId={groupId}
      webReadOnly={webReadOnly}
      focusedTaskOnly={focusedTaskOnly}
      tr={tr}
      ui={ui}
      taskEditorMode={taskEditorMode}
      taskDraft={taskDraft}
      hasTaskUnsaved={hasTaskUnsaved}
      syncBusy={syncBusy}
      error={syncError}
      taskGone={taskGone}
      taskStale={effectiveTaskStale}
      selectedTask={selectedTask}
      subtasks={selectedSubtasks}
      assigneeChoices={assigneeChoices}
      parentChoices={activeTaskOptions}
      selectedTaskDeleteInfo={selectedTaskDeleteInfo}
      selectedTaskDeleteHint={selectedTaskDeleteHint}
      taskWorkflowCoverage={taskWorkflowCoverage}
      selectedTaskType={selectedTaskType}
      titleRef={taskTitleRef}
      setTaskDraft={setTaskDraft}
      backlogLink={backlogState.selectedTaskBacklogLink}
      onResetTask={taskActions.handleResetTask}
      onCloseModal={handleModalClose}
      onCloseEditor={closeTaskEditor}
      onOpenBoard={() => setFocusedTaskOnly(false)}
      onDeleteTask={(task) => void taskActions.handleDeleteTask(task)}
      onSaveTask={() => void taskActions.handleSaveTask()}
      onOpenTask={taskNav.openSubtask}
      onAddSubtask={taskNav.handleOpenCreate}
    />
  );

  const views = buildContextModalViews(tr);
  const navigation = (
    <ContextModalNavigation
      navigationRef={navigationRef}
      navigationId={navigationId}
      activeView={activeView}
      views={views}
      onSelectView={handleSwitchActiveView}
      tr={tr}
    />
  );
  const tasksViewSwitch = webReadOnly ? null : (
    <ContextModalTasksViewSwitch
      tasksView={backlogState.tasksView}
      onChooseTasksView={backlogState.chooseTasksView}
      tr={tr}
    />
  );

  return (
    <>
      <ModalFrame
        isDark={isDark}
        onClose={handleModalClose}
        titleId="context-modal-title"
        title={
          <ContextModalTitle
            focusedTaskOnly={focusedTaskOnly}
            groupId={groupId}
            groupTitle={groupTitle}
            tr={tr}
          />
        }
        headerNav={focusedTaskOnly ? undefined : navigation}
        closeAriaLabel={tr("context.closeAria", "Close context modal")}
        panelClassName={
          focusedTaskOnly
            ? "h-full w-full overflow-hidden rounded-none sm:h-[86vh] sm:max-w-2xl"
            : "h-full w-full overflow-hidden rounded-none sm:h-[94vh] sm:max-w-[96vw]"
        }
        headerClassName={
          focusedTaskOnly
            ? "!gap-x-4 !gap-y-1 !px-4 !py-3 sm:!px-5"
            : "!gap-x-4 !gap-y-1 !px-4 !pt-2.5 !pb-0 sm:!px-5 md:!py-0 md:min-h-[3.25rem]"
        }
        modalRef={modalRef}
      >
        {focusedTaskOnly ? (
          <div data-task-focused-modal="" className="flex min-h-0 flex-1 flex-col overflow-hidden">
            {taskEditorVisible ? (
              renderTaskEditor(true)
            ) : (
              <div className="flex flex-1 items-center justify-center p-6 text-sm text-[var(--color-text-tertiary)]">
                {tr("context.loading", "Loading…")}
              </div>
            )}
          </div>
        ) : (
          <TaskDetailLayout
            scrollRef={contentRef}
            isDark={isDark}
            detailLabel={
              taskEditorMode === "create"
                ? tr("context.newTask", "New task")
                : tr("context.taskDetails", "Task editor")
            }
            resizeLabel={tr("context.resizeTaskDetail", "Resize task details")}
            renderDetail={
              taskEditorVisible && activeView === "tasks" ? renderTaskEditor : undefined
            }
          >
            <div className="flex min-h-full flex-col gap-3 p-3.5 sm:p-4">
              {[boardError, taskEditorVisible ? "" : syncError].map((message, index) =>
                message ? (
                  <SettingsNotice key={index} tone="error" className="break-words">
                    {message}
                  </SettingsNotice>
                ) : null,
              )}

              {views.map(({ value }) => (
                <div
                  key={value}
                  role="tabpanel"
                  id={`${navigationId}-panel-${value}`}
                  aria-labelledby={`${navigationId}-tab-${value}`}
                  hidden={activeView !== value}
                  tabIndex={0}
                  className="min-w-0 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                >
                  {activeView === value &&
                    (value === "tasks" ? (
                      backlogState.showingBacklog ? (
                        <BacklogPanel
                          // What it says and asks belongs to one Group's folder.
                          key={`${groupId}\n${backlogState.backlogScopeKey}\n${backlogState.backlogScopeUrl}`}
                          leading={tasksViewSwitch}
                          backlog={backlogState.backlog}
                          scopeState={backlogState.backlogScopeState}
                          form={backlogState.backlogForm}
                          setForm={backlogState.updateBacklogForm}
                          intent={backlogState.backlogIntent}
                          onIntentDone={backlogState.clearBacklogIntent}
                          isDark={isDark}
                          tr={tr}
                          ui={ui}
                          onOpenTask={(taskId) => void backlogState.openTaskById(taskId)}
                          onTaskPromoted={backlogState.showPromotedTask}
                          onLinkSource={backlogState.linkTaskSource}
                          onArchiveTask={backlogState.archiveTaskFromBacklog}
                        />
                      ) : (
                        <div className="space-y-3">
                          <WorkingSummaryPanel
                            leading={tasksViewSwitch}
                            tr={tr}
                            ui={ui}
                            brief={brief}
                            tasksSummary={tasksSummary}
                            attentionCounts={attentionCounts}
                            unassignedCount={unassignedCount}
                            editingBrief={editingBrief}
                            briefDraft={briefDraft}
                            syncBusy={syncBusy}
                            onStartBriefEdit={startBriefEdit}
                            onCancelBriefEdit={cancelBriefEdit}
                            onSaveBrief={() => void taskActions.handleSaveBrief()}
                            onBriefDraftChange={(updater) => setBriefDraft((prev) => updater(prev))}
                          />

                          <TaskBoard
                            trackerGroupId={webReadOnly ? undefined : groupId}
                            tr={tr}
                            ui={ui}
                            syncBusy={syncBusy}
                            taskQuery={taskQuery}
                            assigneeFilter={assigneeFilter}
                            assigneeOptions={assigneeOptions}
                            taskFilter={taskFilter}
                            tasksSummary={tasksSummary}
                            attentionCounts={attentionCounts}
                            unassignedCount={unassignedCount}
                            hasArchivedTasks={hasArchivedTasks}
                            archivedExpanded={archivedExpanded}
                            hasVisibleTasks={hasVisibleTasks}
                            hiddenArchivedMatches={hiddenArchivedMatches}
                            filteredBoard={filteredBoard}
                            columnPages={taskColumnPages}
                            taskLoading={taskLoading}
                            taskLoadError={taskLoadError}
                            matchingCount={taskMatchingCount}
                            searchQuery={taskSearchQuery}
                            taskMap={taskMap}
                            subtaskProgress={subtaskProgress}
                            selectedTaskId={selectedTaskId}
                            dragTaskId={dragTaskId}
                            sensors={taskNav.sensors}
                            onTaskQueryChange={setTaskQuery}
                            onAssigneeFilterChange={setAssigneeFilter}
                            onTaskFilterChange={setTaskFilter}
                            onClearFilters={() => {
                              setTaskQuery("");
                              setTaskFilter("all");
                              setAssigneeFilter("__all__");
                            }}
                            onArchivedExpandedChange={setArchivedExpanded}
                            onOpenCreate={taskNav.handleOpenCreate}
                            onDragStart={taskNav.handleDragStart}
                            onDragEnd={taskNav.handleDragEnd}
                            onDragCancel={() => setDragTaskId("")}
                            onSelectTask={selectTask}
                            onMoveTaskToStatus={(task, nextStatus) =>
                              void taskActions.moveTaskToStatus(task, nextStatus)
                            }
                            onRestoreTask={(task) => void taskActions.restoreTask(task)}
                            onLoadMore={(status) => void loadMoreTasks(status)}
                            onRetryLoad={() => void refreshTasks()}
                          />
                        </div>
                      )
                    ) : value === "instructions" ? (
                      <AgentsMdPanel
                        expanded={false}
                        {...agentsMdSharedProps}
                        onExpand={() => agentsMdState.setAgentsMdExpanded(true)}
                      />
                    ) : value === "agents" ? (
                      <AgentsView agents={agents} tr={tr} ui={ui} />
                    ) : (
                      <CapabilitiesTab
                        isDark={isDark}
                        isActive={isOpen && activeView === "self_evolving_skills"}
                        groupId={groupId}
                        surface="selfEvolving"
                      />
                    ))}
                </div>
              ))}
            </div>
          </TaskDetailLayout>
        )}
      </ModalFrame>

      <AgentsMdExpandedDialog
        open={agentsMdState.agentsMdExpanded}
        {...agentsMdSharedProps}
        onClose={agentsMdState.closeAgentsMdExpanded}
      />
    </>
  );
}
