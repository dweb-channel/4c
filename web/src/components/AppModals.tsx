// AppModals renders all modal components in one place.
import { lazy, Suspense, useEffect } from "react";
import { useShallow } from "zustand/react/shallow";
import { useGroupResourcePanel, useResourcePanelStore } from "../stores/useResourcePanelStore";
import {
  useGroupStore,
  useUIStore,
  useModalStore,
  useComposerStore,
  useInboxStore,
  useFormStore,
  selectChatBucketState,
} from "../stores";
import { openContextModalData, syncContextModalData } from "../features/contextModal/contextRead";
import type { Actor } from "../types";
import { ErrorBoundary } from "./ErrorBoundary";
import { MobileMenuSheet } from "./layout/MobileMenuSheet";
import { ClearGroupDataDialog } from "./modals/ClearGroupDataDialog";
import { CreateGroupModal } from "./modals/CreateGroupModal";
import { GroupEditModal } from "./modals/GroupEditModal";
import { InboxModal } from "./modals/InboxModal";
import { RecipientsModal } from "./modals/RecipientsModal";
import { RelayMessageModal } from "./modals/RelayMessageModal";
import { useCreateGroupDirectoryBrowser } from "./modals/useCreateGroupDirectoryBrowser";
import { LazyModalFallback } from "./appModals/LazyModalFallback";
import { AppModalActorModals } from "./appModals/AppModalActorModals";
import { AppModalPresentationLayer } from "./appModals/AppModalPresentationLayer";
import { useAppModalGroupActions } from "./appModals/useAppModalGroupActions";
import { useAppModalPresentation } from "./appModals/useAppModalPresentation";
import { useAppModalRecipients } from "./appModals/useAppModalRecipients";
import type { AppModalsProps } from "./appModals/types";

const ContextModal = lazy(() =>
  import("./ContextModal/index").then((module) => ({ default: module.ContextModal })),
);
const SettingsModal = lazy(() =>
  import("./SettingsModal").then((module) => ({ default: module.SettingsModal })),
);
const CapabilityCenterWorkspace = lazy(() =>
  import("./capabilities/CapabilityCenterWorkspace").then((module) => ({
    default: module.CapabilityCenterWorkspace,
  })),
);
const WorkspaceTrustDialog = lazy(() =>
  import("./modals/WorkspaceTrustDialog").then((module) => ({
    default: module.WorkspaceTrustDialog,
  })),
);
const ConnectPhoneModal = lazy(() =>
  import("./modals/ConnectPhoneModal").then((module) => ({ default: module.ConnectPhoneModal })),
);

const NO_ACTORS: Actor[] = [];

export function AppModals({
  codexVoice,
  voiceHeaderKey = false,
  isDark,
  theme,
  textScale,
  readOnly,
  notificationsAllowed,
  ccccHome,
  composerRef,
  onStartReply,
  onThemeChange,
  onTextScaleChange,
  onDeleteGroup,
  onControlGroup,
  onToggleActorEnabled,
  onRelaunchActor,
  onRemoveActor,
  onNativeActorCreated,
  fetchContext,
  canManageGroups,
  hostStatusAllowed = false,
  accountLabel,
  onSelectGroup,
  onOpenMember,
}: AppModalsProps) {
  const {
    groups,
    selectedGroupId,
    groupDoc,
    events,
    chatWindow,
    senderHistoryEvents,
    actors,
    groupContext,
    groupSettings,
    groupPresentation,
    runtimes,
    runtimeDetectionStatus,
    setSelectedGroupId,
    setGroupPresentation,
    refreshGroups,
    refreshSettings,
    refreshActors,
    loadGroup,
    openChatWindow,
    mergeEventStatuses,
  } = useGroupStore(
    useShallow((s) => {
      const bucket = selectChatBucketState(s, s.selectedGroupId);
      return {
        groups: s.groups,
        selectedGroupId: s.selectedGroupId,
        groupDoc: s.groupDoc,
        events: bucket.events,
        chatWindow: bucket.chatWindow,
        senderHistoryEvents: bucket.senderHistory?.events,
        actors: s.actors,
        groupContext: s.groupContext,
        groupSettings: s.groupSettings,
        groupPresentation: s.groupPresentation,
        runtimes: s.runtimes,
        runtimeDetectionStatus: s.runtimeDetectionStatus,
        setSelectedGroupId: s.setSelectedGroupId,
        setGroupPresentation: s.setGroupPresentation,
        refreshGroups: s.refreshGroups,
        refreshSettings: s.refreshSettings,
        refreshActors: s.refreshActors,
        loadGroup: s.loadGroup,
        openChatWindow: s.openChatWindow,
        mergeEventStatuses: s.mergeEventStatuses,
      };
    }),
  );

  const {
    busy,
    isSmallScreen,
    setBusy,
    showError,
    showNotice,
    setActiveTab,
    setChatMobileSurface,
    setGroupWorkView,
  } = useUIStore(
    useShallow((s) => ({
      busy: s.busy,
      isSmallScreen: s.isSmallScreen,
      setBusy: s.setBusy,
      showError: s.showError,
      showNotice: s.showNotice,
      setActiveTab: s.setActiveTab,
      setChatMobileSurface: s.setChatMobileSurface,
      setGroupWorkView: s.setGroupWorkView,
    })),
  );
  const resourcePanel = useGroupResourcePanel(selectedGroupId);
  const lastClosedResources = resourcePanel.closed[0];

  const {
    modals,
    recipientsEventId,
    relayEventId,
    relaySource,
    presentationViewer,
    presentationPin,
    editingActor,
    openModal,
    closeModal,
    setRecipientsModal,
    setRelayModal,
    setPresentationViewer,
    setPresentationPin,
    clearPresentationSlotAttention,
    setEditingActor,
    clearContextTask,
  } = useModalStore(
    useShallow((s) => ({
      modals: s.modals,
      recipientsEventId: s.recipientsEventId,
      relayEventId: s.relayEventId,
      relaySource: s.relaySource,
      presentationViewer: s.presentationViewer,
      presentationPin: s.presentationPin,
      editingActor: s.editingActor,
      openModal: s.openModal,
      closeModal: s.closeModal,
      setRecipientsModal: s.setRecipientsModal,
      setRelayModal: s.setRelayModal,
      setPresentationViewer: s.setPresentationViewer,
      setPresentationPin: s.setPresentationPin,
      clearPresentationSlotAttention: s.clearPresentationSlotAttention,
      setEditingActor: s.setEditingActor,
      clearContextTask: s.clearContextTask,
    })),
  );
  const editingActorSection = useModalStore((state) => state.editingActorSection);
  const presentationAttention = useModalStore((state) => state.presentationAttention);
  const existingSessionsGroupId = useModalStore((state) => state.existingSessionsGroupId);
  const createGroupInitialTab = useModalStore((state) => state.createGroupInitialTab);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const contextTaskId = useModalStore((state) => state.contextTaskId);
  const capabilityCenterGroupId = useModalStore((state) => state.capabilityCenterGroupId);
  const setCapabilityCenter = useModalStore((state) => state.setCapabilityCenter);
  // The capability center acts on the Group it opened for; another Group closes it.
  useEffect(() => {
    if (
      capabilityCenterGroupId !== null &&
      capabilityCenterGroupId !== String(selectedGroupId || "").trim()
    ) {
      setCapabilityCenter(null);
    }
  }, [capabilityCenterGroupId, selectedGroupId, setCapabilityCenter]);

  const { inboxTarget, inboxMessages, setInboxMessages, clearInbox } = useInboxStore(
    useShallow((s) => ({
      inboxTarget: s.inboxTarget,
      inboxMessages: s.inboxMessages,
      setInboxMessages: s.setInboxMessages,
      clearInbox: s.clearInbox,
    })),
  );
  useEffect(() => {
    if (inboxTarget && inboxTarget.groupId !== selectedGroupId) {
      clearInbox();
      closeModal("inbox");
    }
  }, [inboxTarget, selectedGroupId, clearInbox, closeModal]);
  const setQuotedPresentationRef = useComposerStore((state) => state.setQuotedPresentationRef);
  const setComposerDestGroupId = useComposerStore((state) => state.setDestGroupId);

  const form = useFormStore(
    useShallow((s) => ({
      editGroupTitle: s.editGroupTitle,
      editGroupTopic: s.editGroupTopic,
      setEditGroupTitle: s.setEditGroupTitle,
      setEditGroupTopic: s.setEditGroupTopic,
      editActorRuntime: s.editActorRuntime,
      editActorCommand: s.editActorCommand,
      editActorTitle: s.editActorTitle,
      editActorNotes: s.editActorNotes,
      editActorCapabilityAutoloadText: s.editActorCapabilityAutoloadText,
      setEditActorRuntime: s.setEditActorRuntime,
      setEditActorCommand: s.setEditActorCommand,
      setEditActorTitle: s.setEditActorTitle,
      setEditActorNotes: s.setEditActorNotes,
      setEditActorCapabilityAutoloadText: s.setEditActorCapabilityAutoloadText,
      newActorId: s.newActorId,
      newActorRole: s.newActorRole,
      newActorRuntime: s.newActorRuntime,
      newActorCommand: s.newActorCommand,
      newActorUseDefaultCommand: s.newActorUseDefaultCommand,
      newActorSecretsSetText: s.newActorSecretsSetText,
      newActorCapabilityAutoloadText: s.newActorCapabilityAutoloadText,
      newActorNotes: s.newActorNotes,
      newActorUseProfile: s.newActorUseProfile,
      newActorProfileId: s.newActorProfileId,
      addActorError: s.addActorError,
      setNewActorId: s.setNewActorId,
      setNewActorRole: s.setNewActorRole,
      setNewActorRuntime: s.setNewActorRuntime,
      setNewActorCommand: s.setNewActorCommand,
      setNewActorUseDefaultCommand: s.setNewActorUseDefaultCommand,
      setNewActorSecretsSetText: s.setNewActorSecretsSetText,
      setNewActorCapabilityAutoloadText: s.setNewActorCapabilityAutoloadText,
      setNewActorNotes: s.setNewActorNotes,
      setNewActorUseProfile: s.setNewActorUseProfile,
      setNewActorProfileId: s.setNewActorProfileId,
      setAddActorError: s.setAddActorError,
      resetAddActorForm: s.resetAddActorForm,
      createGroupPath: s.createGroupPath,
      createGroupName: s.createGroupName,
      dirItems: s.dirItems,
      dirSuggestions: s.dirSuggestions,
      currentDir: s.currentDir,
      parentDir: s.parentDir,
      showDirBrowser: s.showDirBrowser,
      setCreateGroupPath: s.setCreateGroupPath,
      setCreateGroupName: s.setCreateGroupName,
      resetCreateGroupForm: s.resetCreateGroupForm,
    })),
  );

  const directoryBrowser = useCreateGroupDirectoryBrowser();

  const selectedGroupRunning = useGroupStore((s) => {
    const group = s.groups.find((g) => String(g.group_id || "") === s.selectedGroupId);
    return group?.runtime_status?.available === false ? null : (group?.running ?? false);
  });

  const recipients = useAppModalRecipients({
    selectedGroupId,
    groups,
    groupDoc,
    actors,
    events,
    chatWindowEvents: chatWindow?.events,
    senderHistoryEvents,
    recipientsEventId,
    readOnly,
    canManageGroups,
    onOpenMember,
    mergeEventStatuses,
    showError,
    showNotice,
  });

  const presentation = useAppModalPresentation({
    selectedGroupId,
    events,
    chatWindow,
    senderHistoryEvents,
    groupPresentation,
    presentationViewer,
    presentationPin,
    composerRef,
    onStartReply,
    setBusy,
    showError,
    setGroupPresentation,
    setPresentationViewer,
    setPresentationPin,
    clearPresentationSlotAttention,
    setQuotedPresentationRef,
    setComposerDestGroupId,
    setActiveTab,
    setChatMobileSurface,
    setGroupWorkView,
    openChatWindow,
  });

  const groupActions = useAppModalGroupActions({
    selectedGroupId,
    groupDoc,
    events,
    chatWindow,
    senderHistoryEvents,
    relayEventId,
    relaySource,
    inboxTarget,
    inboxMessages,
    editGroupTitle: form.editGroupTitle,
    editGroupTopic: form.editGroupTopic,
    createGroupPath: form.createGroupPath,
    createGroupName: form.createGroupName,
    setDirectoryBrowseError: directoryBrowser.setError,
    setBusy,
    showError,
    closeModal,
    setRelayModal,
    setInboxMessages,
    resetCreateGroupForm: form.resetCreateGroupForm,
    refreshGroups,
    refreshSettings,
    refreshActors,
    loadGroup,
    setSelectedGroupId,
    onSelectGroup,
    onDeleteGroup,
  });

  return (
    <>
      <MobileMenuSheet
        isOpen={modals.mobileMenu}
        theme={theme}
        textScale={textScale}
        selectedGroupId={selectedGroupId}
        groupDoc={groupDoc}
        selectedGroupRunning={selectedGroupRunning}
        onClose={() => closeModal("mobileMenu")}
        onOpenFiles={
          isSmallScreen && selectedGroupId
            ? () => setChatMobileSurface(selectedGroupId, "files")
            : undefined
        }
        onOpenTasks={
          isSmallScreen && selectedGroupId && !readOnly
            ? () => setChatMobileSurface(selectedGroupId, "tasks")
            : undefined
        }
        resources={
          isSmallScreen && selectedGroupId && (resourcePanel.tabs.length || lastClosedResources)
            ? {
                open: resourcePanel.tabs.length,
                onOpen: () => {
                  const store = useResourcePanelStore.getState();
                  if (resourcePanel.tabs.length) store.setOpen(selectedGroupId, true);
                  else if (lastClosedResources)
                    store.restore(selectedGroupId, lastClosedResources.id);
                },
              }
            : undefined
        }
        presentation={
          isSmallScreen && selectedGroupId && voiceHeaderKey
            ? {
                attention: Object.keys(presentationAttention[selectedGroupId] || {}).length > 0,
                onOpen: () => setChatMobileSurface(selectedGroupId, "presentation"),
              }
            : undefined
        }
        onThemeChange={onThemeChange}
        onTextScaleChange={onTextScaleChange}
        onOpenSearch={() => {
          // 从终端视图或手机全屏覆盖面板进入搜索时先切回消息视图，避免搜索被隐藏导致点击无反应。
          if (selectedGroupId) {
            setChatMobileSurface(selectedGroupId, "messages");
            setGroupWorkView(selectedGroupId, "messages");
          }
          openModal("search");
        }}
        onOpenContext={() => {
          openModal("context");
        }}
        onOpenSettings={() => openModal("settings")}
        onOpenConnectPhone={
          canManageGroups && !readOnly ? () => openModal("connectPhone") : undefined
        }
        canAccessAccount={canManageGroups}
        hostStatusAllowed={hostStatusAllowed}
        accountLabel={accountLabel}
        onOpenAccount={() => openSettingsTarget({ scope: "global", tab: "account" })}
        onOpenGroupEdit={
          canManageGroups
            ? () => {
                if (groupDoc) {
                  form.setEditGroupTitle(groupDoc.title || "");
                  form.setEditGroupTopic(groupDoc.topic || "");
                  openModal("groupEdit");
                }
              }
            : undefined
        }
        onControlGroup={!readOnly ? onControlGroup : undefined}
        controlsBusy={busy.startsWith("group-")}
      />

      {modals.relay && relayEventId ? (
        <RelayMessageModal
          key={`${selectedGroupId}:${relayEventId}`}
          isOpen={true}
          busy={busy === "relay"}
          srcGroupId={groupActions.relaySourceGroupId}
          srcEvent={groupActions.relaySourceEvent}
          srcActors={groupActions.relaySourceGroupId === selectedGroupId ? actors : NO_ACTORS}
          groups={groups}
          onCancel={() => setRelayModal(null)}
          onSubmit={(dstGroupId, to, note) =>
            void groupActions.handleRelayMessage(dstGroupId, to, note)
          }
        />
      ) : null}

      <AppModalPresentationLayer
        selectedGroupId={selectedGroupId}
        isDark={isDark}
        readOnly={readOnly}
        isSmallScreen={isSmallScreen}
        busy={busy}
        groupPresentation={groupPresentation}
        presentationPin={presentationPin}
        presentationViewer={presentationViewer}
        presentationViewerSlotIds={presentation.presentationViewerSlotIds}
        presentationViewerSourceEvent={presentation.presentationViewerSourceEvent}
        setPresentationPin={setPresentationPin}
        setPresentationViewer={setPresentationViewer}
        onPublishUrl={presentation.handlePresentationPublishUrl}
        onPublishWorkspace={presentation.handlePresentationPublishWorkspace}
        onPublishFile={presentation.handlePresentationPublishFile}
        onQuoteInChat={presentation.handleQuotePresentationReference}
        onOpenMessageContext={presentation.handleOpenPresentationMessageContext}
        onReplyToMessage={presentation.handleReplyToPresentationMessage}
        onClearSlot={presentation.handlePresentationClear}
      />

      {modals.context ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <ContextModal
              isOpen={modals.context}
              onClose={() => closeModal("context")}
              groupId={selectedGroupId}
              groupTitle={groupDoc?.group_id === selectedGroupId ? groupDoc.title : undefined}
              context={groupContext}
              initialTaskId={contextTaskId}
              onInitialTaskHandled={clearContextTask}
              onOpenContext={() => openContextModalData(fetchContext, selectedGroupId)}
              onSyncContext={() => syncContextModalData(fetchContext, selectedGroupId)}
              isDark={isDark}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {modals.settings ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <SettingsModal
              codexVoice={codexVoice}
              isOpen={modals.settings}
              onClose={() => closeModal("settings")}
              settings={groupSettings}
              onUpdateSettings={groupActions.handleUpdateSettings}
              onRegistryChanged={refreshGroups}
              busy={busy.startsWith("settings")}
              isDark={isDark}
              groupId={selectedGroupId}
              groupDoc={groupDoc}
              notificationsAllowed={notificationsAllowed === true}
              onSelectGroup={onSelectGroup}
              onClearGroupData={groupActions.openClearDialog}
              onOpenMember={onOpenMember}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {/* Opens over the panel it came from; closing it returns there. */}
      {capabilityCenterGroupId !== null ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <CapabilityCenterWorkspace
              isOpen
              onClose={() => setCapabilityCenter(null)}
              groupId={capabilityCenterGroupId}
              isDark={isDark}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      <RecipientsModal
        isOpen={!!recipients.messageMeta}
        isDark={isDark}
        toLabel={recipients.messageMeta?.toLabel || ""}
        statusKind={recipients.messageMeta?.statusKind || "read"}
        entries={recipients.messageMeta?.entries || []}
        messageMode={recipients.messageMeta?.messageMode || "send"}
        busyAction={recipients.messageActionBusy}
        remoteDelivery={
          recipients.messageMeta && "remoteDelivery" in recipients.messageMeta
            ? recipients.messageMeta.remoteDelivery
            : undefined
        }
        remoteCancellation={recipients.messageMetaEvent?._connect_cancellation}
        canCancelReply={Boolean(recipients.messageMeta?.canCancelReply)}
        onDeliver={(actorId, forceAmbiguous) => {
          void recipients.handleDeliverMessage(actorId, forceAmbiguous);
        }}
        onCancelReply={() => {
          void recipients.handleCancelReplyRequest();
        }}
        onClose={() => setRecipientsModal(null)}
      />

      <InboxModal
        isOpen={modals.inbox && inboxTarget?.groupId === selectedGroupId}
        isDark={isDark}
        actorId={inboxTarget?.actorId || ""}
        actors={actors}
        messages={inboxMessages}
        busy={busy}
        onClose={() => {
          clearInbox();
          closeModal("inbox");
        }}
        onMarkAllRead={groupActions.handleMarkAllRead}
      />

      <GroupEditModal
        isOpen={modals.groupEdit}
        isDark={isDark}
        busy={busy}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        ccccHome={ccccHome}
        projectRoot={(() => {
          const key = String(groupDoc?.active_scope_key || "").trim();
          const scopes = Array.isArray(groupDoc?.scopes) ? groupDoc?.scopes : [];
          const active = scopes.find((s) => String(s?.scope_key || "").trim() === key);
          const url = String(active?.url || scopes[0]?.url || "").trim();
          return url;
        })()}
        title={form.editGroupTitle}
        topic={form.editGroupTopic}
        onChangeTitle={form.setEditGroupTitle}
        onChangeTopic={form.setEditGroupTopic}
        onSave={groupActions.handleSaveGroupEdit}
        onCancel={() => closeModal("groupEdit")}
        onReset={groupActions.openClearDialog}
        onDelete={groupActions.handleDeleteGroup}
      />

      {groupActions.clearDialog ? (
        <ClearGroupDataDialog
          key={groupActions.clearDialog.groupId}
          groupId={groupActions.clearDialog.groupId}
          groupTitle={groupActions.clearDialog.title}
          isDark={isDark}
          busy={busy === "group-clear"}
          onConfirm={() => void groupActions.handleClearGroupData()}
          onCancel={() => groupActions.setClearDialog(null)}
        />
      ) : null}

      <AppModalActorModals
        selectedGroupId={selectedGroupId}
        groups={groups}
        groupDoc={groupDoc}
        actors={actors}
        runtimes={runtimes}
        runtimeDetectionStatus={runtimeDetectionStatus}
        isDark={isDark}
        busy={busy}
        setBusy={setBusy}
        showError={showError}
        showNotice={showNotice}
        addActorModalOpen={modals.addActor}
        existingSessionsGroupId={existingSessionsGroupId}
        editingActor={editingActor}
        editingActorSection={editingActorSection}
        setEditingActor={setEditingActor}
        closeModal={closeModal}
        refreshActors={refreshActors}
        onSelectGroup={onSelectGroup}
        onNativeActorCreated={onNativeActorCreated}
        onToggleActorEnabled={onToggleActorEnabled}
        onRelaunchActor={onRelaunchActor}
        onRemoveActor={onRemoveActor}
        onActorScopeAttached={groupActions.handleActorScopeAttached}
        editActorRuntime={form.editActorRuntime}
        editActorCommand={form.editActorCommand}
        editActorTitle={form.editActorTitle}
        editActorNotes={form.editActorNotes}
        editActorCapabilityAutoloadText={form.editActorCapabilityAutoloadText}
        setEditActorRuntime={form.setEditActorRuntime}
        setEditActorCommand={form.setEditActorCommand}
        setEditActorTitle={form.setEditActorTitle}
        setEditActorNotes={form.setEditActorNotes}
        setEditActorCapabilityAutoloadText={form.setEditActorCapabilityAutoloadText}
        newActorId={form.newActorId}
        newActorRole={form.newActorRole}
        newActorRuntime={form.newActorRuntime}
        newActorCommand={form.newActorCommand}
        newActorUseDefaultCommand={form.newActorUseDefaultCommand}
        newActorSecretsSetText={form.newActorSecretsSetText}
        newActorCapabilityAutoloadText={form.newActorCapabilityAutoloadText}
        newActorNotes={form.newActorNotes}
        newActorUseProfile={form.newActorUseProfile}
        newActorProfileId={form.newActorProfileId}
        addActorError={form.addActorError}
        setNewActorId={form.setNewActorId}
        setNewActorRole={form.setNewActorRole}
        setNewActorRuntime={form.setNewActorRuntime}
        setNewActorCommand={form.setNewActorCommand}
        setNewActorUseDefaultCommand={form.setNewActorUseDefaultCommand}
        setNewActorSecretsSetText={form.setNewActorSecretsSetText}
        setNewActorCapabilityAutoloadText={form.setNewActorCapabilityAutoloadText}
        setNewActorNotes={form.setNewActorNotes}
        setNewActorUseProfile={form.setNewActorUseProfile}
        setNewActorProfileId={form.setNewActorProfileId}
        setAddActorError={form.setAddActorError}
        resetAddActorForm={form.resetAddActorForm}
      />

      <CreateGroupModal
        isOpen={modals.createGroup}
        initialTab={createGroupInitialTab}
        isDark={isDark}
        busy={busy}
        dirSuggestions={form.dirSuggestions}
        dirItems={form.dirItems}
        currentDir={form.currentDir}
        parentDir={form.parentDir}
        showDirBrowser={form.showDirBrowser}
        createGroupPath={form.createGroupPath}
        setCreateGroupPath={form.setCreateGroupPath}
        createGroupName={form.createGroupName}
        setCreateGroupName={form.setCreateGroupName}
        dirBrowseError={directoryBrowser.error}
        dirCreateError={directoryBrowser.createError}
        onClearDirCreateError={directoryBrowser.clearCreateError}
        onRetryDir={
          directoryBrowser.retryPath
            ? () => void directoryBrowser.retryCreatedDirectory()
            : undefined
        }
        creatingDirectory={directoryBrowser.creating}
        onFetchDirContents={directoryBrowser.fetchContents}
        onCreateDirectory={directoryBrowser.createDirectory}
        onCreateGroup={groupActions.handleCreateGroup}
        onSelectGroup={onSelectGroup ?? setSelectedGroupId}
        onClose={() => closeModal("createGroup")}
        onCancelAndReset={() => {
          closeModal("createGroup");
          form.resetCreateGroupForm();
          directoryBrowser.setError("");
          directoryBrowser.clearCreateError();
        }}
      />

      {modals.connectPhone && canManageGroups && !readOnly ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <ConnectPhoneModal
              open={true}
              isDark={isDark}
              onClose={() => closeModal("connectPhone")}
              onOpenFullSettings={() => {
                closeModal("connectPhone");
                openSettingsTarget({ scope: "global", tab: "web_access" });
              }}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {!readOnly &&
      selectedGroupId &&
      actors.some(
        (actor) =>
          actor.runtime_confirmation_required === true &&
          actor.runtime_retired !== true &&
          !actor.internal_kind,
      ) ? (
        <Suspense fallback={null}>
          <WorkspaceTrustDialog
            groupId={selectedGroupId}
            groupDoc={groupDoc?.group_id === selectedGroupId ? groupDoc : null}
            actors={actors}
            isDark={isDark}
            readOnly={readOnly}
          />
        </Suspense>
      ) : null}
    </>
  );
}
