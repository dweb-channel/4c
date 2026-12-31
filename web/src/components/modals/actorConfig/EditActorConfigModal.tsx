import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { actorFallbackProfileKey } from "../../../features/runtimeSwitch/fallbackSwitch";
import { RuntimeSwitchControls } from "../../../features/runtimeSwitch/RuntimeSwitchControls";
import { RuntimeSwitchPendingNotice } from "../../../features/runtimeSwitch/RuntimeSwitchPendingNotice";
import {
  hasPendingActorSwitch,
  openWebSetup,
} from "../../../features/runtimeSwitch/runtimeSwitchState";
import { useFallbackWorkspaceTrust } from "../../../features/runtimeSwitch/useFallbackWorkspaceTrust";
import { useChatObscuringView } from "../../../hooks/useChatObscuringView";
import { useModalA11y } from "../../../hooks/useModalA11y";
import { useGroupStore, useModalStore, useUIStore } from "../../../stores";
import { isWebModelRuntime, type RuntimeMode } from "../../../types";
import { actorGenerationIdentity } from "../../../utils/actorIdentity";
import { actorProfileIdentityKey } from "../../../utils/actorProfiles";
import { formatCapabilityIdInput, parseCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { commandChangesWithMode } from "../../../utils/runtimeModes";
import { ActorConfigForm } from "../ActorConfigSections";
import { buildActorSecretSaveChanges, emptyActorSecretChanges } from "../actorSecretManagerModel";
import { deepSeekSettingsError } from "../deepseekSettingsModel";
import { ModalFrame } from "../ModalFrame";
import { PendingJumpNotice } from "../PendingJumpNotice";
import { formatRuntimeCommand, runtimeCommandHint } from "../runtimeProfileControlsModel";
import { computeEditActorDirtyState } from "./actorConfigHelpers";
import { EditActorAdvancedSection } from "./EditActorAdvancedSection";
import { EditActorDirectorySection, EditActorNotesSection } from "./EditActorDirectorySection";
import { EditActorFooter } from "./EditActorFooter";
import { EditActorIdentitySection } from "./EditActorIdentitySection";
import { EditActorQuickActions } from "./EditActorQuickActions";
import { EditActorRuntimeSection } from "./EditActorRuntimeSection";
import { EditWebModelConversationSection } from "./EditWebModelSection";
import {
  ACTOR_DRAWER_PANEL_CLASS,
  type AdvancedTabId,
  type ConfigMode,
  type EditActorConfigProps,
} from "./types";
import { useAcpPlugins } from "./useAcpPlugins";
import { useEditActorAvatar } from "./useEditActorAvatar";
import { useEditActorCategory } from "./useEditActorCategory";
import { useEditActorSecrets } from "./useEditActorSecrets";
import { useEditActorSubmit } from "./useEditActorSubmit";

export function EditActorConfigModal({
  confirmSave,
  isOpen,
  initialSection,
  isDark,
  busy,
  mode: _mode,
  groupId,
  actorId,
  groupRole,
  avatarUrl,
  avatarBadge,
  hasCustomAvatar = false,
  scopes = [],
  activeScopeKey,
  onScopeAttached,
  isRunning,
  savedRuntime,
  savedActor,
  savedActorNotes,
  runtimes,
  runtime,
  onChangeRuntime,
  command,
  onChangeCommand,
  title,
  onChangeTitle,
  actorNotes,
  onChangeActorNotes,
  actorNotesBusy = false,
  actorNotesError = false,
  onRetryActorNotes,
  capabilityAutoloadText,
  onChangeCapabilityAutoloadText,
  onSave,
  onSaveAndRestart,
  onSaveBasics,
  onSetForeman,
  setForemanBlockedReason,
  linkedProfileId,
  linkedProfileScope,
  linkedProfileOwner,
  actorProfiles,
  actorProfilesBusy,
  actorProfilesError,
  onRequestActorProfiles,
  onSaveAsProfile,
  onAvatarChanged,
  onToggleEnabled,
  onRelaunch,
  onRemove,
  inlineNotice,
  onCancel,
}: EditActorConfigProps) {
  const { t } = useTranslation("actors");
  const conversationRef = useRef<HTMLDivElement>(null);
  const submitting = useRef(false);
  const sharedSettingsTriggerRef = useRef<HTMLElement | null>(null);
  const settingsOpen = useModalStore((state) => state.modals.settings);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const canAccessGlobalSettings = useUIStore((state) => state.canAccessGlobalSettings !== false);
  const [sharedSettingsRequested, setSharedSettingsRequested] = useState(false);
  const canSwitch = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  const switchPending = useGroupStore((state) =>
    savedActor ? hasPendingActorSwitch(state.groupDoc, savedActor, groupId) : false,
  );
  const suspended = sharedSettingsRequested && settingsOpen;
  const focusConversation = initialSection === "chatgpt" && isWebModelRuntime(savedRuntime);
  const { modalRef } = useModalA11y(isOpen && !suspended, closeEdit, {
    initialFocusRef: focusConversation ? conversationRef : undefined,
  });
  useChatObscuringView(isOpen);

  useEffect(() => {
    setSharedSettingsRequested(false);
  }, [groupId, actorId, isOpen]);
  useEffect(() => {
    if (!isOpen || suspended || !sharedSettingsRequested) return;
    const modal = modalRef.current;
    // The window shows again at once, so focus can return on the next frame.
    const focusFrame = requestAnimationFrame(() => {
      const trigger = sharedSettingsTriggerRef.current;
      if (modal && trigger && modal.contains(trigger)) trigger.focus();
    });
    return () => cancelAnimationFrame(focusFrame);
  }, [actorId, groupId, isOpen, modalRef, sharedSettingsRequested, suspended]);

  const [secretsError, setSecretsError] = useState("");
  const [secretsBusy, setSecretsBusy] = useState(false);
  const [attachProfileId, setAttachProfileId] = useState("");
  const savedFallbackProfileKey = actorFallbackProfileKey(savedActor);
  const [fallbackProfileKey, setFallbackProfileKey] = useState(savedFallbackProfileKey);
  const [fallbackSwitching, setFallbackSwitching] = useState(false);
  const [fallbackPrimaryUnavailable, setFallbackPrimaryUnavailable] = useState(
    initialSection === "fallback_replace",
  );
  const [fallbackReplacingRuntime, setFallbackReplacingRuntime] = useState(
    initialSection === "fallback_replace",
  );
  const fallbackActive = Boolean(savedActor?.fallback_active);
  const fallbackLocked = fallbackActive && !fallbackReplacingRuntime;

  useEffect(() => {
    setFallbackProfileKey(savedFallbackProfileKey);
    setFallbackPrimaryUnavailable(initialSection === "fallback_replace");
    setFallbackReplacingRuntime(initialSection === "fallback_replace");
  }, [actorId, groupId, initialSection, isOpen, savedFallbackProfileKey]);

  const [runtimeMode, setRuntimeMode] = useState<RuntimeMode>("default");
  const { acpPlugins, acpPluginsLoading, acpPluginId, setAcpPluginId } = useAcpPlugins({
    isOpen,
    runtime,
    persistedPluginId: savedActor?.acp_plugin_id,
  });
  const [managedSwitchBlocked, setManagedSwitchBlocked] = useState(false);
  const [managedSwitchDone, setManagedSwitchDone] = useState(false);
  const [webSetupRuntime, setWebSetupRuntime] = useState("");
  const savedDefaultScopeKey = savedActor?.default_scope_key || "";
  const [defaultScopeKey, setDefaultScopeKey] = useState(savedDefaultScopeKey);
  const [directoryBusy, setDirectoryBusy] = useState(false);
  const [editMode, setEditMode] = useState<ConfigMode>("custom");
  const [pendingConvertToCustom, setPendingConvertToCustom] = useState(false);

  const [grokBotUrl, setGrokBotUrl] = useState<string | undefined>();
  const [connectionBusy, setConnectionBusy] = useState(false);
  const [connectionEnabled, setConnectionEnabled] = useState<boolean | undefined>();
  const [connectionUnresolved, setConnectionUnresolved] = useState(false);

  const baseline = useRef({
    identity: "",
    title,
    command,
    actorNotes,
    notesLoaded: false,
    capabilityAutoloadText,
  });
  const identity = isOpen ? `${groupId}/${actorId}` : "";
  const avatarVisitRef = useRef({ identity });
  if (avatarVisitRef.current.identity !== identity) avatarVisitRef.current = { identity };
  if (baseline.current.identity !== identity) {
    baseline.current = {
      identity,
      title,
      command,
      actorNotes,
      notesLoaded: !actorNotesBusy,
      capabilityAutoloadText,
    };
  }
  if (actorNotesBusy) baseline.current.notesLoaded = false;
  if (!baseline.current.notesLoaded && !actorNotesBusy) {
    baseline.current.actorNotes = actorNotes;
    baseline.current.notesLoaded = true;
  }
  // Successful steps may persist before a later binding/restart step fails.
  // Refresh the comparison baseline without replacing the user's form draft.
  if (savedActor) {
    baseline.current.title = savedActor.title || "";
    baseline.current.command = formatRuntimeCommand(savedActor.command);
    baseline.current.capabilityAutoloadText = formatCapabilityIdInput(
      savedActor.capability_autoload,
    );
  }
  if (savedActorNotes !== undefined && !actorNotesBusy) {
    baseline.current.actorNotes = savedActorNotes;
  }

  useEffect(() => {
    setGrokBotUrl(undefined);
    setConnectionBusy(false);
    setConnectionEnabled(undefined);
    setConnectionUnresolved(false);
  }, [groupId, actorId, isOpen]);

  const [localNotice, setLocalNotice] = useState("");
  const [capabilitiesPrimed, setCapabilitiesPrimed] = useState(false);
  const [advancedTab, setAdvancedTab] = useState<AdvancedTabId | null>(null);
  const [advancedOpenChoice, setAdvancedOpenChoice] = useState<boolean | null>(null);
  const initializedDraftIdentityRef = useRef("");

  const linked = Boolean(String(linkedProfileId || "").trim());
  const effectiveLinked = linked && !pendingConvertToCustom;

  const [secretEditorOpen, setSecretEditorOpen] = useState(false);

  const {
    currentCategory,
    isNativeActor,
    category,
    nativeSwitchVisited,
    managedSwitchVisited,
    webSwitchVisited,
    sourceDirectory,
    setSourceDirectory,
    changeCategory,
  } = useEditActorCategory({
    isOpen,
    groupId,
    actorId,
    savedRuntime,
    savedActor,
    runtimes,
    runtime,
    command,
    runtimeMode,
    editMode,
    linked,
    pendingConvertToCustom,
    attachProfileId,
    secretEditorOpen,
    onChangeRuntime,
    onChangeCommand,
    onChangeRuntimeMode: setRuntimeMode,
    onChangeEditMode: setEditMode,
    onChangePendingConvertToCustom: setPendingConvertToCustom,
    onChangeAttachProfileId: setAttachProfileId,
    onError: setSecretsError,
  });

  const {
    secretKeys,
    secretMasks,
    secretChanges,
    setSecretChanges,
    secretsRefreshing,
    secretKeysLoadFailed,
    refreshSecretKeys,
    markSecretsSaved,
  } = useEditActorSecrets({
    isOpen,
    identity,
    groupId,
    actorId,
    runtime,
    isNativeActor,
    editMode,
    linked,
    effectiveLinked,
    pendingConvertToCustom,
    linkedProfileId,
    linkedProfileScope,
    linkedProfileOwner,
    onError: setSecretsError,
  });

  const {
    avatarBusy,
    setAvatarBusy,
    badgePending,
    handlePendingBadgeChange,
    handleUploadAvatar,
    handleApplyAvatarBadge,
    handleClearAvatar,
    applyPendingBadge,
  } = useEditActorAvatar({
    isOpen,
    groupId,
    actorId,
    savedActor,
    avatarVisitRef,
    onAvatarChanged,
    onError: setSecretsError,
    onNotice: setLocalNotice,
    onConflict: () => setManagedSwitchBlocked(true),
  });

  const editFallbackWorkspaceTrust = useFallbackWorkspaceTrust({
    enabled: Boolean(
      isOpen && groupId && category === "managed" && !fallbackLocked && !fallbackReplacingRuntime,
    ),
    groupId,
    fallbackValue: fallbackProfileKey,
    profiles: actorProfiles,
    scopeKey: defaultScopeKey || activeScopeKey,
    initialTrust:
      fallbackProfileKey === savedFallbackProfileKey && defaultScopeKey === savedDefaultScopeKey
        ? savedActor?.fallback_workspace_trust
        : undefined,
  });
  const attachedScopes = scopes.filter((scope) => scope.scope_key && scope.url);
  const scopeUnavailable = Boolean(
    category !== "web" &&
    defaultScopeKey &&
    !attachedScopes.some((scope) => scope.scope_key === defaultScopeKey),
  );

  const selectableActorProfiles = useMemo(
    () =>
      category === "native"
        ? actorProfiles
        : actorProfiles.filter(
            (profile) => isWebModelRuntime(profile.runtime) === (category === "web"),
          ),
    [actorProfiles, category],
  );
  const selectedProfile = useMemo(
    () =>
      selectableActorProfiles.find(
        (profile) => actorProfileIdentityKey(profile) === String(attachProfileId || "").trim(),
      ),
    [selectableActorProfiles, attachProfileId],
  );
  const conversationRuntime =
    editMode === "profile" ? selectedProfile?.runtime || runtime : runtime;
  const stagingGrok =
    conversationRuntime === "grok_web_model" && conversationRuntime !== savedRuntime;
  const grokTargetChanged =
    conversationRuntime === "grok_web_model" && (stagingGrok || grokBotUrl !== undefined);
  const applyRunningTarget = grokTargetChanged && (connectionEnabled ?? isRunning);

  const openSharedSettings = () => {
    const trigger = document.activeElement;
    sharedSettingsTriggerRef.current =
      trigger instanceof HTMLElement && modalRef.current?.contains(trigger) ? trigger : null;
    setSharedSettingsRequested(true);
    openSettingsTarget({
      scope: "global",
      tab: "webModels",
      webModelProvider: conversationRuntime === "grok_web_model" ? "grok_web" : "chatgpt_web",
      webModelSection: conversationRuntime === "web_model" ? "login" : "connector",
    });
  };

  const launchChanges = buildActorSecretSaveChanges(secretChanges);
  const hasSecretChanges =
    launchChanges.clear ||
    launchChanges.unsetKeys.length > 0 ||
    Object.keys(launchChanges.setVars).length > 0;
  const capabilityAutoload = parseCapabilityIdInput(capabilityAutoloadText);
  const {
    capabilityChanged,
    basicsChanged,
    fallbackChanged,
    otherChanges,
    formChanges,
    hasChanges,
    showSaveAndRestart,
    promoteSaveAndRestart,
  } = computeEditActorDirtyState({
    title,
    actorNotes,
    command,
    capabilityAutoload,
    baseline: baseline.current,
    isRunning,
    isNativeActor,
    category,
    editMode,
    runtime,
    runtimeMode,
    acpPluginId,
    savedRuntime,
    savedActor,
    linked,
    linkedProfileId,
    linkedProfileScope,
    linkedProfileOwner,
    attachProfileId,
    selectedProfile,
    pendingConvertToCustom,
    defaultScopeKey,
    savedDefaultScopeKey,
    scopeUnavailable,
    hasSecretChanges,
    secretEditorOpen,
    grokTargetChanged,
    applyRunningTarget,
    stagingGrok,
    fallbackLocked,
    fallbackReplacingRuntime,
    fallbackProfileKey,
    savedFallbackProfileKey,
    badgePending,
  });
  const showRuntimeSetup = !effectiveLinked && editMode === "custom" && runtime === "custom";
  const editAdvancedTabIds: AdvancedTabId[] = [
    ...(editMode === "custom" && !isWebModelRuntime(runtime) ? ["launch" as const] : []),
    "capabilities",
    ...(editMode === "custom" ? ["profile" as const] : []),
  ];
  const activeAdvancedTab =
    advancedTab && editAdvancedTabIds.includes(advancedTab) ? advancedTab : editAdvancedTabIds[0];
  const selectedProfileName = String(selectedProfile?.name || "").trim();

  const deepSeekError =
    runtime === "deepseek" && editMode === "custom"
      ? deepSeekSettingsError(secretChanges.setVars)
      : "";

  const { saveAsProfile, submit } = useEditActorSubmit({
    confirmSave,
    groupId,
    actorId,
    identity,
    initializedDraftIdentityRef,
    busy,
    scopeUnavailable,
    directoryBusy,
    deepSeekError,
    secretEditorOpen,
    editMode,
    runtime,
    runtimeMode,
    acpPluginId,
    savedRuntime,
    savedActor,
    currentCategory,
    category,
    canSwitch,
    managedSwitchBlocked,
    fallbackLocked,
    fallbackReplacingRuntime,
    fallbackChanged,
    fallbackProfileKey,
    actorProfiles,
    selectedProfile,
    linked,
    effectiveLinked,
    pendingConvertToCustom,
    attachProfileId,
    linkedProfileId,
    linkedProfileScope,
    linkedProfileOwner,
    basicsChanged,
    actorNotesBusy,
    capabilityChanged,
    capabilityAutoload,
    defaultScopeKey,
    secretChanges,
    launchChanges,
    hasSecretChanges,
    baselineCommand: baseline.current.command,
    grokTargetChanged,
    grokBotUrl,
    applyRunningTarget,
    stagingGrok,
    onSave,
    onSaveAndRestart,
    onSaveAsProfile,
    onSetSecretsBusy: setSecretsBusy,
    onSetSecretsError: setSecretsError,
    onSetLocalNotice: setLocalNotice,
    onSetManagedSwitchBlocked: setManagedSwitchBlocked,
    onResetSecretChanges: () => setSecretChanges(emptyActorSecretChanges()),
    onAttachSavedProfile: (profileId, profileName) => {
      setPendingConvertToCustom(false);
      setEditMode("profile");
      setAttachProfileId(actorProfileIdentityKey({ id: profileId, scope: "global", owner_id: "" }));
      setLocalNotice(t("profileSelectedPendingSave", { name: profileName }));
    },
    onMarkSecretsSaved: markSecretsSaved,
  });

  useEffect(() => {
    if (!isOpen) {
      initializedDraftIdentityRef.current = "";
      return;
    }
    const hasLinked = Boolean(String(linkedProfileId || "").trim());
    if (initializedDraftIdentityRef.current === identity) {
      // A partial save updates the persisted Profile link, not the edit session.
      if (!hasLinked) setPendingConvertToCustom(false);
      return;
    }
    initializedDraftIdentityRef.current = identity;
    setRuntimeMode(savedActor?.runtime_mode || "default");
    setAcpPluginId(savedActor?.acp_plugin_id || "");
    setManagedSwitchBlocked(false);
    setManagedSwitchDone(false);
    setWebSetupRuntime("");
    setDefaultScopeKey(savedDefaultScopeKey);
    setAdvancedTab(null);
    setAdvancedOpenChoice(null);
    setEditMode(hasLinked ? "profile" : "custom");
    setPendingConvertToCustom(false);
    setAttachProfileId(
      hasLinked
        ? actorProfileIdentityKey({
            id: String(linkedProfileId || "").trim(),
            scope: linkedProfileScope || "global",
            owner_id: linkedProfileOwner || "",
          })
        : "",
    );
    setLocalNotice("");
    setAvatarBusy("");
    setSecretsError("");
  }, [
    identity,
    isOpen,
    linkedProfileId,
    linkedProfileOwner,
    linkedProfileScope,
    savedActor?.acp_plugin_id,
    savedActor?.runtime_mode,
    savedDefaultScopeKey,
    setAcpPluginId,
    setAvatarBusy,
  ]);

  useEffect(() => {
    if (!isOpen) return;
    setCapabilitiesPrimed(false);
  }, [isOpen, groupId, actorId]);

  // 打开备用态编辑弹窗时收起可能残留的全局切换 toast，避免和弹窗内状态行重复。
  useEffect(() => {
    if (isOpen && fallbackLocked) {
      useUIStore.getState().dismissNotice();
    }
  }, [isOpen, fallbackLocked]);

  if (!isOpen) return null;

  const rtInfo = runtimes.find((r) => r.name === runtime);
  const available = rtInfo?.mode_availability?.[runtimeMode] ?? rtInfo?.available ?? false;
  const defaultCommand = runtimeCommandHint(runtime, runtimeMode, rtInfo?.recommended_command);
  const requireCommand =
    !effectiveLinked &&
    editMode === "custom" &&
    !isWebModelRuntime(runtime) &&
    runtime !== "acp_plugin" &&
    (runtime === "custom" || !available);
  const selectAdvancedTab = (id: string) => {
    const next = id as AdvancedTabId;
    setAdvancedTab(next);
    if (next === "capabilities") setCapabilitiesPrimed(true);
  };
  // Required manual setup must be seen, so it opens the section until the user closes it.
  const advancedOpen = advancedOpenChoice ?? showRuntimeSetup;
  const commandChangedInAdvanced =
    !effectiveLinked &&
    editMode === "custom" &&
    !isWebModelRuntime(runtime) &&
    runtime !== "custom" &&
    command.trim() !== baseline.current.command.trim();
  const advancedSummary = [
    ...(commandChangedInAdvanced ? [t("advancedChanged.command")] : []),
    ...(hasSecretChanges || secretEditorOpen ? [t("secretsSection", "Environment variables")] : []),
    ...(capabilityChanged ? [t("capabilitiesSection", "Capabilities")] : []),
  ].join(" · ");

  const convertToCustomDraft = () => {
    if (!linked || busy === "actor-update") return;
    setSecretsError("");
    setLocalNotice("");
    setPendingConvertToCustom(true);
    setEditMode("custom");
    setRuntimeMode(savedActor?.runtime_mode || "default");
  };

  /** Footer saves: settle pending initials, then save the form (or restart) or close. */
  const saveFromFooter = async (restart: boolean) => {
    if (submitting.current) return;
    submitting.current = true;
    try {
      if (!(await applyPendingBadge(formChanges || restart))) return;
      if (formChanges || restart) await submit(restart);
      else closeEdit();
    } finally {
      submitting.current = false;
    }
  };

  const saveDisabled =
    Boolean(deepSeekError) ||
    fallbackSwitching ||
    connectionBusy ||
    busy === "actor-update" ||
    avatarBusy !== "" ||
    secretsBusy ||
    secretsRefreshing ||
    actorNotesBusy ||
    actorNotesError ||
    scopeUnavailable ||
    directoryBusy ||
    (grokTargetChanged && !grokBotUrl?.trim()) ||
    (grokTargetChanged && connectionUnresolved) ||
    (editMode === "custom" && effectiveLinked) ||
    (editMode === "custom" && requireCommand && !command.trim()) ||
    (editMode === "profile" && !String(attachProfileId || "").trim());

  const closeDisabled =
    busy === "actor-update" || secretsBusy || connectionBusy || avatarBusy !== "";

  function closeEdit() {
    if (closeDisabled) return;
    onCancel();
  }

  function openSwitchedWebSetup(targetRuntime: string) {
    if (!savedActor) return;
    const expected = actorGenerationIdentity(savedActor);
    onCancel();
    window.setTimeout(() => {
      const result = openWebSetup(groupId, actorId, targetRuntime, expected);
      if (result !== "opened")
        useUIStore
          .getState()
          .showNotice({
            message: t(
              result === "editor_open"
                ? "runtimeSwitch.closeEditorFirst"
                : "runtimeSwitch.refreshFailed",
            ),
          });
    }, 0);
  }

  const switchVisit = avatarVisitRef.current;

  const renderSwitchControls = (targetKind: "native" | "managed" | "web") =>
    savedActor && canSwitch ? (
      <RuntimeSwitchControls
        key={`${groupId}/${actorId}/${targetKind}`}
        groupId={groupId}
        actor={savedActor}
        targetKind={targetKind}
        dirty={
          isNativeActor
            ? basicsChanged || actorNotesBusy || actorNotesError || savedActorNotes === undefined
            : hasChanges || actorNotesBusy || actorNotesError
        }
        disabled={
          busy === "actor-update" || avatarBusy !== "" || switchPending || managedSwitchBlocked
        }
        onOutcomeUnknown={() => setManagedSwitchBlocked(true)}
        onSwitched={() => {
          setManagedSwitchBlocked(true);
          setManagedSwitchDone(true);
        }}
        onWebSetupReady={(targetRuntime) => {
          if (avatarVisitRef.current === switchVisit) setWebSetupRuntime(targetRuntime);
        }}
        runtimes={runtimes}
        profiles={actorProfiles}
        profilesBusy={actorProfilesBusy}
        scopes={scopes}
        activeScopeKey={activeScopeKey}
        onRequestProfiles={onRequestActorProfiles}
        onCurrentSourceDirectory={isNativeActor ? setSourceDirectory : undefined}
      />
    ) : null;

  return (
    <ModalFrame
      isOpen={isOpen && !suspended}
      isDark={isDark}
      placement="right"
      onClose={closeEdit}
      titleId="edit-actor-title"
      title={
        <div>
          <div className="text-lg font-semibold text-[var(--color-text-primary)]">
            {t("editAgent", {
              actorId: String(savedActor?.title || title || actorId).trim() || actorId,
            })}
          </div>
        </div>
      }
      closeAriaLabel={t("common:close")}
      closeDisabled={closeDisabled}
      panelClassName={ACTOR_DRAWER_PANEL_CLASS}
      modalRef={modalRef}
      footerActions={
        <EditActorFooter
          secretsError={secretsError}
          noticeText={String(localNotice || inlineNotice || "").trim()}
          webSetupRuntime={webSetupRuntime}
          isNativeView={isNativeActor || category === "native"}
          isNativeActor={isNativeActor}
          managedSwitchDone={managedSwitchDone}
          basicsChanged={basicsChanged}
          badgePending={badgePending}
          hasChanges={hasChanges}
          otherChanges={otherChanges}
          showSaveAndRestart={showSaveAndRestart}
          promoteSaveAndRestart={promoteSaveAndRestart}
          applyRunningTarget={applyRunningTarget}
          stagingGrok={stagingGrok}
          canSaveBasics={Boolean(onSaveBasics)}
          nativeNotesMissing={savedActorNotes === undefined}
          actorNotesBusy={actorNotesBusy}
          actorNotesError={actorNotesError}
          switchPending={switchPending}
          managedSwitchBlocked={managedSwitchBlocked}
          saveDisabled={saveDisabled}
          saving={busy === "actor-update"}
          closeDisabled={closeDisabled}
          cancelNativeDisabled={busy === "actor-update" || secretsBusy || avatarBusy !== ""}
          onOpenSwitchedWebSetup={openSwitchedWebSetup}
          onClose={closeEdit}
          onSaveNativeBasics={() => {
            void (async () => {
              if (!(await applyPendingBadge(basicsChanged))) return;
              if (!basicsChanged) {
                closeEdit();
                return;
              }
              await onSaveBasics?.().catch((error: unknown) =>
                setSecretsError(error instanceof Error ? error.message : t("saveFailed")),
              );
            })();
          }}
          onSaveFromFooter={(restart) => void saveFromFooter(restart)}
        />
      }
    >
      {savedActor ? <RuntimeSwitchPendingNotice actor={savedActor} groupId={groupId} /> : null}
      <div className="flex-1 min-h-0 overflow-y-auto scrollbar-hide bg-[var(--color-bg-primary)] px-4 py-4 sm:px-5">
        <fieldset
          disabled={
            secretsBusy ||
            connectionBusy ||
            busy === "actor-update" ||
            avatarBusy !== "" ||
            managedSwitchBlocked
          }
          aria-busy={busy === "actor-update" || actorNotesBusy || avatarBusy !== ""}
          className="w-full min-w-0 space-y-4"
        >
          <EditActorQuickActions
            actor={savedActor}
            isRunning={isRunning}
            runtime={savedRuntime}
            disabled={closeDisabled || switchPending || managedSwitchBlocked}
            onToggleEnabled={onToggleEnabled}
            onRelaunch={onRelaunch}
            onRemove={
              onRemove
                ? () => {
                    onCancel();
                    onRemove();
                  }
                : undefined
            }
          />
          <ActorConfigForm
            identity={
              <EditActorIdentitySection
                actorId={actorId}
                avatarUrl={avatarUrl}
                avatarBadge={avatarBadge}
                hasCustomAvatar={hasCustomAvatar}
                runtime={runtime}
                title={title}
                isDark={isDark}
                groupRole={groupRole}
                savedActor={savedActor}
                busy={busy}
                avatarBusy={avatarBusy}
                switchPending={switchPending}
                setForemanBlockedReason={setForemanBlockedReason}
                onChangeTitle={onChangeTitle}
                onSelectFile={(file) => void handleUploadAvatar(file)}
                onApplyBadge={(payload) => void handleApplyAvatarBadge(payload)}
                onDraftBadgeChange={handlePendingBadgeChange}
                onResetAvatar={() => void handleClearAvatar()}
                onSetForeman={onSetForeman}
                onError={setSecretsError}
              />
            }
            runtime={
              <EditActorRuntimeSection
                groupId={groupId}
                actorId={actorId}
                savedActor={savedActor}
                isNativeActor={isNativeActor}
                category={category}
                currentCategory={currentCategory}
                canSwitch={canSwitch}
                busy={busy}
                switchPending={switchPending}
                managedSwitchBlocked={managedSwitchBlocked}
                nativeSwitchVisited={nativeSwitchVisited}
                managedSwitchVisited={managedSwitchVisited}
                webSwitchVisited={webSwitchVisited}
                fallbackLocked={fallbackLocked}
                fallbackReplacingRuntime={fallbackReplacingRuntime}
                fallbackSwitching={fallbackSwitching}
                fallbackPrimaryUnavailable={fallbackPrimaryUnavailable}
                fallbackProfileKey={fallbackProfileKey}
                fallbackChanged={fallbackChanged}
                defaultScopeKey={defaultScopeKey}
                savedDefaultScopeKey={savedDefaultScopeKey}
                editFallbackWorkspaceTrust={editFallbackWorkspaceTrust}
                editMode={editMode}
                effectiveLinked={effectiveLinked}
                secretEditorOpen={secretEditorOpen}
                attachProfileId={attachProfileId}
                selectableActorProfiles={selectableActorProfiles}
                selectedProfile={selectedProfile}
                selectedProfileName={selectedProfileName}
                actorProfiles={actorProfiles}
                actorProfilesBusy={actorProfilesBusy}
                actorProfilesError={actorProfilesError}
                runtimes={runtimes}
                runtime={runtime}
                runtimeMode={runtimeMode}
                command={command}
                defaultCommand={defaultCommand}
                acpPlugins={acpPlugins}
                acpPluginsLoading={acpPluginsLoading}
                acpPluginId={acpPluginId}
                secretKeys={secretKeys}
                secretChanges={secretChanges}
                secretsBusy={secretsBusy}
                secretsRefreshing={secretsRefreshing}
                secretKeysLoadFailed={secretKeysLoadFailed}
                stagingGrok={stagingGrok}
                grokBotUrl={grokBotUrl}
                renderSwitchControls={renderSwitchControls}
                onChangeCategory={changeCategory}
                onChangeEditMode={setEditMode}
                onClearPendingConvertAndNotice={() => {
                  setPendingConvertToCustom(false);
                  setLocalNotice("");
                }}
                onRequestActorProfiles={onRequestActorProfiles}
                onChangeAttachProfileId={setAttachProfileId}
                onConvertToCustomDraft={convertToCustomDraft}
                onChangeRuntime={onChangeRuntime}
                onChangeRuntimeMode={setRuntimeMode}
                onChangeCommand={onChangeCommand}
                onChangeAcpPluginId={setAcpPluginId}
                onChangeSecretChanges={setSecretChanges}
                onChangeFallbackProfileKey={setFallbackProfileKey}
                onChangeGrokBotUrl={setGrokBotUrl}
                onOpenSharedSettings={openSharedSettings}
                onChooseNewRuntime={() => {
                  setSecretsError("");
                  setFallbackReplacingRuntime(true);
                }}
                onSetFallbackSwitching={setFallbackSwitching}
                onSetFallbackPrimaryUnavailable={setFallbackPrimaryUnavailable}
                onError={setSecretsError}
                onNotice={setLocalNotice}
                onCancel={onCancel}
              />
            }
            directory={
              <EditActorDirectorySection
                isOpen={isOpen}
                groupId={groupId}
                actorId={actorId}
                isNativeActor={isNativeActor}
                sourceDirectory={sourceDirectory}
                scopes={scopes}
                attachedScopes={attachedScopes}
                activeScopeKey={activeScopeKey}
                defaultScopeKey={defaultScopeKey}
                savedDefaultScopeKey={savedDefaultScopeKey}
                busy={busy}
                onChangeDefaultScopeKey={setDefaultScopeKey}
                onScopeAttached={onScopeAttached}
                onBusyChange={setDirectoryBusy}
              />
            }
            notes={
              <EditActorNotesSection
                actorNotes={actorNotes}
                actorNotesBusy={actorNotesBusy}
                actorNotesError={actorNotesError}
                busy={busy}
                onChangeActorNotes={onChangeActorNotes}
                onRetryActorNotes={onRetryActorNotes}
              />
            }
            advanced={
              !isNativeActor && category !== "native" ? (
                <EditActorAdvancedSection
                  isDark={isDark}
                  runtime={runtime}
                  runtimeMode={runtimeMode}
                  editMode={editMode}
                  command={command}
                  defaultCommand={defaultCommand}
                  showRuntimeSetup={showRuntimeSetup}
                  linked={linked}
                  pendingConvertToCustom={pendingConvertToCustom}
                  showProfileToCustomSecretsHint={currentCategory === "managed"}
                  secretKeys={secretKeys}
                  secretMasks={secretMasks}
                  secretChanges={secretChanges}
                  secretsBusy={secretsBusy}
                  secretsRefreshing={secretsRefreshing}
                  secretKeysLoadFailed={secretKeysLoadFailed}
                  capabilityAutoload={capabilityAutoload}
                  capabilitiesPrimed={capabilitiesPrimed}
                  advancedOpen={advancedOpen}
                  advancedSummary={advancedSummary}
                  editAdvancedTabIds={editAdvancedTabIds}
                  activeAdvancedTab={activeAdvancedTab}
                  busy={busy}
                  onOpenChange={setAdvancedOpenChoice}
                  onSelectTab={selectAdvancedTab}
                  onChangeRuntimeMode={(mode) => {
                    setRuntimeMode(mode);
                    if (commandChangesWithMode(runtime) && command.trim() === defaultCommand) {
                      onChangeCommand(runtimeCommandHint(runtime, mode));
                    }
                  }}
                  onChangeCommand={onChangeCommand}
                  onRefreshSecrets={() => void refreshSecretKeys()}
                  onChangeSecrets={setSecretChanges}
                  onSecretDraftOpenChange={setSecretEditorOpen}
                  onChangeCapabilityAutoloadText={onChangeCapabilityAutoloadText}
                  onSaveAsProfile={() => void saveAsProfile()}
                />
              ) : null
            }
          />

          {isWebModelRuntime(conversationRuntime) && conversationRuntime === savedRuntime && (
            <EditWebModelConversationSection
              conversationRef={conversationRef}
              conversationRuntime={conversationRuntime}
              groupId={groupId}
              actorId={actorId}
              isDark={isDark}
              isVisible={!suspended}
              isRunning={isRunning}
              canAccessGlobalSettings={canAccessGlobalSettings}
              saving={secretsBusy || busy === "actor-update"}
              grokBotUrl={grokBotUrl}
              onOpenSharedSettings={openSharedSettings}
              onGrokDraftChange={setGrokBotUrl}
              onEnabledChange={setConnectionEnabled}
              onUnresolvedChange={setConnectionUnresolved}
              onBusyChange={setConnectionBusy}
            />
          )}
        </fieldset>
      </div>
      <PendingJumpNotice />
    </ModalFrame>
  );
}
