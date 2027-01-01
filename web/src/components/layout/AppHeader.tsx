import { useUIStore } from "../../stores/useUIStore";
import { useModalStore } from "../../stores/useModalStore";
import { lazy, Suspense, type ReactNode, type Ref } from "react";
import { useTranslation } from "react-i18next";
import { GroupDoc, GroupRuntimeStatus, TextScale, Theme } from "../../types";
import { SearchIcon, MoreIcon } from "../Icons";
import { IconButton } from "../ui/icon-button";
import { useSseErrorDetailText } from "../../hooks/useSseErrorDetailText";
import type { GroupControl } from "../../utils/groupControls";
import { getSelectedGroupStatus } from "../../utils/groupStatus";
import { AppSettingsMenu } from "./AppSettingsMenu";
import { useVisiblePendingSummary } from "../../features/pendingReplies/useVisiblePendingSummary";
import { aggregatePendingIndicator } from "../../features/pendingReplies/indicator";
import { buildSseDisconnectBugReportPrefill } from "../modals/bugReportPrefills";
import { MobileSidebarKey } from "./MobileSidebarKey";

const BugReportModal = lazy(() =>
  import("../modals/BugReportModal").then((module) => ({ default: module.BugReportModal })),
);

export interface AppHeaderProps {
  theme: Theme;
  textScale: TextScale;
  onThemeChange: (theme: Theme) => void;
  onTextScaleChange: (scale: TextScale) => void;
  webReadOnly?: boolean;
  selectedGroupId: string;
  groupDoc: GroupDoc | null;
  selectedGroupRunning: boolean | null;
  selectedGroupRuntimeStatus: GroupRuntimeStatus | null;
  sseStatus: "connected" | "connecting" | "disconnected";
  onOpenSidebar: () => void;
  onOpenSearch: () => void;
  /** Search is open over the messages on a desktop; the button then reads as pressed. */
  searchOpen?: boolean;
  onOpenContext?: () => void;
  /** Non-running header pill can resume/launch when present; full controls live in sidebar/mobile menu. */
  onControlGroup?: (groupId: string, control: GroupControl) => void;
  onOpenSettings: () => void;
  onOpenConnectPhone?: () => void;
  canAccessAccount: boolean;
  accountLabel?: string | null;
  onOpenAccount: () => void;
  onOpenMobileMenu: () => void;
  /** This viewer may read the CCCC host, so the appearance choices offer the status bar. */
  hostStatusAllowed?: boolean;
  workControlsRef?: Ref<HTMLDivElement>;
  sidePanelControlsRef?: Ref<HTMLDivElement>;
  mobileReadingHidden?: boolean;
  mobileReadingOverlay?: boolean;
  /** The realtime voice's key on phones, in the same place on every page. */
  voiceKey?: ReactNode;
  chetAttention?: boolean;
}

export function AppHeader({
  theme,
  textScale,
  onThemeChange,
  onTextScaleChange,
  webReadOnly,
  selectedGroupId,
  groupDoc,
  selectedGroupRunning,
  selectedGroupRuntimeStatus,
  onOpenSidebar,
  onOpenSearch,
  searchOpen = false,
  onControlGroup,
  onOpenSettings,
  onOpenConnectPhone,
  canAccessAccount,
  accountLabel,
  onOpenAccount,
  onOpenMobileMenu,
  hostStatusAllowed = false,
  sseStatus,
  workControlsRef,
  sidePanelControlsRef,
  mobileReadingHidden = false,
  mobileReadingOverlay = false,
  voiceKey,
  chetAttention,
}: AppHeaderProps) {
  const { t } = useTranslation("layout");
  const presentationAttention = useModalStore((state) =>
    selectedGroupId
      ? Object.keys(state.presentationAttention[selectedGroupId] || {}).length > 0
      : false,
  );
  const bugReportOpen = useModalStore((state) => state.modals.bugReport);
  const bugReportPrefill = useModalStore((state) => state.bugReportPrefill);
  const openModal = useModalStore((state) => state.openModal);
  const openBugReport = useModalStore((state) => state.openBugReport);
  const closeModal = useModalStore((state) => state.closeModal);
  const isDarkTheme =
    theme === "dark" ||
    (theme === "system" &&
      typeof window !== "undefined" &&
      Boolean(window.matchMedia?.("(prefers-color-scheme: dark)")?.matches));
  const pending = useVisiblePendingSummary();
  const totalPending = pending
    ? aggregatePendingIndicator(pending.summaries, Object.keys(pending.summaries))
    : null;
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const controlsBusy = useUIStore((state) => state.busy.startsWith("group-"));
  const sseError = useUIStore((state) => state.sseError);
  const sseErrorDetail = useSseErrorDetailText();
  const groupStatus = selectedGroupId
    ? getSelectedGroupStatus(selectedGroupRunning, selectedGroupRuntimeStatus, groupDoc?.state)
    : null;
  // 正常 running 态保持零噪音；仅在 paused / stop 非运行态展示克制微胶囊，防止盲发消息。
  const nonRunningPill =
    groupStatus?.key === "paused"
      ? {
          key: "paused" as const,
          text: t("statusPaused"),
          action: "activate" as const,
          actionLabel: t("resumeDelivery"),
        }
      : groupStatus?.key === "stop"
        ? {
            key: "stop" as const,
            text: t("statusStopped"),
            action: "launch" as const,
            actionLabel: t("launchAllAgents"),
          }
        : null;
  const connectionWarning =
    sseStatus !== "connected"
      ? {
          text: t(sseStatus === "connecting" ? "reconnecting" : "disconnected"),
          label: `${t(sseStatus === "connecting" ? "reconnecting" : "disconnected")}${sseErrorDetail ? ` · ${sseErrorDetail}` : ""}. ${t("connectionInterruptedHint")}`,
        }
      : null;
  const workShortcuts = (
    <div
      className="hidden shrink-0 items-center justify-end @min-[760px]/group-header:flex"
      data-group-work-shortcuts-host
    >
      {!webReadOnly && (
        <div className="flex shrink-0 items-center gap-0.5" data-group-work-shortcuts>
          <IconButton
            type="button"
            variant="ghost"
            size="sm"
            onClick={onOpenSearch}
            disabled={!selectedGroupId}
            aria-pressed={searchOpen}
            className={
              searchOpen
                ? "text-[var(--color-text-primary)]"
                : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
            }
            label={t("searchMessages")}
            data-message-search-trigger
          >
            <SearchIcon size={15} strokeWidth={1.5} />
          </IconButton>
        </div>
      )}
    </div>
  );
  return (
    <header
      className={`@container/group-header fixed inset-x-0 min-w-0 max-w-full box-border top-[var(--app-mobile-header-top,0px)] z-20 flex h-[var(--app-mobile-header-height,48px)] shrink-0 items-center border-b border-[var(--glass-border-subtle)] pl-[max(10px,env(safe-area-inset-left))] pr-[max(12px,env(safe-area-inset-right))] pt-[var(--app-mobile-header-inset,0px)] glass-header transition-transform duration-150 motion-reduce:transition-none md:relative md:inset-auto md:h-11 md:pl-3 md:pt-0 ${mobileReadingHidden ? "pointer-events-none" : ""}`}
      inert={mobileReadingHidden || undefined}
      aria-hidden={mobileReadingHidden || undefined}
      data-app-header
      data-tauri-drag-region="deep"
      data-mobile-reading-hidden={mobileReadingHidden || undefined}
      style={
        isSmallScreen || mobileReadingOverlay
          ? {
              backgroundColor: "var(--color-bg-primary)",
              backgroundImage: "linear-gradient(var(--color-chat-bg), var(--color-chat-bg))",
              borderBottom: "1px solid var(--glass-border-subtle)",
            }
          : undefined
      }
    >
      <div
        className="@container/group-work-header flex h-full min-w-0 flex-1 items-center gap-1 md:gap-2 md:pr-2"
        data-group-header-work
      >
        <div className="flex shrink-0 items-center gap-1 empty:hidden" data-group-header-identity>
          <MobileSidebarKey
            onOpenSidebar={onOpenSidebar}
            pending={totalPending}
            chetAttention={chetAttention}
          />
          {!webReadOnly && voiceKey}
          {!selectedGroupId ? (
            <h1
              className="min-w-0 truncate text-sm font-semibold leading-tight text-[var(--color-text-primary)]"
              data-group-title
            >
              {t("selectGroup")}
            </h1>
          ) : null}
        </div>

        {/* 工作组视图下直接承载合并后的消息与成员 Tab 栏，彻底省去第二行顶栏 */}
        <div
          ref={workControlsRef}
          className="flex h-full min-w-0 flex-1 items-center overflow-hidden empty:hidden"
          data-group-work-controls-host
        />

        {nonRunningPill ? (
          !webReadOnly && onControlGroup ? (
            <button
              type="button"
              data-group-state-pill={nonRunningPill.key}
              disabled={controlsBusy}
              title={nonRunningPill.actionLabel}
              aria-label={`${nonRunningPill.text} · ${nonRunningPill.actionLabel}`}
              onClick={() => onControlGroup(selectedGroupId, nonRunningPill.action)}
              className={
                nonRunningPill.key === "paused"
                  ? "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border border-amber-500/30 bg-amber-500/10 px-2 text-[11px] font-medium text-amber-700 transition-colors hover:bg-amber-500/20 disabled:opacity-50 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300 dark:hover:bg-amber-400/20"
                  : "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]/70 px-2 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
              }
            >
              <span
                aria-hidden="true"
                className={
                  nonRunningPill.key === "paused"
                    ? "h-1.5 w-1.5 rounded-full bg-amber-500 dark:bg-amber-400"
                    : "h-1.5 w-1.5 rounded-full bg-[var(--color-text-tertiary)]"
                }
              />
              <span>{nonRunningPill.text}</span>
            </button>
          ) : (
            <span
              role="status"
              data-group-state-pill={nonRunningPill.key}
              title={nonRunningPill.text}
              className={
                nonRunningPill.key === "paused"
                  ? "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border border-amber-500/30 bg-amber-500/10 px-2 text-[11px] font-medium text-amber-700 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300"
                  : "inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]/70 px-2 text-[11px] font-medium text-[var(--color-text-secondary)]"
              }
            >
              <span
                aria-hidden="true"
                className={
                  nonRunningPill.key === "paused"
                    ? "h-1.5 w-1.5 rounded-full bg-amber-500 dark:bg-amber-400"
                    : "h-1.5 w-1.5 rounded-full bg-[var(--color-text-tertiary)]"
                }
              />
              <span>{nonRunningPill.text}</span>
            </span>
          )
        ) : null}

        {connectionWarning ? (
          <div className="inline-flex shrink-0 items-center gap-1">
            <span
              role="status"
              data-connection-state={sseStatus}
              title={connectionWarning.label}
              aria-label={connectionWarning.label}
              className="inline-flex h-6 shrink-0 items-center gap-1.5 rounded-full border border-amber-500/30 bg-amber-500/10 px-2 text-[11px] font-medium text-amber-700 dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300"
            >
              <span
                aria-hidden="true"
                className={
                  sseStatus === "connecting"
                    ? "h-1.5 w-1.5 rounded-full bg-amber-500 animate-pulse dark:bg-amber-400"
                    : "h-1.5 w-1.5 rounded-full bg-rose-500 dark:bg-rose-400"
                }
              />
              <span className="hidden sm:inline">{connectionWarning.text}</span>
            </span>
            {!webReadOnly && sseStatus === "disconnected" ? (
              <button
                type="button"
                data-connection-report-bug
                onClick={() => openBugReport(buildSseDisconnectBugReportPrefill(sseError))}
                title={t("reportConnectionIssue")}
                className="inline-flex h-6 shrink-0 items-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]/70 px-2 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
              >
                {t("reportBugShort")}
              </button>
            ) : null}
          </div>
        ) : null}

        {!isSmallScreen ? (
          <div className="flex shrink-0 items-center justify-end gap-1" data-lcd-header-end>
            {workShortcuts}
          </div>
        ) : (
          workShortcuts
        )}
      </div>
      <div
        className="relative flex h-full shrink-0 items-center justify-end gap-1 md:gap-1.5"
        data-group-header-resources
      >
        <div
          ref={sidePanelControlsRef}
          className="flex shrink-0 items-center gap-0.5"
          data-group-side-panel-controls-host
        />
        {!webReadOnly && (
          <>
            <span
              aria-hidden="true"
              data-header-divider=""
              className="hidden h-3.5 w-px shrink-0 bg-[var(--glass-border-subtle)] @min-[760px]/group-header:block"
            />
            <div className="hidden shrink-0 @min-[760px]/group-header:block">
              <AppSettingsMenu
                key={selectedGroupId}
                theme={theme}
                textScale={textScale}
                onThemeChange={onThemeChange}
                onTextScaleChange={onTextScaleChange}
                canAccessAccount={canAccessAccount}
                accountLabel={accountLabel}
                canOpenSettings={Boolean(selectedGroupId) || canAccessAccount}
                onOpenAccount={onOpenAccount}
                onOpenSettings={onOpenSettings}
                onOpenConnectPhone={onOpenConnectPhone}
                onOpenBugReport={() => openModal("bugReport")}
                statusBarChoices={hostStatusAllowed}
              />
            </div>
            <IconButton
              type="button"
              variant="ghost"
              className="relative shrink-0 max-md:h-[40px] max-md:w-[40px] text-[var(--color-text-secondary)] @min-[760px]/group-header:hidden"
              onClick={onOpenMobileMenu}
              label={t("menu")}
              data-group-header-menu
            >
              <MoreIcon size={18} />
              {/* Below 440 px the Presentation key lives in this menu, so its mark does too. */}
              {presentationAttention && voiceKey ? (
                <span
                  data-status-dot="active"
                  className="absolute right-1.5 top-1.5 h-2 w-2 rounded-full bg-cyan-500 min-[440px]:hidden dark:bg-cyan-200"
                  aria-hidden="true"
                />
              ) : null}
            </IconButton>
          </>
        )}
      </div>
      {bugReportOpen && !webReadOnly ? (
        <Suspense fallback={null}>
          <BugReportModal
            isOpen={bugReportOpen}
            isDark={isDarkTheme}
            groupId={selectedGroupId || undefined}
            prefill={bugReportPrefill}
            onClose={() => closeModal("bugReport")}
          />
        </Suspense>
      ) : null}
    </header>
  );
}
