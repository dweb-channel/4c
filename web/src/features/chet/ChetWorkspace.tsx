import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { AttachmentLightbox } from "../../components/messageBubble/AttachmentLightbox";
import { EditIcon } from "../../components/Icons";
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
import { ChetFocusBar, type ChetPersonalTab } from "./ChetFocusBar";
import { ChetPersonalDialog } from "./ChetPersonalDialog";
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

type MobilePane = "conversation" | "analyst";
const VOICE_CONSOLE_SPLIT_MEDIA_QUERY = "(min-width: 1024px)";
const NOTICE_ROW_CLASS =
  "flex flex-none flex-wrap items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-4 py-2.5 sm:px-6";

function analystResultSignature(analyst: CodexVoiceSessionController["analyst"]): string {
  if (!analyst) return "";
  const completed = (analyst.manual_tasks || []).filter((task) => task.result).length;
  return `${analyst.generation}\n${completed}\n${analyst.last_result}`;
}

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
  const [interrupt, setInterrupt] = useState<TerminalInterrupt | null>(null);
  const [recoveryOwners, setRecoveryOwners] = useState<ProcessRecoveryOwner[] | null>(null);
  const [bringing, setBringing] = useState<string | null>(null);
  const [mobilePane, setMobilePane] = useState<MobilePane>("conversation");
  const [editing, setEditing] = useState(false);
  const [personalTab, setPersonalTab] = useState<ChetPersonalTab | null>(null);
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
    if (splitLayout) setAnalystExpanded(true);
    else setMobilePane("analyst");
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
  const analystVisible = isActive && (splitLayout ? analystExpanded : mobilePane === "analyst");
  const terminalVisible = analystVisible && Boolean(analyst?.structured || analyst?.tui_ready);
  const analystProblem = codexVoiceAnalystReadinessProblem(t, controller.readiness);
  const showReadiness = Boolean(analystProblem) && analystProblem !== controller.analystError;
  const openImChannelSettings = (groupId: string) => {
    if (groupId) useGroupStore.getState().setSelectedGroupId(groupId);
    onLeave();
    openSettingsTarget({ scope: "group", tab: "im", imSection: "authorized" });
  };
  const attentionCount = analyst?.permissions?.length || 0;
  const analystErrorText =
    analyst?.phase === "needs_attention" && !autoRecoveringDisconnect
      ? analyst.last_error || controller.analystWarning
      : "";
  const resultSignature = analystResultSignature(analyst);
  const [seenResultSignature, setSeenResultSignature] = useState(resultSignature);
  if (analystVisible && seenResultSignature !== resultSignature) {
    setSeenResultSignature(resultSignature);
  }
  const hasNewResult =
    !analystVisible &&
    Boolean(analyst?.last_result || analyst?.manual_tasks?.length) &&
    resultSignature !== seenResultSignature;
  const analystNeedsLook =
    Boolean(confirmation) ||
    Boolean(analystProblem) ||
    attentionCount > 0 ||
    Boolean(analystErrorText) ||
    hasNewResult;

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
                  hasNewResult={hasNewResult}
                  expanded={analystExpanded}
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
                  <ChetActivityToggle
                    controller={controller}
                    analystPhase={analystPhase}
                    notReady={Boolean(analystProblem)}
                    attentionCount={attentionCount}
                    hasNewResult={hasNewResult}
                    expanded={analystExpanded}
                    onToggle={() => setAnalystExpanded((expanded) => !expanded)}
                    lifecycle={chet.lifecycle}
                  />
                </>
              ) : null}
            </div>
          </header>

          {voiceStatusBar}

          <ChetFocusBar personal={chet.personal} onOpen={setPersonalTab} />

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
                  tabs={(["conversation", "analyst"] as const).map((pane) => {
                    const marked =
                      pane === "analyst" && analystNeedsLook && mobilePane !== "analyst";
                    return {
                      id: pane,
                      panelId:
                        pane === "conversation"
                          ? domId("codex-voice-conversation-pane")
                          : domId("codex-voice-analyst-pane"),
                      label: (
                        <span className="inline-flex items-center justify-center gap-1.5">
                          {t(pane === "conversation" ? "chet.conversation" : "chet.activity")}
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
                  activeId={mobilePane}
                  onChange={(pane) => setMobilePane(pane as typeof mobilePane)}
                />
              ) : null}

              <CodexVoiceSplitLayout
                enabled={splitLayout && analystExpanded}
                active={isActive}
                conversation={
                  <ChetConversationPane
                    controller={controller}
                    chet={chet}
                    isDark={isDark}
                    visible={splitLayout || mobilePane === "conversation"}
                    desktopActivity={
                      splitLayout ? (analystExpanded ? "open" : "closed") : undefined
                    }
                    activityError={
                      splitLayout &&
                      !analystExpanded &&
                      analystErrorText !== controller.analystError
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
      <ChetPersonalDialog
        personal={chet.personal}
        tab={isActive ? personalTab : null}
        isDark={isDark}
        onTab={setPersonalTab}
        onClose={() => setPersonalTab(null)}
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
