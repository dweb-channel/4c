import { Check, ChevronRight } from "lucide-react";
import { useContext, useId, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import { inboxStillOpen } from "../../features/pendingReplies/inbox";
import { usePendingPages } from "../../features/pendingReplies/usePendingPages";
import {
  openTaskConversation,
  useTaskView,
  useTaskViewStore,
} from "../../features/taskView/taskViewStore";
import { GroupTimers } from "../../features/timers/GroupTimers";
import { openTimerSettings } from "../../features/timers/openTimerSettings";
import { useGroupTimers } from "../../features/timers/useGroupTimers";
import { useGroupTaskIndex } from "../../hooks/chat/useGroupTaskIndex";
import { useGroupStore, useUIStore } from "../../stores";
import type { ChatMessageData, LedgerEvent } from "../../types";
import { classNames } from "../../utils/classNames";
import { memberDisplayNames } from "../../utils/memberDisplayNames";
import { getTaskMessageRefs } from "../../utils/taskRefs";
import { ClipboardIcon, SearchIcon, SettingsIcon } from "../Icons";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";
import { GroupTaskActivity } from "./GroupTaskActivity";
import { useTaskActivityLinks } from "./useTaskActivityLinks";
import { GroupTaskQuickActions } from "./GroupTaskQuickActions";
import { SidePanelButton, SidePanelHeader } from "./SidePanelHeader";

/** 找出挂钩到该任务的最新一条未答复提问，供任务展开区直接行内决策。 */
function findLinkedPendingReply(
  events: readonly LedgerEvent[],
  taskId: string,
): LedgerEvent | null {
  const target = taskId.trim();
  if (!target) return null;
  for (let idx = events.length - 1; idx >= 0; idx -= 1) {
    const event = events[idx];
    if (!event?.id || !inboxStillOpen(event)) continue;
    const refs = getTaskMessageRefs((event.data as ChatMessageData | undefined)?.refs);
    if (refs.some((ref) => String(ref.task_id || "").trim() === target)) return event;
  }
  return null;
}

function PanelSection({
  title,
  count,
  action,
  children,
}: {
  title: string;
  count?: number;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section aria-label={title} className="px-2 pb-3">
      <div className="flex min-h-8 items-center gap-1.5 pl-2.5">
        <h3 className="text-xs font-medium text-[var(--color-text-secondary)]">{title}</h3>
        {count ? (
          <span className="text-xs tabular-nums text-[var(--color-text-tertiary)]">{count}</span>
        ) : null}
        <span className="ml-auto flex">{action}</span>
      </div>
      {children}
    </section>
  );
}

function TimersSection({ groupId }: { groupId: string }) {
  const { t } = useTranslation("chat");
  const timers = useGroupTimers([groupId]);
  return (
    <PanelSection
      title={t("timers.title")}
      action={
        <SidePanelButton title={t("timers.manage")} onClick={() => openTimerSettings(groupId)}>
          <SettingsIcon size={15} aria-hidden="true" />
        </SidePanelButton>
      }
    >
      <GroupTimers
        groups={[{ id: groupId }]}
        timers={timers}
        emptyText={t("timers.empty")}
        onOpen={openTimerSettings}
      />
    </PanelSection>
  );
}

/**
 * 聊天区右侧的面板，定时器在上、活跃任务在下，同一页滚动（复用现有 ResizableSidePanel / MobilePresentationSurface）：
 * - 仅在面板打开时按需拉取任务索引，平时收起不挤占聊天区；
 * - 点击任意活跃任务就地展开还差什么和可做的操作；桌面同时切到该任务对话流（发消息自动归属），再点一次退出；
 *   手机上面板盖住聊天，所以只展开，点「回复」才进入对话。
 */
export function GroupTasksSidePanel({
  groupId,
  onClose,
  onOpenBoard,
  onReplyTask,
  onOpenTask,
}: {
  groupId: string;
  onClose: () => void;
  onOpenBoard?: () => void;
  /** Starts a message about the task, to its assignee when that is a member. */
  onReplyTask?: (assignee: string) => void;
  onOpenTask?: (taskId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const taskIndex = useGroupTaskIndex(groupId, Boolean(groupId));
  const activeView = useTaskView(groupId);
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [mobileTaskId, setMobileTaskId] = useState("");
  const openTaskId = isSmallScreen ? mobileTaskId : (activeView?.taskId ?? "");
  // The one just closed stays mounted, so it folds away instead of vanishing.
  const [shown, setShown] = useState({ current: openTaskId, previous: "" });
  if (shown.current !== openTaskId) setShown({ current: openTaskId, previous: shown.current });
  const [query, setQuery] = useState("");
  const [showHistory, setShowHistory] = useState(false);
  const historyListId = useId();
  const actors = useGroupStore((state) => state.actors);
  const names = useMemo(() => memberDisplayNames(actors), [actors]);
  const pendingSummary = useContext(PendingSummaryContext);
  const hasGroupPending = (pendingSummary?.summaries[groupId]?.pending ?? 0) > 0;
  // 仅当展开了任务且本群存在待答复提问时才按需拉取，避免多余网络开销。
  const pendingPages = usePendingPages(
    groupId,
    !readOnly && Boolean(openTaskId) && hasGroupPending,
  );

  const openTasks = useMemo(
    // 待用户处理的任务优先，其次进行中，最后计划中；各自保持原有顺序。
    () => {
      const open = taskIndex.entries.filter(
        (entry) => entry.status === "active" || entry.status === "planned",
      );
      const waiting = open.filter((entry) => entry.waitingOn === "user");
      const active = open.filter(
        (entry) => entry.waitingOn !== "user" && entry.status === "active",
      );
      const planned = open.filter(
        (entry) => entry.waitingOn !== "user" && entry.status === "planned",
      );
      return [...waiting, ...active, ...planned];
    },
    [taskIndex.entries],
  );
  const historyTasks = useMemo(
    () =>
      taskIndex.entries.filter((entry) => entry.status === "done" || entry.status === "archived"),
    [taskIndex.entries],
  );
  const activityByTask = useTaskActivityLinks(groupId, openTasks, actors);
  const normalizedQuery = query.trim().toLowerCase();
  const filteredTasks = useMemo(() => {
    if (!normalizedQuery) return openTasks;
    return openTasks.filter(
      (task) =>
        task.id.toLowerCase().includes(normalizedQuery) ||
        task.title.toLowerCase().includes(normalizedQuery),
    );
  }, [openTasks, normalizedQuery]);
  const filteredHistoryTasks = useMemo(() => {
    if (!normalizedQuery) return historyTasks;
    return historyTasks.filter(
      (task) =>
        task.id.toLowerCase().includes(normalizedQuery) ||
        task.title.toLowerCase().includes(normalizedQuery),
    );
  }, [historyTasks, normalizedQuery]);
  const historyExpanded =
    showHistory || (Boolean(normalizedQuery) && filteredHistoryTasks.length > 0);

  return (
    <div
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--color-bg-secondary)]"
      data-group-tasks-panel={groupId}
    >
      <SidePanelHeader
        title={t("tasksPanel.heading")}
        onClose={onClose}
        closeLabel={t("tasksPanel.hide")}
      >
        {onOpenBoard ? (
          <SidePanelButton title={t("tasksPanel.openBoard")} onClick={onOpenBoard}>
            <ClipboardIcon size={15} aria-hidden="true" />
          </SidePanelButton>
        ) : null}
      </SidePanelHeader>

      <div className="min-h-0 flex-1 overflow-y-auto py-1">
        <TimersSection key={groupId} groupId={groupId} />
        <PanelSection
          title={t("tasksPanel.title")}
          count={taskIndex.ready ? openTasks.length : undefined}
        >
          {openTasks.length + historyTasks.length > 6 ? (
            <div className="relative mx-0.5 mb-1.5">
              <SearchIcon
                size={13}
                className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--color-text-tertiary)]"
                aria-hidden="true"
              />
              <input
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={t("tasksPanel.filterPlaceholder")}
                aria-label={t("tasksPanel.filterPlaceholder")}
                data-tasks-panel-filter
                className="h-7 w-full rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] pl-7 pr-2 text-xs text-[var(--color-text-primary)] placeholder:text-[var(--color-text-tertiary)] focus:border-[var(--color-border-focus)] focus:outline-none"
              />
            </div>
          ) : null}
          {!taskIndex.ready ? (
            <div className="px-2 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
              {t("taskView.loading")}
            </div>
          ) : openTasks.length === 0 && historyTasks.length === 0 ? (
            <div className="px-3 py-8 text-center">
              <p className="text-xs text-[var(--color-text-tertiary)]">{t("tasksPanel.empty")}</p>
              {onOpenBoard ? (
                <button
                  type="button"
                  onClick={onOpenBoard}
                  className="mt-2 text-xs text-[var(--color-text-secondary)] underline underline-offset-2 hover:text-[var(--color-text-primary)]"
                >
                  {t("tasksPanel.openBoard")}
                </button>
              ) : null}
            </div>
          ) : filteredTasks.length === 0 && filteredHistoryTasks.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
              {t("tasksPanel.noMatch")}
            </div>
          ) : (
            <>
              {openTasks.length === 0 && !normalizedQuery ? (
                <p className="px-2.5 py-2 text-xs text-[var(--color-text-tertiary)]">
                  {t("tasksPanel.empty")}
                </p>
              ) : null}
              {filteredTasks.length > 0 ? (
                <div className="space-y-0.5" role="list" aria-label={t("tasksPanel.title")}>
                  {filteredTasks.map((task) => {
                    const selected = openTaskId === task.id;
                    const conversationActor = task.assigneeInherited ? undefined : task.assignee;
                    const openConversation = () =>
                      openTaskConversation(groupId, task.id, task.title, conversationActor);
                    const assignee =
                      task.assignee === "user"
                        ? t("messageAuthorYou")
                        : task.assignee && (names.get(task.assignee) || task.assignee);
                    const waiting = task.waitingOn === "user";
                    const isPlanned = task.status === "planned";
                    const statusLabel = isPlanned
                      ? t("tasksPanel.statusPlanned")
                      : t("tasksPanel.statusActive");
                    const activity = activityByTask.get(task.id);
                    return (
                      <div
                        key={task.id}
                        role="listitem"
                        className={classNames(
                          "rounded-lg transition-colors",
                          selected && "bg-[var(--color-sidebar-item-active)]",
                        )}
                      >
                        <button
                          type="button"
                          aria-expanded={readOnly ? undefined : selected}
                          data-tasks-panel-item={task.id}
                          aria-current={selected ? "page" : undefined}
                          title={task.title ? `${task.id} · ${task.title}` : task.id}
                          onClick={() => {
                            if (isSmallScreen) {
                              setMobileTaskId(selected ? "" : task.id);
                            } else if (selected) {
                              useTaskViewStore.getState().close();
                            } else {
                              openConversation();
                            }
                          }}
                          className={classNames(
                            "group/task flex w-full min-w-0 items-start gap-2 rounded-lg px-2.5 py-2 text-left text-[13px] transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-border-focus)]",
                            selected
                              ? "font-medium text-[var(--color-text-primary)]"
                              : "text-[var(--color-text-primary)]/90 hover:bg-[var(--color-sidebar-item-hover)] hover:text-[var(--color-text-primary)]",
                          )}
                        >
                          <span
                            className={classNames(
                              "mt-0.5 min-w-[5ch] shrink-0 font-mono text-[11px] tabular-nums",
                              selected
                                ? "text-[var(--color-text-primary)]"
                                : "text-[var(--color-text-secondary)] group-hover/task:text-[var(--color-text-primary)]",
                            )}
                          >
                            {task.id}
                          </span>
                          <span className="min-w-0 flex-1">
                            <span className="line-clamp-2 leading-[1.45]">
                              {task.title || task.id}
                            </span>
                            <span className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-xs font-normal leading-4 text-[var(--color-text-tertiary)]">
                              <span
                                data-task-status={task.status}
                                className={classNames(
                                  "inline-flex shrink-0 items-center rounded px-1.5 py-0.5 text-[10px] font-medium leading-3",
                                  isPlanned
                                    ? "bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]"
                                    : "bg-sky-500/12 text-sky-700 dark:bg-sky-400/15 dark:text-sky-300",
                                )}
                              >
                                {statusLabel}
                              </span>
                              {assignee ? <span className="truncate">{assignee}</span> : null}
                              {activity ? (
                                <GroupTaskActivity groupId={groupId} activity={activity} />
                              ) : null}
                              {waiting ? (
                                <span className="shrink-0 text-amber-700 dark:text-amber-300">
                                  {t("tasksPanel.waitingForYou")}
                                </span>
                              ) : null}
                            </span>
                          </span>
                        </button>
                        {readOnly ? null : (
                          <SmoothDisclosure open={selected}>
                            {selected || shown.previous === task.id ? (
                              <GroupTaskQuickActions
                                groupId={groupId}
                                taskId={task.id}
                                status={task.status}
                                tasksKey={taskIndex.entries}
                                open={selected}
                                assignee={task.assignee}
                                assigneeLabel={assignee || undefined}
                                waitingForUser={waiting}
                                pendingEvent={
                                  selected
                                    ? findLinkedPendingReply(pendingPages.events, task.id)
                                    : null
                                }
                                onReply={
                                  onReplyTask
                                    ? () => {
                                        openConversation();
                                        onReplyTask(task.assignee ?? "");
                                      }
                                    : undefined
                                }
                                onDetails={onOpenTask ? () => onOpenTask(task.id) : undefined}
                              />
                            ) : null}
                          </SmoothDisclosure>
                        )}
                      </div>
                    );
                  })}
                </div>
              ) : null}
              {filteredHistoryTasks.length > 0 ? (
                <div className={filteredTasks.length > 0 ? "mt-2" : undefined}>
                  <button
                    type="button"
                    aria-expanded={historyExpanded}
                    aria-controls={historyListId}
                    onClick={() => setShowHistory((current) => !current)}
                    data-tasks-panel-history-toggle
                    className="flex w-full items-center gap-1 rounded-lg px-2.5 py-2 text-left text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-sidebar-item-hover)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-border-focus)]"
                  >
                    {t("tasksPanel.historyCount", { count: filteredHistoryTasks.length })}
                    <ChevronRight
                      size={13}
                      aria-hidden="true"
                      className={classNames(
                        "transition-transform motion-reduce:transition-none",
                        historyExpanded && "rotate-90",
                      )}
                    />
                  </button>
                  <div
                    id={historyListId}
                    hidden={!historyExpanded}
                    role="list"
                    aria-label={t("tasksPanel.historyLabel")}
                    className="space-y-0.5"
                  >
                    {historyExpanded
                      ? filteredHistoryTasks.map((task) => {
                          const selected = openTaskId === task.id;
                          const conversationActor = task.assigneeInherited
                            ? undefined
                            : task.assignee;
                          const assignee =
                            task.assignee === "user"
                              ? t("messageAuthorYou")
                              : task.assignee && (names.get(task.assignee) || task.assignee);
                          const statusLabel =
                            task.status === "archived"
                              ? t("tasksPanel.statusArchived")
                              : t("tasksPanel.statusDone");
                          return (
                            <div
                              key={task.id}
                              role="listitem"
                              className={classNames(
                                "group/history flex items-start rounded-lg transition-colors",
                                selected && "bg-[var(--color-sidebar-item-active)]",
                              )}
                            >
                              <button
                                type="button"
                                data-tasks-panel-history-item={task.id}
                                aria-current={selected ? "page" : undefined}
                                title={task.title ? `${task.id} · ${task.title}` : task.id}
                                onClick={() => {
                                  if (selected) {
                                    useTaskViewStore.getState().close();
                                  } else {
                                    openTaskConversation(
                                      groupId,
                                      task.id,
                                      task.title,
                                      conversationActor,
                                    );
                                  }
                                }}
                                className={classNames(
                                  "flex min-w-0 flex-1 items-start gap-2 rounded-lg px-2.5 py-2 text-left text-[13px] transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-border-focus)]",
                                  selected
                                    ? "font-medium text-[var(--color-text-primary)]"
                                    : "text-[var(--color-text-secondary)] hover:bg-[var(--color-sidebar-item-hover)] hover:text-[var(--color-text-primary)]",
                                )}
                              >
                                <span
                                  className={classNames(
                                    "mt-0.5 inline-flex min-w-[5ch] shrink-0 items-center gap-1 font-mono text-[11px] tabular-nums",
                                    selected
                                      ? "text-[var(--color-text-primary)]"
                                      : "text-[var(--color-text-tertiary)] group-hover/history:text-[var(--color-text-secondary)]",
                                  )}
                                >
                                  <Check size={11} aria-hidden="true" className="shrink-0" />
                                  {task.id}
                                </span>
                                <span className="min-w-0 flex-1">
                                  <span className="line-clamp-2 leading-[1.45]">
                                    {task.title || task.id}
                                  </span>
                                  <span className="mt-0.5 flex min-w-0 gap-2 text-xs font-normal leading-4 text-[var(--color-text-tertiary)]">
                                    {assignee ? <span className="truncate">{assignee}</span> : null}
                                    <span className="shrink-0">{statusLabel}</span>
                                  </span>
                                </span>
                              </button>
                              {onOpenTask ? (
                                <button
                                  type="button"
                                  data-tasks-panel-history-details={task.id}
                                  onClick={() => onOpenTask(task.id)}
                                  className="mr-1 mt-1.5 shrink-0 rounded px-1.5 py-0.5 text-[11px] text-[var(--color-text-tertiary)] opacity-0 transition-opacity hover:bg-[var(--color-sidebar-item-hover)] hover:text-[var(--color-text-primary)] focus-visible:opacity-100 group-hover/history:opacity-100"
                                >
                                  {t("tasksPanel.details")}
                                </button>
                              ) : null}
                            </div>
                          );
                        })
                      : null}
                  </div>
                </div>
              ) : null}
            </>
          )}
        </PanelSection>
      </div>
    </div>
  );
}
