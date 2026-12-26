import { useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  openTaskConversation,
  useTaskView,
  useTaskViewStore,
} from "../../features/taskView/taskViewStore";
import { GroupTimers } from "../../features/timers/GroupTimers";
import { openTimerSettings } from "../../features/timers/openTimerSettings";
import { useGroupTimers } from "../../features/timers/useGroupTimers";
import { useGroupTaskIndex } from "../../hooks/chat/useGroupTaskIndex";
import { useGroupStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import { memberDisplayNames } from "../../utils/memberDisplayNames";
import { ClipboardIcon, SearchIcon, SettingsIcon } from "../Icons";
import { SidePanelButton, SidePanelHeader } from "./SidePanelHeader";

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
 * - 点击任意活跃任务切到该任务对话流（发消息自动归属），再点一次或用聊天区顶部的任务条退出。
 */
export function GroupTasksSidePanel({
  groupId,
  onClose,
  onOpenBoard,
}: {
  groupId: string;
  onClose: () => void;
  onOpenBoard?: () => void;
}) {
  const { t } = useTranslation("chat");
  const taskIndex = useGroupTaskIndex(groupId, Boolean(groupId));
  const activeView = useTaskView(groupId);
  const [query, setQuery] = useState("");
  const actors = useGroupStore((state) => state.actors);
  const names = useMemo(() => memberDisplayNames(actors), [actors]);

  const activeTasks = useMemo(
    // Those waiting for the user come first; the rest keep their order.
    () => {
      const active = taskIndex.entries.filter((entry) => entry.status === "active");
      const waiting = active.filter((entry) => entry.waitingOn === "user");
      return [...waiting, ...active.filter((entry) => entry.waitingOn !== "user")];
    },
    [taskIndex.entries],
  );
  const normalizedQuery = query.trim().toLowerCase();
  const filteredTasks = useMemo(() => {
    if (!normalizedQuery) return activeTasks;
    return activeTasks.filter(
      (task) =>
        task.id.toLowerCase().includes(normalizedQuery) ||
        task.title.toLowerCase().includes(normalizedQuery),
    );
  }, [activeTasks, normalizedQuery]);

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
          count={taskIndex.ready ? activeTasks.length : undefined}
        >
          {activeTasks.length > 6 ? (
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
          ) : activeTasks.length === 0 ? (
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
          ) : filteredTasks.length === 0 ? (
            <div className="px-3 py-6 text-center text-xs text-[var(--color-text-tertiary)]">
              {t("tasksPanel.noMatch")}
            </div>
          ) : (
            <div className="space-y-0.5" role="list" aria-label={t("tasksPanel.title")}>
              {filteredTasks.map((task) => {
                const selected = activeView?.taskId === task.id;
                const assignee =
                  task.assignee === "user"
                    ? t("messageAuthorYou")
                    : task.assignee && (names.get(task.assignee) || task.assignee);
                const waiting = task.waitingOn === "user";
                return (
                  <button
                    key={task.id}
                    type="button"
                    role="listitem"
                    data-tasks-panel-item={task.id}
                    aria-current={selected ? "page" : undefined}
                    title={task.title ? `${task.id} · ${task.title}` : task.id}
                    onClick={() => {
                      if (selected) {
                        useTaskViewStore.getState().close();
                      } else {
                        openTaskConversation(groupId, task.id, task.title);
                      }
                    }}
                    className={classNames(
                      "group/task flex w-full min-w-0 items-start gap-2 rounded-lg px-2.5 py-2 text-left text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-border-focus)]",
                      selected
                        ? "bg-[var(--color-sidebar-item-active)] font-medium text-[var(--color-text-primary)]"
                        : "text-[var(--color-text-secondary)] hover:bg-[var(--color-sidebar-item-hover)] hover:text-[var(--color-text-primary)]",
                    )}
                  >
                    <span
                      className={classNames(
                        "mt-0.5 min-w-[5ch] shrink-0 font-mono text-[11px] tabular-nums",
                        selected
                          ? "text-[var(--color-text-primary)]"
                          : "text-[var(--color-text-tertiary)] group-hover/task:text-[var(--color-text-secondary)]",
                      )}
                    >
                      {task.id}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="line-clamp-2 leading-4">{task.title || task.id}</span>
                      {assignee || waiting ? (
                        <span className="mt-0.5 flex min-w-0 gap-2 font-normal leading-4 text-[var(--color-text-tertiary)]">
                          {assignee ? <span className="truncate">{assignee}</span> : null}
                          {waiting ? (
                            <span className="shrink-0 text-amber-700 dark:text-amber-300">
                              {t("tasksPanel.waitingForYou")}
                            </span>
                          ) : null}
                        </span>
                      ) : null}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </PanelSection>
      </div>
    </div>
  );
}
