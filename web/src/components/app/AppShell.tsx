import { requestWorkspaceNavigation } from "../../stores/workspaceNavigation";
import { canOpenExistingSessions } from "../../features/connect/existingSessionsAccess";
import { WorkspaceNavigationDialog } from "../workspace/WorkspaceNavigationDialog";
import { useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import { ErrorBoundary } from "../ErrorBoundary";
import { AppHeader } from "../layout/AppHeader";
import { AppStatusBar } from "../layout/AppStatusBar";
import { GroupConnectionsControl } from "../../features/connect/GroupConnectionsControl";
import { useModalStore } from "../../stores/useModalStore";
import { GroupSidebar } from "../layout/GroupSidebar";
import { HostStatusLine } from "../../features/hostStatus/HostStatusLine";
import { GlobalUsageBar } from "../../features/usageBar/GlobalUsageBar";
import type { GroupControl } from "../../utils/groupControls";
import { ChetWorkspaceHost } from "../../features/chet/ChetWorkspaceHost";
import { CodexVoiceOverlays } from "../../features/codexVoice/CodexVoiceShellSurfaces";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import { useVoiceViewedMessages } from "../../features/codexVoice/useVoiceViewedMessages";
import { useUIStore } from "../../stores";
import { PendingInbox } from "../../features/pendingReplies/PendingInbox";
import { useVisiblePendingSummary } from "../../features/pendingReplies/useVisiblePendingSummary";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { ActorTab } from "../../pages/ActorTab";
import { ChatTab } from "../../pages/chat";
import type {
  Actor,
  GroupContext,
  GroupDoc,
  GroupMeta,
  GroupRuntimeStatus,
  TextScale,
} from "../../types";
import {
  getSidebarWidthCssValue,
  SIDEBAR_COLLAPSED_WIDTH,
  groupMessagesVisible,
} from "../../stores/useUIStore";
import type { ComposerMentionKind } from "../../pages/chat/chatMentionSuggestions";
import type { ConnectWorkbench } from "../../features/connect/useConnectWorkbench";
type AppShellProps = {
  codexVoice: CodexVoiceShellState;
  connectEmbedded?: boolean;
  connect?: ConnectWorkbench;
  remoteWorkspace?: React.ReactNode;
  canUseVoice?: boolean;
  chetAttention?: boolean;
  voiceMenuKey?: React.ReactNode;
  voiceStatusBar?: React.ReactNode;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
  /** Opens a message in its Group's conversation, as a notification does. */
  onOpenMessage?: (groupId: string, eventId: string) => void;
  orderedGroups: GroupMeta[];
  archivedGroupIds: string[];
  selectedGroupId: string;
  groupDoc: GroupDoc | null;
  groupContext: GroupContext | null;
  actors: Actor[];
  runtimeActors: Actor[];
  recipientActors: Actor[];
  recipientActorsBusy: boolean;
  destGroupScopeLabel: string;
  busy: string;
  isTransitioning: boolean;
  sidebarOpen: boolean;
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  isDark: boolean;
  isSmallScreen: boolean;
  webReadOnly: boolean;
  selectedGroupRunning: boolean | null;
  selectedGroupRuntimeStatus: GroupRuntimeStatus | null;
  selectedGroupActorsHydrating: boolean;
  selectedGroupActorStatusProvisional: boolean;
  theme: "light" | "dark" | "system";
  textScale: TextScale;
  sseStatus: "connected" | "connecting" | "disconnected";
  groupLabelById: Record<string, string>;
  mentionFilter?: string;
  mentionKind?: ComposerMentionKind;
  mentionActorScope?: "selected" | "destination";
  showMentionMenu: boolean;
  composerRef: React.RefObject<HTMLTextAreaElement | null>;
  fileInputRef: React.RefObject<HTMLInputElement | null>;
  eventContainerRef: React.MutableRefObject<HTMLDivElement | null>;
  contentRef: React.MutableRefObject<HTMLDivElement | null>;
  chatAtBottomRef: React.MutableRefObject<boolean>;
  onThemeChange: (theme: "light" | "dark" | "system") => void;
  onTextScaleChange: (scale: TextScale) => void;
  onSelectGroup: (groupId: string) => void;
  onWarmGroup: (groupId: string) => void;
  onCreateGroup: (() => void) | undefined;
  onJoinGroup?: () => void;
  onCloseSidebar: () => void;
  onToggleSidebar: () => void;
  onResizeSidebar: (width: number) => void;
  onReorderGroupsInSection: (
    section: "working" | "archived",
    fromIndex: number,
    toIndex: number,
  ) => void;
  onArchiveGroup: (groupId: string) => void;
  onRestoreGroup: (groupId: string) => void;
  onControlGroup: (groupId: string, control: GroupControl) => void;
  onDeleteGroup: (groupId: string) => void;
  onOpenSidebar: () => void;
  onOpenGroupEdit: ((groupId?: string) => void) | undefined;
  onOpenSearch: () => void;
  searchOpen?: boolean;
  onOpenContext: () => void;
  onStartGroup: () => void;
  onOpenSettings: () => void;
  onOpenConnectPhone?: () => void;
  canAccessAccount: boolean;
  /** This viewer may read the CCCC host: a confirmed administrator of the private Web. */
  hostStatusAllowed: boolean;
  accountLabel?: string | null;
  onOpenAccount: () => void;
  onOpenMobileMenu: () => void;
  appendComposerFiles: (files: File[]) => void;
  setMentionFilter: React.Dispatch<React.SetStateAction<string>>;
  setMentionKind: React.Dispatch<React.SetStateAction<ComposerMentionKind>>;
  setMentionActorScope: React.Dispatch<React.SetStateAction<"selected" | "destination">>;
  setMentionTargetGroupId: React.Dispatch<React.SetStateAction<string>>;
  setShowMentionMenu: React.Dispatch<React.SetStateAction<boolean>>;
  getTermEpoch: (actorId: string) => number;
  onToggleActorEnabled: (actor: Actor, isRunning?: boolean) => void;
  onRelaunchActor: (actor: Actor) => void;
  onNewActorSession: (actor: Actor) => void;
  onEditActor: (actor: Actor) => void;
  onRemoveActor: (actor: Actor) => void;
  onOpenActorInbox: (actor: Actor) => void;
  onRefreshActors: () => void;
  onTouchStart: (event: React.TouchEvent) => void;
  onTouchEnd: (event: React.TouchEvent) => void;
};

export function AppShell({
  codexVoice,
  connectEmbedded = false,
  connect,
  remoteWorkspace,
  canUseVoice = false,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onOpenGroupTerminal,
  onOpenMessage,
  orderedGroups,
  archivedGroupIds,
  selectedGroupId,
  groupDoc,
  groupContext,
  actors,
  runtimeActors,
  recipientActors,
  recipientActorsBusy,
  destGroupScopeLabel,
  busy,
  isTransitioning,
  sidebarOpen,
  sidebarCollapsed,
  sidebarWidth,
  isDark,
  isSmallScreen,
  webReadOnly,
  selectedGroupRunning,
  selectedGroupRuntimeStatus,
  selectedGroupActorsHydrating,
  selectedGroupActorStatusProvisional,
  theme,
  textScale,
  sseStatus,
  groupLabelById,
  mentionFilter,
  mentionKind,
  mentionActorScope,
  showMentionMenu,
  composerRef,
  fileInputRef,
  eventContainerRef,
  contentRef,
  chatAtBottomRef,
  onThemeChange,
  onTextScaleChange,
  onSelectGroup,
  onWarmGroup,
  onCreateGroup,
  onJoinGroup,
  onCloseSidebar,
  onToggleSidebar,
  onResizeSidebar,
  onReorderGroupsInSection,
  onArchiveGroup,
  onRestoreGroup,
  onControlGroup,
  onDeleteGroup,
  onOpenSidebar,
  onOpenGroupEdit,
  onOpenSearch,
  searchOpen,
  onOpenContext,
  onStartGroup,
  onOpenSettings,
  onOpenConnectPhone,
  canAccessAccount,
  hostStatusAllowed,
  accountLabel,
  onOpenAccount,
  onOpenMobileMenu,
  appendComposerFiles,
  setMentionFilter,
  setMentionKind,
  setMentionActorScope,
  setMentionTargetGroupId,
  setShowMentionMenu,
  getTermEpoch,
  onToggleActorEnabled,
  onRelaunchActor,
  onNewActorSession,
  onEditActor,
  onRemoveActor,
  onOpenActorInbox,
  onRefreshActors,
  onTouchStart,
  onTouchEnd,
}: AppShellProps) {
  const shellStyle = {
    "--sidebar-width": sidebarCollapsed
      ? `${SIDEBAR_COLLAPSED_WIDTH}px`
      : getSidebarWidthCssValue(sidebarWidth),
  } as CSSProperties;
  const setGroupConnections = useModalStore((state) => state.setGroupConnections);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const [workControlsHost, setWorkControlsHost] = useState<HTMLDivElement | null>(null);
  const [sidePanelControlsHost, setSidePanelControlsHost] = useState<HTMLDivElement | null>(null);
  const [mobileReadingHidden, setMobileReadingHidden] = useState(false);
  const [mobileReadingOverlay, setMobileReadingOverlay] = useState(false);
  const messagesVisible = useUIStore((state) => groupMessagesVisible(selectedGroupId, state));
  // The list of every Group's requests takes the workspace's place, like a remote Group, while
  // the Group behind it stays loaded so that returning to it keeps its view.
  const pendingInboxOpen = useUIStore((state) => state.pendingInboxOpen);
  const visiblePending = useVisiblePendingSummary();
  const inboxShown = pendingInboxOpen && !!visiblePending && !remoteWorkspace && !connectEmbedded;
  const chetShown =
    canUseVoice && codexVoice.chetPanelOpen && !remoteWorkspace && !inboxShown && !connectEmbedded;
  const workspaceReplaced = Boolean(remoteWorkspace) || inboxShown || chetShown;
  // Messages arriving behind the list or Chet workspace are not seen, so they still count as unread.
  useChatObscuringView(inboxShown || chetShown);
  useEffect(() => {
    // Ends the visit when the list cannot show: a remote Group, no access, indicators off.
    if (pendingInboxOpen && !inboxShown) useUIStore.getState().setPendingInboxOpen(false);
  }, [inboxShown, pendingInboxOpen]);
  useEffect(() => {
    // Close Chet when a remote Connect workspace takes over so sidebar selection and unread state stay accurate.
    if (remoteWorkspace && codexVoice.chetPanelOpen) {
      codexVoice.closeDetails?.({ history: "replace", groupId: selectedGroupId });
    }
  }, [codexVoice, remoteWorkspace, selectedGroupId]);
  const openPendingInbox = useCallback(() => {
    requestWorkspaceNavigation(() => {
      connect?.selectLocal();
      codexVoice.closeDetails?.({ history: "push", groupId: selectedGroupId });
      useUIStore.getState().setPendingInboxOpen(true);
      visiblePending?.refresh();
      onCloseSidebar();
    });
  }, [codexVoice, connect, onCloseSidebar, selectedGroupId, visiblePending]);
  const openChetWorkspace = useCallback(
    (chetId: string | null) => {
      const normalized = chetId ? String(chetId).trim() || null : null;
      // Clicking the already-selected Chet row is a no-op and does not close the workspace.
      if (chetShown && normalized === (codexVoice.openFurtherId ?? null)) return;
      requestWorkspaceNavigation(() => {
        connect?.selectLocal();
        useUIStore.getState().setPendingInboxOpen(false);
        codexVoice.openChet?.(normalized);
        onCloseSidebar();
      });
    },
    [chetShown, codexVoice, connect, onCloseSidebar],
  );
  const openGroupFromInbox = useCallback(
    (groupId: string) =>
      requestWorkspaceNavigation(() => {
        codexVoice.closeDetails?.({ history: "push", groupId });
        onSelectGroup(groupId);
      }),
    [codexVoice, onSelectGroup],
  );
  const openActorFromInbox = useCallback(
    (groupId: string, actorId: string) =>
      requestWorkspaceNavigation(() => {
        useUIStore.getState().setPendingInboxOpen(false);
        codexVoice.closeDetails?.({ history: "push", groupId });
        useUIStore.getState().selectGroupMemberChat(groupId, actorId);
        onSelectGroup(groupId);
      }),
    [codexVoice, onSelectGroup],
  );
  const openGroupAutomation = useCallback(
    (groupId: string) => {
      const open = () => {
        onCloseSidebar();
        openSettingsTarget({ scope: "group", tab: "automation" });
      };
      // Group settings follow the selected Group, so select it first.
      if (!workspaceReplaced && groupId === selectedGroupId) open();
      else
        requestWorkspaceNavigation(() => {
          codexVoice.closeDetails?.({ history: "push", groupId });
          onSelectGroup(groupId);
          open();
        });
    },
    [
      codexVoice,
      onCloseSidebar,
      onSelectGroup,
      openSettingsTarget,
      workspaceReplaced,
      selectedGroupId,
    ],
  );
  const openGroupEdit = useCallback(
    (groupId: string) => {
      if (!onOpenGroupEdit) return;
      const open = () => {
        onCloseSidebar();
        onOpenGroupEdit(groupId);
      };
      // 编辑工作组弹窗绑定当前选中工作组，因此先切到目标工作组再打开。
      if (!workspaceReplaced && groupId === selectedGroupId) open();
      else
        requestWorkspaceNavigation(() => {
          codexVoice.closeDetails?.({ history: "push", groupId });
          onSelectGroup(groupId);
          open();
        });
    },
    [
      codexVoice,
      onCloseSidebar,
      onOpenGroupEdit,
      onSelectGroup,
      workspaceReplaced,
      selectedGroupId,
    ],
  );
  const activeChetName = chetShown
    ? codexVoice.openFurtherId
      ? codexVoice.furtherChets.find((item) => item.id === codexVoice.openFurtherId)?.name || "Chet"
      : "Chet"
    : undefined;
  useVoiceViewedMessages(
    contentRef,
    selectedGroupId,
    !webReadOnly && canUseVoice && messagesVisible && !workspaceReplaced,
  );

  const actorTabActions = useMemo(
    () =>
      webReadOnly
        ? undefined
        : {
            busy,
            onEdit: onEditActor,
            onToggleEnabled: onToggleActorEnabled,
            onRelaunch: onRelaunchActor,
            onRemove: onRemoveActor,
          },
    [busy, onEditActor, onRelaunchActor, onRemoveActor, onToggleActorEnabled, webReadOnly],
  );

  // 桌面端主机读数移入 24px 细状态栏；移动端保持在侧栏抽屉底部且仅打开时轮询。
  const hostStatusEnabled = hostStatusAllowed && (!isSmallScreen || sidebarOpen);
  const runningActorCount = runtimeActors.filter((actor) => actor.running).length;
  const sidebarHostFooter = isSmallScreen ? (
    <>
      <GlobalUsageBar enabled={hostStatusEnabled} variant="sidebar" />
      <HostStatusLine enabled={hostStatusEnabled} />
    </>
  ) : undefined;

  return (
    <div className="relative flex h-full min-h-0 flex-col" style={shellStyle}>
      <div
        className={`relative min-h-0 flex-1 ${connectEmbedded ? "" : "md:grid md:[grid-template-columns:var(--sidebar-width)_minmax(0,1fr)]"}`}
      >
        {!connectEmbedded ? (
          <GroupSidebar
            connect={connect}
            orderedGroups={orderedGroups}
            archivedGroupIds={archivedGroupIds}
            selectedGroupId={workspaceReplaced ? "" : selectedGroupId}
            isOpen={sidebarOpen}
            isCollapsed={sidebarCollapsed}
            sidebarWidth={sidebarWidth}
            isDark={isDark}
            readOnly={webReadOnly}
            codexVoice={canUseVoice ? codexVoice : undefined}
            footer={sidebarHostFooter}
            onSelectGroup={(groupId) => {
              if (!workspaceReplaced && groupId === selectedGroupId) onSelectGroup(groupId);
              else
                requestWorkspaceNavigation(() => {
                  codexVoice.closeDetails?.({ history: "push", groupId });
                  onSelectGroup(groupId);
                });
            }}
            onSelectChet={canUseVoice ? openChetWorkspace : undefined}
            onWarmGroup={onWarmGroup}
            onCreateGroup={onCreateGroup}
            onJoinGroup={onJoinGroup}
            onClose={onCloseSidebar}
            onToggleCollapse={onToggleSidebar}
            onResizeWidth={onResizeSidebar}
            onReorderSection={onReorderGroupsInSection}
            onArchiveGroup={onArchiveGroup}
            onRestoreGroup={onRestoreGroup}
            onControlGroup={webReadOnly ? undefined : onControlGroup}
            onDeleteGroup={webReadOnly || !canAccessAccount ? undefined : onDeleteGroup}
            onOpenGroupConnections={
              !webReadOnly && canAccessAccount ? setGroupConnections : undefined
            }
            onOpenGroupAutomation={webReadOnly ? undefined : openGroupAutomation}
            onEditGroup={!webReadOnly && onOpenGroupEdit ? openGroupEdit : undefined}
            pendingInbox={
              onOpenMessage ? { active: inboxShown, onOpen: openPendingInbox } : undefined
            }
          />
        ) : null}

        <main
          data-group-shell
          inert={(!connectEmbedded && isSmallScreen && sidebarOpen) || undefined}
          className="absolute inset-0 flex h-full min-h-0 flex-col overflow-hidden md:relative md:inset-auto bg-transparent md:bg-[var(--color-chat-bg)]"
        >
          {remoteWorkspace ||
            (inboxShown && onOpenMessage ? (
              <PendingInbox
                orderedGroups={orderedGroups}
                archivedGroupIds={archivedGroupIds}
                isDark={isDark}
                groupLabelById={groupLabelById}
                onOpenSidebar={onOpenSidebar}
                chetAttention={chetAttention}
                voiceMenuKey={voiceMenuKey}
                voiceStatusBar={voiceStatusBar}
                onOpenGroup={openGroupFromInbox}
                onOpenActor={openActorFromInbox}
                onOpenMessage={onOpenMessage}
              />
            ) : (
              <div className={chetShown ? "hidden" : "flex h-full min-h-0 flex-1 flex-col"}>
                <AppHeader
                  mobileReadingHidden={isSmallScreen && mobileReadingHidden}
                  mobileReadingOverlay={isSmallScreen && mobileReadingOverlay}
                  workControlsRef={setWorkControlsHost}
                  sidePanelControlsRef={setSidePanelControlsHost}
                  theme={theme}
                  textScale={textScale}
                  onThemeChange={onThemeChange}
                  onTextScaleChange={onTextScaleChange}
                  webReadOnly={webReadOnly}
                  selectedGroupId={selectedGroupId}
                  groupDoc={groupDoc}
                  selectedGroupRunning={selectedGroupRunning}
                  selectedGroupRuntimeStatus={selectedGroupRuntimeStatus}
                  sseStatus={sseStatus}
                  onOpenSidebar={onOpenSidebar}
                  onOpenSearch={onOpenSearch}
                  searchOpen={searchOpen}
                  onOpenContext={onOpenContext}
                  onControlGroup={webReadOnly ? undefined : onControlGroup}
                  onOpenSettings={onOpenSettings}
                  onOpenConnectPhone={onOpenConnectPhone}
                  canAccessAccount={canAccessAccount}
                  accountLabel={accountLabel}
                  onOpenAccount={onOpenAccount}
                  onOpenMobileMenu={onOpenMobileMenu}
                  hostStatusAllowed={hostStatusAllowed}
                  voiceKey={voiceMenuKey}
                  chetAttention={chetAttention}
                />
                {voiceStatusBar && <div className="mt-12 shrink-0 md:hidden">{voiceStatusBar}</div>}

                <div
                  ref={contentRef}
                  className={`relative flex min-h-0 flex-1 flex-col overflow-hidden transition-opacity duration-150 ${
                    isTransitioning ? "opacity-0" : "opacity-100"
                  }`}
                  onTouchStart={onTouchStart}
                  onTouchEnd={onTouchEnd}
                >
                  <div className="absolute inset-0 flex min-h-0 flex-col">
                    <ErrorBoundary>
                      <ChatTab
                        onMobileReadingHiddenChange={setMobileReadingHidden}
                        onMobileReadingOverlayChange={setMobileReadingOverlay}
                        workControlsHost={workControlsHost}
                        sidePanelControlsHost={sidePanelControlsHost}
                        isDark={isDark}
                        isSmallScreen={isSmallScreen}
                        readOnly={webReadOnly}
                        canCreateGroup={!!onCreateGroup}
                        mobileAppHeaderReserved={!!voiceStatusBar}
                        voiceHeaderKey={!webReadOnly && canUseVoice}
                        selectedGroupId={selectedGroupId}
                        selectedGroupRunning={selectedGroupRunning}
                        selectedGroupRuntimeStatus={selectedGroupRuntimeStatus}
                        selectedGroupActorsHydrating={selectedGroupActorsHydrating}
                        selectedGroupActorStatusProvisional={selectedGroupActorStatusProvisional}
                        groupLabelById={groupLabelById}
                        actors={actors}
                        runtimeActors={runtimeActors}
                        actorTabActions={actorTabActions}
                        renderRuntimeActor={(actorId, view) => {
                          const actor = runtimeActors.find((item) => item.id === actorId) || null;
                          return (
                            <ActorTab
                              actor={actor}
                              groupId={selectedGroupId}
                              agentState={
                                (groupContext?.agent_states || []).find(
                                  (item) => item.id === actorId,
                                ) || null
                              }
                              termEpoch={getTermEpoch(actorId)}
                              busy={busy}
                              isDark={isDark}
                              isSmallScreen={isSmallScreen}
                              isVisible={view.isVisible}
                              density={view.density}
                              onMaximize={view.onMaximize}
                              onRestoreLayout={view.onRestoreLayout}
                              restoreLayout={view.restoreLayout}
                              navigation={view.navigation}
                              onPage={view.onPage}
                              readOnly={webReadOnly}
                              actorStatusProvisional={selectedGroupActorStatusProvisional}
                              onToggleEnabled={(running) =>
                                actor && onToggleActorEnabled(actor, running)
                              }
                              onRelaunch={() => actor && onRelaunchActor(actor)}
                              onNewSession={() => actor && onNewActorSession(actor)}
                              onEdit={() => actor && onEditActor(actor)}
                              onRemove={() => actor && onRemoveActor(actor)}
                              onInbox={() => actor && onOpenActorInbox(actor)}
                              onStatusChange={onRefreshActors}
                            />
                          );
                        }}
                        recipientActors={recipientActors}
                        recipientActorsBusy={recipientActorsBusy}
                        destGroupScopeLabel={destGroupScopeLabel}
                        mentionFilter={mentionFilter}
                        mentionKind={mentionKind}
                        mentionActorScope={mentionActorScope}
                        scrollRef={eventContainerRef}
                        composerRef={composerRef}
                        fileInputRef={fileInputRef}
                        chatAtBottomRef={chatAtBottomRef}
                        appendComposerFiles={appendComposerFiles}
                        onStartGroup={onStartGroup}
                        showMentionMenu={showMentionMenu}
                        setShowMentionMenu={setShowMentionMenu}
                        setMentionFilter={setMentionFilter}
                        setMentionKind={setMentionKind}
                        setMentionActorScope={setMentionActorScope}
                        setMentionTargetGroupId={setMentionTargetGroupId}
                      />
                    </ErrorBoundary>
                  </div>
                </div>
              </div>
            ))}
          {canUseVoice && !connectEmbedded ? (
            <ChetWorkspaceHost
              voice={codexVoice}
              visible={chetShown}
              isDark={isDark}
              isSmallScreen={isSmallScreen}
              onOpenSidebar={onOpenSidebar}
              chetAttention={chetAttention}
              voiceMenuKey={voiceMenuKey}
              voiceStatusBar={voiceStatusBar}
              onOpenGroup={openGroupFromInbox}
              onOpenGroupTerminal={onOpenGroupTerminal}
            />
          ) : null}
        </main>
      </div>

      {!connectEmbedded ? (
        <AppStatusBar
          hostStatusEnabled={hostStatusEnabled}
          sseStatus={sseStatus}
          groupTitle={activeChetName || groupDoc?.title || undefined}
          runningActorCount={runningActorCount}
          totalActorCount={runtimeActors.length}
        />
      ) : null}

      <WorkspaceNavigationDialog />
      <GroupConnectionsControl
        enabled={!webReadOnly && canAccessAccount}
        groupId={selectedGroupId}
        groups={orderedGroups}
        onOpenAccount={onOpenAccount}
        onOpenExistingSessions={(targetGroupId, closeConnections) =>
          // A pending edit may hold the workbench; on cancel the connections dialog stays open.
          requestWorkspaceNavigation(() => {
            if (!canOpenExistingSessions(targetGroupId)) return;
            closeConnections();
            codexVoice.closeDetails?.({ history: "push", groupId: targetGroupId });
            onSelectGroup(targetGroupId);
            useModalStore.getState().openExistingSessions(targetGroupId);
          })
        }
      />
      <CodexVoiceOverlays voice={codexVoice} isDark={isDark} isSmallScreen={isSmallScreen} />
    </div>
  );
}
