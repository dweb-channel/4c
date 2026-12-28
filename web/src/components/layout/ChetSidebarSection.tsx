import { lazy, Suspense, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertIcon, EditIcon, PlayIcon, PlusIcon, RefreshIcon, StopIcon } from "../Icons";
import { IconButton } from "../ui/icon-button";
import { ChetHead } from "../../features/chet/ChetHead";

const ChetCreateDialog = lazy(() =>
  import("../../features/chet/ChetCreateDialog").then((module) => ({
    default: module.ChetCreateDialog,
  })),
);
import { chetDim, chetDimTipKey } from "../../features/chet/chetLifecycle";
import { useChetAttention } from "../../features/chet/useChetAttention";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import {
  DEFAULT_CHET_CONTROL_KEY,
  useChetsStore,
  type ChetRowControls,
  type ChetSummary,
} from "../../stores/useChetsStore";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { classNames } from "../../utils/classNames";
import { GroupItemMenuTrigger } from "./GroupItemMenuTrigger";
import {
  groupSidebarButtonClass,
  groupSidebarListClass,
  groupSidebarNameClass,
  groupSidebarRowClass,
} from "./groupSidebarModel";
import { useGroupMenu, type GroupMenuActionItem } from "./useGroupMenu";

const NOTHING: ChetSummary = { working: false, attention: false, unread: false, dim: null };

/**
 * Sidebar Chet section positioned above Working Groups using the same row height,
 * indentation, selection, hover, and menu patterns. Administrators get a "+" button
 * to create Chets; other viewers only see the default Chet row.
 */
export function ChetSidebarSection({
  voice,
  isCollapsed,
  isDark,
  onSelectChet,
}: {
  voice: CodexVoiceShellState;
  isCollapsed: boolean;
  isDark: boolean;
  onSelectChet: (chetId: string | null) => void;
}) {
  const { t } = useTranslation(["layout", "modals", "actors"]);
  const [creating, setCreating] = useState(false);
  const summaries = useChetsStore((state) => state.summaries);
  const controlsMap = useChetsStore((state) => state.controls);
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);

  useEffect(() => {
    void refreshUnattended();
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshUnattended();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [refreshUnattended]);

  const firstAttention = useChetAttention(
    voice.controller,
    Boolean(voice.chet.status?.start_problem || voice.chet.status?.restart_required),
  );
  const firstSummary: ChetSummary = {
    working: voice.chet.working || voice.controller.analystWorking,
    attention: firstAttention,
    unread: voice.chet.unread,
    dim: chetDim(voice.chet.lifecycle),
  };

  const rows: Array<{
    key: string;
    id: string | null;
    name: string;
    summary: ChetSummary;
    unattended: boolean;
    controls?: ChetRowControls;
    active: boolean;
  }> = [
    {
      key: DEFAULT_CHET_CONTROL_KEY,
      id: null,
      name: "Chet",
      summary: firstSummary,
      unattended,
      controls: controlsMap[DEFAULT_CHET_CONTROL_KEY],
      active: voice.chetPanelOpen && !voice.openFurtherId,
    },
    ...voice.furtherChets.map((chet) => ({
      key: chet.id,
      id: chet.id,
      name: chet.name,
      summary: summaries[chet.id] ?? NOTHING,
      unattended: false,
      controls: controlsMap[chet.id],
      active: voice.chetPanelOpen && voice.openFurtherId === chet.id,
    })),
  ];

  return (
    <section
      data-sidebar-chet-section=""
      aria-label={t("layout:chetSection")}
      className={classNames(
        isCollapsed
          ? "mb-2 flex flex-col items-center border-b border-[var(--glass-border-subtle)] pb-2"
          : "mb-2.5 border-b border-[var(--glass-border-subtle)] pb-2.5",
      )}
    >
      {!isCollapsed ? (
        <div className="mb-1 flex items-center justify-between gap-2 px-2">
          <span className="text-xs font-medium text-[var(--color-text-tertiary)]">
            {t("layout:chetSection")}
          </span>
          {voice.canManageChets ? (
            <IconButton
              type="button"
              variant="ghost"
              size="sm"
              className="h-6 w-6 min-h-6 min-w-6 rounded-md text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)] pointer-coarse:h-9 pointer-coarse:w-9"
              onClick={() => setCreating(true)}
              label={t("modals:chet.create.menu")}
              data-sidebar-chet-create
            >
              <PlusIcon size={14} aria-hidden="true" />
            </IconButton>
          ) : null}
        </div>
      ) : null}

      <div className={groupSidebarListClass(isCollapsed)}>
        {rows.map((row) => (
          <ChetSidebarItem
            key={row.key}
            chetKey={row.id ?? "default"}
            name={row.name}
            summary={row.summary}
            unattended={row.unattended}
            controls={row.controls}
            isActive={row.active}
            isCollapsed={isCollapsed}
            onSelect={() => onSelectChet(row.id)}
          />
        ))}
      </div>

      {creating ? (
        <Suspense fallback={null}>
          <ChetCreateDialog
            isDark={isDark}
            defaultRuntime={voice.controller.readiness?.analyst_runtime}
            onClose={() => setCreating(false)}
            onCreated={(id) => {
              setCreating(false);
              onSelectChet(id);
            }}
          />
        </Suspense>
      ) : null}
    </section>
  );
}

function ChetSidebarItem({
  chetKey,
  name,
  summary,
  unattended,
  controls,
  isActive,
  isCollapsed,
  onSelect,
}: {
  chetKey: string;
  name: string;
  summary: ChetSummary;
  unattended: boolean;
  controls?: ChetRowControls;
  isActive: boolean;
  isCollapsed: boolean;
  onSelect: () => void;
}) {
  const { t } = useTranslation(["layout", "modals", "actors"]);

  const actions: GroupMenuActionItem[] = [];
  if (controls) {
    const lifecycle = controls.lifecycle;
    if (lifecycle === "stopped" || lifecycle === "not_started") {
      actions.push({
        label: controls.starting ? t("actors:launching") : t("actors:launch"),
        icon: <PlayIcon size={15} />,
        disabled: controls.busy,
        section: "run",
        onClick: controls.start,
      });
    } else if (lifecycle === "stop_pending") {
      actions.push({
        label: t("modals:chet.lifecycle.retryStop"),
        icon: <StopIcon size={15} />,
        disabled: controls.busy,
        section: "run",
        onClick: controls.stop,
      });
    } else if (lifecycle === "running") {
      if (controls.hasSession) {
        actions.push({
          label: controls.restarting ? t("modals:chet.restarting") : t("actors:relaunch"),
          icon: <RefreshIcon size={15} />,
          disabled: controls.busy || controls.callEngaged,
          section: "run",
          onClick: controls.restart,
        });
      }
      if (controls.hasAnalyst) {
        actions.push({
          label: controls.startingNewSession
            ? t("modals:chet.startingNewSession")
            : t("actors:newSession"),
          icon: <PlusIcon size={15} />,
          disabled:
            controls.busy ||
            controls.callEngaged ||
            controls.analystWorking ||
            controls.restartRequired,
          section: "run",
          onClick: controls.newSession,
        });
      }
      actions.push({
        label: t("actors:quit"),
        icon: <StopIcon size={15} />,
        disabled: controls.busy,
        section: "run",
        onClick: controls.stop,
      });
    }
    actions.push({
      label: t("modals:chet.edit.menu"),
      icon: <EditIcon size={15} />,
      section: "edit",
      onClick: controls.edit,
    });
  }

  const menuAriaLabel = `${t("layout:chetActions")} · ${name}`;
  const menu = useGroupMenu(menuAriaLabel, isCollapsed ? [] : actions);

  const workingLabel = summary.working ? t("modals:chet.state.working") : "";
  // 处理中状态由左侧 ChetHead 眨眼与张望动效直接传达，不再在名字下方撑出一行文字；
  // 告警、停止/暂停与托管态保留简洁副行文字。
  const sublinePrimary = summary.attention
    ? t("layout:codexVoiceAttention")
    : summary.dim === "stopped" || summary.dim === "paused"
      ? t(chetDimTipKey(summary.dim))
      : "";
  const unattendedLabel = unattended ? t("modals:chet.unattendedOn") : "";
  const dimTip = summary.dim ? t(chetDimTipKey(summary.dim)) : "";
  const sublineParts = [sublinePrimary, unattendedLabel].filter(Boolean);
  const subline = sublineParts.join(" · ");
  const unreadLabel = summary.unread ? t("modals:chet.unread") : "";
  const rowTitle = [
    name,
    summary.attention ? t("layout:codexVoiceAttention") : workingLabel || dimTip,
    unattendedLabel,
    unreadLabel,
  ]
    .filter(Boolean)
    .join(" · ");

  if (isCollapsed) {
    const isDefault = chetKey === "default";
    const initial = Array.from(name.trim())[0]?.toUpperCase() || "C";
    return (
      <button
        type="button"
        data-sidebar-chet-row="collapsed"
        data-sidebar-chet-id={chetKey}
        aria-current={isActive ? "page" : undefined}
        title={rowTitle}
        aria-label={rowTitle}
        onClick={onSelect}
        className={classNames(
          "relative flex h-11 w-11 items-center justify-center rounded-xl transition-all",
          isActive ? "glass-group-item-active" : "glass-group-item",
          summary.attention && "ring-1 ring-amber-500/50 dark:ring-amber-400/50",
        )}
      >
        {isActive ? (
          <span className="absolute bottom-3 left-0 top-3 w-0.75 rounded-r bg-[rgb(35,36,37)] animate-in slide-in-from-left-1 duration-200 dark:bg-white" />
        ) : null}
        {summary.attention ? (
          <AlertIcon size={18} className="text-amber-600 dark:text-amber-400" />
        ) : isDefault ? (
          <ChetHead
            size={16}
            working={summary.working}
            className={classNames("h-6 w-6", summary.dim && "opacity-[0.45] grayscale")}
          />
        ) : (
          <span
            data-sidebar-chet-initial=""
            className={classNames(
              "text-sm font-semibold",
              isActive
                ? "text-[rgb(35,36,37)] dark:text-white"
                : "text-[var(--color-text-secondary)]",
              summary.dim && "opacity-[0.45]",
            )}
          >
            {initial}
          </span>
        )}
        {summary.unread ? (
          <span
            aria-hidden="true"
            data-chet-unread
            data-status-dot="neutral"
            className="absolute right-1 top-1 h-2.5 w-2.5 rounded-full bg-[var(--color-accent-primary)] ring-2 ring-[var(--color-sidebar-bg)]"
          />
        ) : null}
        {!isDefault && summary.working && !summary.attention ? (
          <span
            aria-hidden="true"
            data-chet-working=""
            className="absolute bottom-1 right-1 h-2 w-2 rounded-full bg-emerald-500 animate-pulse ring-2 ring-[var(--color-sidebar-bg)] dark:bg-emerald-400"
          />
        ) : null}
        {unattended ? (
          <span
            aria-hidden="true"
            data-chet-unattended
            className="absolute bottom-1 right-1 h-2 w-2 rounded-full bg-emerald-500 ring-2 ring-[var(--color-sidebar-bg)] dark:bg-emerald-400"
          />
        ) : null}
      </button>
    );
  }

  return (
    <div className="group/item relative">
      <div
        data-sidebar-chet-row=""
        data-sidebar-chet-id={chetKey}
        data-chet-row={name}
        className={classNames(
          groupSidebarRowClass,
          isActive ? "glass-group-item-active" : "glass-group-item",
          summary.dim === "stopped" && !isActive && "opacity-90",
        )}
        onContextMenu={menu.onContextMenu}
      >
        <button
          type="button"
          aria-current={isActive ? "page" : undefined}
          title={rowTitle}
          className={classNames(groupSidebarButtonClass, "gap-2")}
          onClick={onSelect}
          onKeyDown={menu.onKeyDown}
        >
          <span
            className="relative flex h-6 w-6 shrink-0 items-center justify-center"
            data-chet-mark
          >
            {summary.attention ? (
              <AlertIcon size={16} className="text-amber-600 dark:text-amber-400" />
            ) : (
              <ChetHead
                size={16}
                working={summary.working}
                className={classNames("h-5 w-5", summary.dim && "opacity-[0.45] grayscale")}
              />
            )}
          </span>
          <span className="flex min-w-0 flex-1 flex-col items-start justify-center">
            <span
              data-sidebar-chet-name=""
              className={classNames(
                groupSidebarNameClass,
                isActive
                  ? "text-[rgb(35,36,37)] dark:text-white"
                  : "text-[var(--color-text-secondary)] group-hover/item:text-[var(--color-text-primary)]",
              )}
            >
              {name}
            </span>
            {subline ? (
              <span
                data-chet-status-line=""
                className={classNames(
                  "block max-w-full truncate text-[11px] leading-[1.25]",
                  summary.attention
                    ? "text-amber-700 dark:text-amber-300"
                    : "text-[var(--color-text-tertiary)]",
                )}
              >
                {subline}
              </span>
            ) : null}
            {!summary.attention && workingLabel ? (
              <span className="sr-only">{workingLabel}</span>
            ) : null}
          </span>
          {summary.unread ? (
            <span
              data-chet-unread
              data-status-dot="neutral"
              className="ml-2 h-2 w-2 shrink-0 rounded-full bg-[var(--color-accent-primary)]"
            >
              <span className="sr-only">{unreadLabel}</span>
            </span>
          ) : null}
        </button>
        <div className="flex w-8 shrink-0 justify-end pointer-coarse:w-[44px]">
          {menu.available ? (
            <GroupItemMenuTrigger
              touchTarget
              isActive={isActive}
              label={menuAriaLabel}
              open={menu.open}
              onToggle={menu.toggle}
            />
          ) : null}
        </div>
      </div>
      {menu.menu}
    </div>
  );
}
