import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { FileText } from "lucide-react";
import { useTranslation } from "react-i18next";
import { AttachmentLightbox } from "../../components/messageBubble/AttachmentLightbox";
import { ClockIcon, EditIcon } from "../../components/Icons";
import { MobileSidebarKey } from "../../components/layout/MobileSidebarKey";
import { ProcessRecoveryDialog } from "../../components/modals/ProcessRecoveryDialog";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import { IconButton } from "../../components/ui/icon-button";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import { isAutoRecoveringAnalystDisconnect } from "../codexVoice/codexVoiceAttention";
import {
  ChetActivitySummary,
  ChetActivityToggle,
  CodexVoiceAnalystPane,
} from "../codexVoice/CodexVoiceConsolePanes";
import { codexVoiceAnalystReadinessProblem } from "../codexVoice/codexVoiceControllerText";
import { CodexVoiceSplitLayout } from "../codexVoice/CodexVoiceSplitLayout";
import type { useCodexVoiceAnalystSettings } from "../codexVoice/useCodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useGroupTerminalAvailable } from "../groupTerminal/groupTerminalAccess";
import { GroupTerminalTargetDialog } from "../groupTerminal/GroupTerminalTargetDialog";
import { ChetTimersPanel } from "../timers/ChetTimersPanel";
import { openTimerSettings } from "../timers/openTimerSettings";
import { structuredVoiceRuntimeLabel } from "../voice/voiceRuntimeOptions";
import type { TerminalInterrupt } from "../voice/NativeSessionTerminal";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import { useOrderedGroups } from "../../hooks/useOrderedGroups";
import { DEFAULT_CHET_CONTROL_KEY, useChetsStore } from "../../stores/useChetsStore";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import {
  chetPreviewPanelGroupId,
  hasDragTransferFiles,
  resolveChetLinkedGroups,
} from "./chetDraftAttachments";
import { ChetConversationPane } from "./ChetConversationPane";
import { ChetEditDialog } from "./ChetEditDialog";
import { ChetPersonalSidePanel, type ChetDrafts, type ChetPersonalTab } from "./ChetPersonalDialog";
import { ChetHead } from "./ChetHead";
import { ChetHeadActions, ChetUnattendedSwitch } from "./ChetHeadActions";
import { ChetImChannelsBadge } from "./ChetImChannelsBadge";
import { ChetLinkedGroupsPicker, ChetLinkedGroupsStrip } from "./ChetLinkedGroupsBar";
import { chetConfirmationGeneration } from "./chetLifecycle";
import { isChetNetworkError } from "./chetText";
import { ChetReadinessRows } from "./ChetReadinessRows";
import { useChetDomId, useChetName, useChetScope } from "./chetScope";
import type { ChetConversation } from "./useChetConversation";
import { useChetRestart } from "./useChetRestart";

type MobilePane = "conversation" | "analyst" | "timers" | "personal";
const VOICE_CONSOLE_SPLIT_MEDIA_QUERY = "(min-width: 1024px)";
const NOTICE_ROW_CLASS =
  "flex flex-none flex-wrap items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-4 py-2.5 sm:px-6";

export type ChetWorkspaceProps = {
  /** True when this Chet owns the main area; inactive instances still keep sidebar controls and edit dialog mounted. */
  isActive: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  controller: CodexVoiceSessionController;
  chet: ChetConversation;
  settingsForm: ReturnType<typeof useCodexVoiceAnalystSettings>;
  onSettingsActiveChange: (active: boolean) => void;
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  voiceMenuKey?: ReactNode;
  voiceStatusBar?: ReactNode;
  onLeave: () => void;
  onOpenGroup?: (groupId: string) => void;
  onOpenSource?: (groupId: string, eventId: string) => void;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
};

/**
 * Main-area Chet workspace presented at the same level as Working Groups instead of a modal.
 * Stopped Chets keep the dark translucent launch mask, while mounted sessions register sidebar actions.
 */
export function ChetWorkspace({
  isActive,
  isDark,
  isSmallScreen,
  controller,
  chet,
  settingsForm,
  onSettingsActiveChange,
  onOpenSidebar,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onLeave,
  onOpenGroup,
  onOpenSource,
  onOpenGroupTerminal,
}: ChetWorkspaceProps) {
  const { t } = useTranslation(["modals", "chat", "actors", "common"]);
  const [analystExpanded, setAnalystExpanded] = useState(false);
  /** The timers or personal panel takes the place of the activity pane, never a third column. */
  const [timersOpen, setTimersOpen] = useState(false);
  const [personalOpen, setPersonalOpen] = useState(false);
  const [interrupt, setInterrupt] = useState<TerminalInterrupt | null>(null);
  const [recoveryOwners, setRecoveryOwners] = useState<ProcessRecoveryOwner[] | null>(null);
  const [bringing, setBringing] = useState<string | null>(null);
  const [mobilePane, setMobilePane] = useState<MobilePane>("conversation");
  const [editing, setEditing] = useState(false);
  const [personalTab, setPersonalTab] = useState<ChetPersonalTab>("goals");
  const [personalDrafts, setPersonalDrafts] = useState<ChetDrafts>({});
  const [linkedPickerOrigin, setLinkedPickerOrigin] = useState<"header" | "strip" | null>(null);

  const further = useChetScope();
  const controlKey = further?.id ?? DEFAULT_CHET_CONTROL_KEY;
  const name = useChetName();
  const domId = useChetDomId();
  const terminalAvailable = useGroupTerminalAvailable();
  const orderedGroups = useOrderedGroups();
  const groupsLoaded = useGroupStore((state) => state.groupsLoaded);
  const groupDoc = useGroupStore((state) => state.groupDoc);
  const webReadOnly = useUIStore((state) => state.webReadOnly);
  const hasGroups = orderedGroups.length > 0;
  const linkedGroups = useMemo(
    () =>
      resolveChetLinkedGroups(chet.linkedGroups.groupIds, orderedGroups, groupDoc, groupsLoaded),
    [chet.linkedGroups.groupIds, groupDoc, groupsLoaded, orderedGroups],
  );
  const showHeaderLinkedPicker = linkedGroups.length === 0 || linkedPickerOrigin === "header";
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const refreshUnattended = useUnattendedStore((state) => state.refresh);
  const setControls = useChetsStore((state) => state.setControls);
  const clearControls = useChetsStore((state) => state.clearControls);

  const restart = useChetRestart(controller, chet);
  const openEditor = useCallback(() => setEditing(true), []);

  const handleNewSession = useCallback(() => {
    if (window.confirm(t("modals:codexVoiceNewAnalystConfirm"))) {
      void controller.startNewAnalyst();
    }
  }, [controller, t]);

  const handleStart = useCallback(() => {
    void chet.startChet();
  }, [chet]);

  const handleStop = useCallback(() => {
    void chet.stopChet();
  }, [chet]);

  // Register control handles for the sidebar menu so this Chet can be edited or controlled from any view.
  const startingNewSession = Boolean(controller.startingNewAnalyst);
  const lifecycleBusy = chet.lifecycleAction !== null || startingNewSession;
  const hasSession = Boolean(chet.status?.generation);
  const hasAnalyst = Boolean(controller.analyst);
  const restartRequired = Boolean(chet.status?.restart_required);
  useEffect(() => {
    setControls(controlKey, {
      lifecycle: chet.lifecycle,
      busy: lifecycleBusy,
      starting: chet.lifecycleAction === "start",
      stopping: chet.lifecycleAction === "stop",
      restarting: chet.lifecycleAction === "restart",
      startingNewSession,
      callEngaged: controller.isEngaged,
      restartRequired,
      analystWorking: controller.analystWorking,
      hasSession,
      hasAnalyst,
      start: handleStart,
      stop: handleStop,
      restart,
      newSession: handleNewSession,
      edit: openEditor,
    });
  }, [
    chet.lifecycle,
    chet.lifecycleAction,
    controlKey,
    controller.analystWorking,
    controller.isEngaged,
    handleNewSession,
    handleStart,
    handleStop,
    hasAnalyst,
    hasSession,
    lifecycleBusy,
    openEditor,
    restart,
    restartRequired,
    setControls,
    startingNewSession,
  ]);

  useEffect(() => () => clearControls(controlKey), [clearControls, controlKey]);

  useEffect(() => {
    if (isActive && !further) void refreshUnattended();
  }, [further, isActive, refreshUnattended]);

  const savedNotice = settingsForm.saved;
  const clearLifecycleFeedback = chet.clearLifecycleFeedback;
  useEffect(() => {
    if (savedNotice) clearLifecycleFeedback();
  }, [savedNotice, clearLifecycleFeedback]);

  const [splitLayout, setSplitLayout] = useState(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return !isSmallScreen;
    }
    return window.matchMedia(VOICE_CONSOLE_SPLIT_MEDIA_QUERY).matches;
  });

  useEffect(() => {
    if (typeof window.matchMedia !== "function") return undefined;
    const query = window.matchMedia(VOICE_CONSOLE_SPLIT_MEDIA_QUERY);
    const update = () => setSplitLayout(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);

  const confirmation = chetConfirmationGeneration(chet.status);
  useEffect(() => {
    if (!isActive || !confirmation) return;
    if (splitLayout) {
      setTimersOpen(false);
      setPersonalOpen(false);
      setAnalystExpanded(true);
    } else setMobilePane("analyst");
  }, [confirmation, isActive, splitLayout]);

  const openTerminal =
    onOpenGroupTerminal && terminalAvailable && hasGroups
      ? (groupId: string, command: string) =>
          onOpenGroupTerminal(groupId, command, () => {
            setBringing(null);
            onLeave();
          })
      : undefined;
  const bringToTerminal = openTerminal
    ? (command: string, groupId: string | null) => {
        const listed =
          !!groupId && useGroupStore.getState().groups.some((group) => group.group_id === groupId);
        if (groupId && listed) openTerminal(groupId, command);
        else setBringing(command);
      }
    : undefined;

  const analyst = controller.analyst;
  const autoRecoveringDisconnect = isAutoRecoveringAnalystDisconnect(analyst);
  const analystPhase = analyst
    ? t(`codexVoiceAnalystPhase.${autoRecoveringDisconnect ? "disconnected" : analyst.phase}`)
    : "";
  const runningRuntime =
    chet.status?.runtime ||
    (analyst?.runtime && analyst.generation === chet.status?.generation ? analyst.runtime : "");
  const runningRuntimeLabel = runningRuntime
    ? structuredVoiceRuntimeLabel(runningRuntime, "chet")
    : "";
  const attentionCount = analyst?.permissions?.length || 0;
  // Chet 已全面走后台结构化/ACP，平时不再展示右上角终端/工作过程切换入口；
  // 仅当需要 Claude 目录信任一次性确认或权限审批时才按需露出并自动收口。
  const showActivityPanelControl = Boolean(confirmation) || attentionCount > 0;
  const effectiveAnalystExpanded = showActivityPanelControl && analystExpanded;
  const effectiveMobilePane: MobilePane =
    !showActivityPanelControl && mobilePane === "analyst" ? "conversation" : mobilePane;
  const analystVisible =
    isActive && (splitLayout ? effectiveAnalystExpanded : effectiveMobilePane === "analyst");
  const timersShown = isActive && (splitLayout ? timersOpen : effectiveMobilePane === "timers");
  const personalShown =
    isActive && (splitLayout ? personalOpen : effectiveMobilePane === "personal");
  const personalSecretFile = chet.personal.data?.files.find((file) => file.has_secret);
  const personalRefused = chet.personal.data?.changes[0]?.origin === "refused";
  const personalAttention = Boolean(personalSecretFile) || personalRefused;
  const openPersonalSidePanel = useCallback(
    (tab?: ChetPersonalTab) => {
      const targetTab: ChetPersonalTab =
        tab ??
        (personalSecretFile ? personalSecretFile.file : personalRefused ? "changes" : personalTab);
      setPersonalTab(targetTab);
      if (splitLayout) {
        setTimersOpen(false);
        setAnalystExpanded(false);
        setPersonalOpen(true);
      } else {
        setMobilePane("personal");
      }
    },
    [personalRefused, personalSecretFile, personalTab, splitLayout],
  );
  const terminalVisible = analystVisible && Boolean(analyst?.structured || analyst?.tui_ready);
  const analystProblem = codexVoiceAnalystReadinessProblem(t, controller.readiness);
  const showReadiness = Boolean(analystProblem) && analystProblem !== controller.analystError;
  const openImChannelSettings = (groupId: string) => {
    if (groupId) useGroupStore.getState().setSelectedGroupId(groupId);
    onLeave();
    openSettingsTarget({ scope: "group", tab: "im", imSection: "authorized" });
  };
  const analystErrorText =
    analyst?.phase === "needs_attention" && !autoRecoveringDisconnect
      ? analyst.last_error || controller.analystWarning
      : "";
  const analystNeedsLook =
    Boolean(confirmation) ||
    Boolean(analystProblem) ||
    attentionCount > 0 ||
    Boolean(analystErrorText);

  const activeInterrupt =
    !confirmation &&
    terminalVisible &&
    interrupt &&
    interrupt.generation === chet.status?.generation &&
    !chet.status.restart_required
      ? interrupt.sendInterrupt
      : undefined;

  const hasNetworkReadError = Boolean(
    (controller.refreshError && !controller.owned) ||
    (chet.historyError && isChetNetworkError("", chet.historyError)) ||
    (chet.statusError && isChetNetworkError(chet.statusError.code, chet.statusError.message)),
  );

  const openSource = onOpenSource
    ? (groupId: string, eventId: string) => {
        onLeave();
        onOpenSource(groupId, eventId);
      }
    : undefined;

  return (
    <>
      {isActive ? (
        <div
          className="flex h-full min-h-0 flex-1 flex-col overflow-hidden bg-[var(--color-bg-primary)] md:bg-transparent"
          data-chet-workspace={further?.id ?? "default"}
          data-workspace-drop
          onDragEnter={(event) => {
            if (!hasDragTransferFiles(event.dataTransfer)) return;
            event.preventDefault();
          }}
          onDragOver={(event) => {
            if (!hasDragTransferFiles(event.dataTransfer)) return;
            event.preventDefault();
            // Reject drops outside the active drop-enabled conversation pane without navigating.
            if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
          }}
          onDrop={(event) => {
            if (!hasDragTransferFiles(event.dataTransfer)) return;
            event.preventDefault();
          }}
        >
          {/* Header matching AppHeader height, identity layout, and status menu. */}
          <header className="@container/chet-header flex h-12 shrink-0 items-center justify-between gap-2 border-b border-[var(--glass-border-subtle)] px-3 md:h-10 sm:px-4">
            <div className="flex min-w-0 flex-1 items-center gap-1.5 md:gap-2 @container/chetTitle">
              <MobileSidebarKey onOpenSidebar={onOpenSidebar} chetAttention={chetAttention} />
              {voiceMenuKey}
              <ChetHead
                size={isSmallScreen ? 16 : 32}
                working={chet.working || controller.analystWorking}
                className="shrink-0 max-[350px]:hidden md:h-7 md:w-7"
              />
              <h1
                id={domId("codex-voice-analyst-title")}
                className="min-w-0 truncate text-sm font-semibold leading-tight text-[var(--color-text-primary)]"
              >
                {name}
              </h1>
              {!isSmallScreen ? (
                <IconButton
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="shrink-0 text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                  onClick={openEditor}
                  label={t("modals:chet.edit.menu")}
                  data-chet-header-edit
                >
                  <EditIcon size={15} strokeWidth={1.35} aria-hidden="true" />
                </IconButton>
              ) : null}
              <ChetHeadActions
                controller={controller}
                chet={chet}
                onEdit={isSmallScreen ? openEditor : undefined}
              />
              <ChetImChannelsBadge
                channels={chet.status?.im_channels || []}
                onOpenSettings={openImChannelSettings}
                onRetried={() => void controller.refresh()}
              />
              {splitLayout ? (
                <ChetActivitySummary
                  controller={controller}
                  analystPhase={analystPhase}
                  notReady={Boolean(analystProblem)}
                  attentionCount={attentionCount}
                  expanded={effectiveAnalystExpanded}
                  lifecycle={chet.lifecycle}
                />
              ) : null}
            </div>

            <div className="flex shrink-0 items-center gap-1.5">
              {showHeaderLinkedPicker ? (
                <ChetLinkedGroupsPicker
                  open={linkedPickerOrigin === "header"}
                  onOpenChange={(nextOpen) => setLinkedPickerOrigin(nextOpen ? "header" : null)}
                  linkedGroups={linkedGroups}
                  saving={chet.linkedGroups.saving}
                  disabled={webReadOnly || chet.linkedGroups.loadState !== "ready"}
                  compact={isSmallScreen}
                  onToggle={chet.linkedGroups.toggleGroup}
                />
              ) : null}
              {further ? null : <ChetUnattendedSwitch />}
              {splitLayout ? (
                <>
                  <span
                    aria-hidden="true"
                    className="mx-0.5 h-3.5 w-px shrink-0 bg-[var(--glass-border-subtle)]"
                  />
                  <IconButton
                    type="button"
                    variant="ghost"
                    size="sm"
                    data-chet-timers-toggle
                    aria-expanded={timersOpen}
                    aria-controls={domId("chet-timers")}
                    className={
                      timersOpen
                        ? "bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)]"
                        : "text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
                    }
                    label={t(timersOpen ? "chat:timers.close" : "chat:timers.open")}
                    onClick={() => {
                      setAnalystExpanded(false);
                      setPersonalOpen(false);
                      setTimersOpen((open) => !open);
                    }}
                  >
                    <ClockIcon size={17} aria-hidden="true" />
                  </IconButton>
                  <IconButton
                    type="button"
                    variant="ghost"
                    size="sm"
                    data-chet-personal-toggle
                    aria-expanded={personalOpen}
                    aria-controls={domId("chet-personal")}
                    className={
                      personalOpen
                        ? "relative bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)]"
                        : "relative text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
                    }
                    label={t("modals:chet.personal.title", { name })}
                    onClick={() => {
                      if (personalOpen) {
                        setPersonalOpen(false);
                      } else {
                        openPersonalSidePanel();
                      }
                    }}
                  >
                    <FileText size={16} aria-hidden="true" />
                    {personalAttention && !personalOpen ? (
                      <span
                        aria-hidden="true"
                        data-status-dot="attention"
                        className="absolute top-1.5 right-1.5 h-1.5 w-1.5 rounded-full bg-amber-500"
                      />
                    ) : null}
                  </IconButton>
                  {showActivityPanelControl ? (
                    <ChetActivityToggle
                      controller={controller}
                      analystPhase={analystPhase}
                      notReady={Boolean(analystProblem)}
                      attentionCount={attentionCount}
                      expanded={effectiveAnalystExpanded}
                      onToggle={() => {
                        setTimersOpen(false);
                        setPersonalOpen(false);
                        setAnalystExpanded((expanded) => !expanded);
                      }}
                      lifecycle={chet.lifecycle}
                    />
                  ) : null}
                </>
              ) : null}
            </div>
          </header>

          {voiceStatusBar}

          <ChetLinkedGroupsStrip
            linkedGroups={linkedGroups}
            loadState={chet.linkedGroups.loadState}
            saving={chet.linkedGroups.saving}
            error={chet.linkedGroups.error}
            pickerOpen={linkedPickerOrigin === "strip"}
            onPickerOpenChange={(nextOpen) => setLinkedPickerOrigin(nextOpen ? "strip" : null)}
            onToggleGroup={chet.linkedGroups.toggleGroup}
            onOpenGroup={onOpenGroup}
            onRemove={chet.linkedGroups.removeGroup}
            onRetryLoad={() => void chet.linkedGroups.refresh()}
            onDismissError={chet.linkedGroups.clearError}
          />

          <div className="relative flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto">
            {hasNetworkReadError ? (
              <div data-codex-voice-status-read className={NOTICE_ROW_CLASS} role="status">
                <SettingsNotice tone="warning" className="flex-1 basis-60 break-words">
                  {controller.refreshError &&
                  controller.refreshError !== t("codexVoiceStatusStale") &&
                  !isChetNetworkError("", controller.refreshError)
                    ? controller.refreshError
                    : t("codexVoiceStatusStaleLabel")}
                </SettingsNotice>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  data-lcd-key
                  disabled={controller.checking}
                  onClick={() => void controller.refresh()}
                >
                  {t("common:retry")}
                </Button>
              </div>
            ) : null}

            {controller.analystError ? (
              <div className={NOTICE_ROW_CLASS} role="alert">
                <SettingsNotice tone="error" role={null} className="flex-1 basis-60 break-words">
                  {controller.analystError}
                </SettingsNotice>
                <div className="flex max-w-full shrink-0 flex-wrap items-center gap-2">
                  {analystProblem && !showReadiness ? (
                    <Button type="button" variant="secondary" size="sm" onClick={openEditor}>
                      {t("codexVoiceOpenSettings")}
                    </Button>
                  ) : null}
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    data-lcd-key
                    onClick={controller.clearAnalystError}
                  >
                    {t("codexVoiceDismissError")}
                  </Button>
                </div>
              </div>
            ) : null}

            {chet.status?.restart_required ? (
              <div className={NOTICE_ROW_CLASS} data-chet-restart-required>
                <SettingsNotice tone="warning" className="flex-1 basis-60 break-words">
                  {t("chet.restartRequired.notice", {
                    runtime: runningRuntimeLabel || t("chet.restartRequired.unknownRuntime"),
                  })}
                </SettingsNotice>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={
                    chet.lifecycleAction !== null ||
                    controller.isEngaged ||
                    !chet.status?.generation
                  }
                  title={controller.isEngaged ? t("chet.callHoldsChet") : undefined}
                  onClick={restart}
                >
                  {chet.lifecycleAction === "restart" ? t("chet.restarting") : t("actors:relaunch")}
                </Button>
              </div>
            ) : null}

            {chet.restartOutcome ? (
              <div className={NOTICE_ROW_CLASS} role="status" data-chet-restarted>
                <SettingsNotice role={null} className="flex-1 basis-60 break-words">
                  {t(
                    chet.restartOutcome.discarded_work
                      ? "chet.restarted.discarded"
                      : chet.restartOutcome.started_new_session
                        ? "chet.restarted.newSession"
                        : "chet.restarted.sameSession",
                  )}
                </SettingsNotice>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  data-lcd-key
                  onClick={chet.clearLifecycleFeedback}
                >
                  {t("codexVoiceDismissError")}
                </Button>
              </div>
            ) : null}

            {showReadiness ? (
              <div
                data-codex-voice-readiness
                className="flex flex-none flex-wrap items-start gap-x-4 gap-y-2 border-b border-[var(--glass-border-subtle)] px-4 py-2.5 text-sm sm:px-6"
              >
                <ChetReadinessRows analystProblem={analystProblem} />
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  data-lcd-key
                  disabled={controller.checking}
                  onClick={() => void controller.refresh()}
                >
                  {t("settings:voiceSettings.refresh")}
                </Button>
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  className="flex-none"
                  onClick={openEditor}
                >
                  {t("codexVoiceOpenSettings")}
                </Button>
              </div>
            ) : null}

            <div className="flex min-h-0 flex-1 flex-col" data-codex-voice-console="true">
              {!splitLayout ? (
                <UnderlineTabs
                  className="flex-none"
                  ariaLabel={name}
                  fill
                  tabs={(showActivityPanelControl
                    ? (["conversation", "analyst", "timers", "personal"] as const)
                    : (["conversation", "timers", "personal"] as const)
                  ).map((pane) => {
                    const marked =
                      (pane === "analyst" &&
                        analystNeedsLook &&
                        effectiveMobilePane !== "analyst") ||
                      (pane === "personal" &&
                        personalAttention &&
                        effectiveMobilePane !== "personal");
                    return {
                      id: pane,
                      panelId:
                        pane === "conversation"
                          ? domId("codex-voice-conversation-pane")
                          : pane === "analyst"
                            ? domId("codex-voice-analyst-pane")
                            : pane === "timers"
                              ? domId("chet-timers")
                              : domId("chet-personal"),
                      label: (
                        <span className="inline-flex items-center justify-center gap-1.5">
                          {pane === "timers"
                            ? t("chat:timers.title")
                            : pane === "personal"
                              ? `${t("modals:chet.personal.tabs.goals")}·${t("modals:chet.personal.tabs.memory")}`
                              : t(pane === "conversation" ? "chet.conversation" : "chet.activity")}
                          {marked ? (
                            <>
                              <span
                                data-codex-voice-analyst-dot
                                data-status-dot="attention"
                                className="h-1.5 w-1.5 rounded-full bg-amber-500"
                                aria-hidden="true"
                              />
                              <span className="sr-only"> · {t("codexVoiceAnalystHasUpdates")}</span>
                            </>
                          ) : null}
                        </span>
                      ),
                    };
                  })}
                  activeId={effectiveMobilePane}
                  onChange={(pane) => setMobilePane(pane as typeof mobilePane)}
                />
              ) : null}

              <div className="flex min-h-0 min-w-0 flex-1">
                <div
                  className={
                    (timersShown || personalShown) && !splitLayout
                      ? "hidden"
                      : "flex min-h-0 min-w-0 flex-1"
                  }
                >
                  <CodexVoiceSplitLayout
                    enabled={splitLayout && effectiveAnalystExpanded}
                    active={isActive}
                    conversation={
                      <ChetConversationPane
                        controller={controller}
                        chet={chet}
                        isDark={isDark}
                        visible={splitLayout || effectiveMobilePane === "conversation"}
                        desktopActivity={
                          splitLayout ? (effectiveAnalystExpanded ? "open" : "closed") : undefined
                        }
                        activityError={
                          !analystVisible && analystErrorText !== controller.analystError
                            ? analystErrorText
                            : undefined
                        }
                        suppressNetworkReadErrors={hasNetworkReadError}
                        linkedGroupIds={linkedGroups.map((group) => group.group_id)}
                        onReviewRecovery={setRecoveryOwners}
                        onOpenGroup={onOpenGroup}
                        onOpenGroupMessage={openSource}
                        onBringToTerminal={bringToTerminal}
                      />
                    }
                    analyst={
                      <CodexVoiceAnalystPane
                        controller={controller}
                        analystPhase={analystPhase}
                        visible={analystVisible}
                        terminalVisible={terminalVisible}
                        onInterruptChange={setInterrupt}
                        interrupt={activeInterrupt}
                        isDark={isDark}
                        notReady={Boolean(analystProblem)}
                        chet={chet}
                        onEdit={openEditor}
                      />
                    }
                  />
                </div>
                {timersShown ? (
                  <div
                    className={
                      splitLayout
                        ? "flex min-h-0 w-[360px] shrink-0 flex-col border-l border-[var(--glass-border-subtle)]"
                        : "flex min-h-0 min-w-0 flex-1 flex-col"
                    }
                  >
                    <ChetTimersPanel
                      id={domId("chet-timers")}
                      groups={linkedGroups.length ? linkedGroups : orderedGroups}
                      personal={chet.personal}
                      onOpenGroupTimers={(groupId) => {
                        onLeave();
                        openTimerSettings(groupId);
                      }}
                      onClose={splitLayout ? () => setTimersOpen(false) : undefined}
                    />
                  </div>
                ) : null}
                {personalShown ? (
                  <div
                    className={
                      splitLayout
                        ? "flex min-h-0 w-[360px] shrink-0 flex-col border-l border-[var(--glass-border-subtle)]"
                        : "flex min-h-0 min-w-0 flex-1 flex-col"
                    }
                  >
                    <ChetPersonalSidePanel
                      id={domId("chet-personal")}
                      personal={chet.personal}
                      tab={personalTab}
                      onTab={setPersonalTab}
                      drafts={personalDrafts}
                      onDrafts={setPersonalDrafts}
                      onClose={splitLayout ? () => setPersonalOpen(false) : undefined}
                    />
                  </div>
                ) : null}
              </div>
            </div>
          </div>

          <AttachmentLightbox
            groupId={chetPreviewPanelGroupId(further?.id)}
            isDark={isDark}
            canOpenInPanel={false}
          />
        </div>
      ) : null}

      <ChetEditDialog
        isOpen={editing}
        isDark={isDark}
        form={settingsForm}
        controller={controller}
        status={chet.status}
        onActiveChange={onSettingsActiveChange}
        onClose={() => setEditing(false)}
        onDeleted={() => {
          setEditing(false);
          if (isActive) onLeave();
        }}
      />
      <ProcessRecoveryDialog
        isOpen={recoveryOwners !== null}
        owners={recoveryOwners || []}
        isDark={isDark}
        onClose={() => setRecoveryOwners(null)}
      />
      {bringing !== null && openTerminal ? (
        <GroupTerminalTargetDialog
          command={bringing}
          isDark={isDark}
          onCancel={() => setBringing(null)}
          onChoose={(groupId) => openTerminal(groupId, bringing)}
        />
      ) : null}
    </>
  );
}
