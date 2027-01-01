import type { RefObject } from "react";
import { SegmentedChoice } from "../ui/segmented-choice";
import { UnderlineTabs } from "../ui/underline-tabs";
import type { TasksView } from "./backlog/taskViewPreference";
import type { ContextModalView } from "./model";
import type { ContextModalTranslate } from "./contextModalHelpers";

export function ContextModalTitle({
  focusedTaskOnly,
  groupId,
  groupTitle,
  tr,
}: {
  focusedTaskOnly: boolean;
  groupId: string;
  groupTitle?: string;
  tr: ContextModalTranslate;
}) {
  return (
    <span className="flex min-w-0 items-baseline gap-x-3">
      <span className="max-w-full shrink-0 truncate font-semibold">
        {focusedTaskOnly ? (
          tr("context.taskDetailsTitle", "Task details")
        ) : (
          <>
            <span className="sm:hidden">{tr("layout:contextButton", "Context")}</span>
            <span className="hidden sm:inline">{tr("context.title", "Project Context")}</span>
          </>
        )}
      </span>
      <span
        title={groupTitle || groupId}
        className="min-w-0 truncate text-sm font-normal text-[var(--color-text-secondary)]"
      >
        {groupTitle || groupId}
      </span>
    </span>
  );
}

export function ContextModalNavigation({
  navigationRef,
  navigationId,
  activeView,
  views,
  onSelectView,
  tr,
}: {
  navigationRef: RefObject<HTMLDivElement | null>;
  navigationId: string;
  activeView: ContextModalView;
  views: { value: ContextModalView; label: string }[];
  onSelectView: (view: ContextModalView) => void;
  tr: ContextModalTranslate;
}) {
  return (
    <div ref={navigationRef} data-context-tabs className="min-w-0">
      <UnderlineTabs
        ariaLabel={tr("context.tabsAria", "Context sections")}
        idBase={navigationId}
        activation="manual"
        showDivider={false}
        tabClassName="md:min-h-[3.25rem] md:py-3.5"
        activeId={activeView}
        tabs={views.map(({ value, label }) => ({ id: value, label }))}
        onChange={(id) => onSelectView(id as ContextModalView)}
      />
    </div>
  );
}

export function ContextModalTasksViewSwitch({
  tasksView,
  onChooseTasksView,
  tr,
}: {
  tasksView: TasksView;
  onChooseTasksView: (view: TasksView) => void;
  tr: ContextModalTranslate;
}) {
  return (
    <SegmentedChoice<TasksView>
      ariaLabel={tr("context.tasksViewLabel", "Task view")}
      value={tasksView}
      options={[
        { value: "board", label: tr("context.taskBoard", "Task board") },
        { value: "backlog", label: tr("context.backlog", "Backlog") },
      ]}
      onChange={onChooseTasksView}
      fill={false}
      kind="switch"
      data-tasks-view-switch=""
    />
  );
}
