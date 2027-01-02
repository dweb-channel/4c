import { useCallback, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { Actor, GroupDoc, GroupMeta, RuntimeInfo, SupportedRuntime } from "../../types";
import type { CreatedNativeActorNavigation } from "../../hooks/useAppTabState";
import { useGroupStore, useModalStore } from "../../stores";
import type { ActorEditorSection, ModalKey, RuntimeDetectionStatus } from "./types";
import { actorGenerationIdentity, sameActorConfiguration } from "../../utils/actorIdentity";
import { installedRuntimeFor } from "../../utils/installedRuntime";
import * as api from "../../services/api";
import { ActorConfigModal } from "../modals/ActorConfigModal";
import { useAppModalActorActions } from "../modals/useAppModalActorActions";
import { useActorSaveConfirmation } from "../modals/actorConfig/useActorSaveConfirmation";

interface AppModalActorModalsProps {
  selectedGroupId: string;
  groups: GroupMeta[];
  groupDoc: GroupDoc | null;
  actors: Actor[];
  runtimes: RuntimeInfo[];
  runtimeDetectionStatus: RuntimeDetectionStatus;
  isDark: boolean;
  busy: string;
  setBusy: (busy: string) => void;
  showError: (msg: string) => void;
  showNotice: (notice: { message: string }) => void;
  addActorModalOpen: boolean;
  existingSessionsGroupId: string | null;
  editingActor: Actor | null;
  editingActorSection: ActorEditorSection;
  setEditingActor: (actor: Actor | null) => void;
  closeModal: (modal: ModalKey) => void;
  refreshActors: (groupId?: string) => Promise<void>;
  onSelectGroup?: (groupId: string) => void;
  onNativeActorCreated?: (visit: CreatedNativeActorNavigation) => void;
  onToggleActorEnabled?: (actor: Actor, isRunning?: boolean) => void;
  onRelaunchActor?: (actor: Actor) => void;
  onRemoveActor?: (actor: Actor) => void;
  onActorScopeAttached: (groupId: string, scope: api.AttachScopeResult["scope"]) => void;
  editActorRuntime: SupportedRuntime;
  editActorCommand: string;
  editActorTitle: string;
  editActorNotes: string;
  editActorCapabilityAutoloadText: string;
  setEditActorRuntime: (runtime: SupportedRuntime) => void;
  setEditActorCommand: (command: string) => void;
  setEditActorTitle: (title: string) => void;
  setEditActorNotes: (notes: string) => void;
  setEditActorCapabilityAutoloadText: (text: string) => void;
  newActorId: string;
  newActorRole: "peer" | "foreman";
  newActorRuntime: SupportedRuntime;
  newActorCommand: string;
  newActorUseDefaultCommand: boolean;
  newActorSecretsSetText: string;
  newActorCapabilityAutoloadText: string;
  newActorNotes: string;
  newActorUseProfile: boolean;
  newActorProfileId: string;
  addActorError: string;
  setNewActorId: (id: string) => void;
  setNewActorRole: (role: "peer" | "foreman") => void;
  setNewActorRuntime: (runtime: SupportedRuntime) => void;
  setNewActorCommand: (command: string) => void;
  setNewActorUseDefaultCommand: (useDefault: boolean) => void;
  setNewActorSecretsSetText: (text: string) => void;
  setNewActorCapabilityAutoloadText: (text: string) => void;
  setNewActorNotes: (notes: string) => void;
  setNewActorUseProfile: (useProfile: boolean) => void;
  setNewActorProfileId: (profileId: string) => void;
  setAddActorError: (error: string) => void;
  resetAddActorForm: () => void;
}

export function AppModalActorModals(props: AppModalActorModalsProps) {
  const {
    selectedGroupId,
    groups,
    groupDoc,
    actors,
    runtimes,
    runtimeDetectionStatus,
    isDark,
    busy,
    setBusy,
    showError,
    showNotice,
    addActorModalOpen,
    existingSessionsGroupId,
    editingActor,
    editingActorSection,
    setEditingActor,
    closeModal,
    refreshActors,
    onSelectGroup,
    onNativeActorCreated,
    onToggleActorEnabled,
    onRelaunchActor,
    onRemoveActor,
    onActorScopeAttached,
    editActorRuntime,
    editActorCommand,
    editActorTitle,
    editActorNotes,
    editActorCapabilityAutoloadText,
    setEditActorRuntime,
    setEditActorCommand,
    setEditActorTitle,
    setEditActorNotes,
    setEditActorCapabilityAutoloadText,
    newActorId,
    newActorRole,
    newActorRuntime,
    newActorCommand,
    newActorUseDefaultCommand,
    newActorSecretsSetText,
    newActorCapabilityAutoloadText,
    newActorNotes,
    newActorUseProfile,
    newActorProfileId,
    addActorError,
    setNewActorId,
    setNewActorRole,
    setNewActorRuntime,
    setNewActorCommand,
    setNewActorUseDefaultCommand,
    setNewActorSecretsSetText,
    setNewActorCapabilityAutoloadText,
    setNewActorNotes,
    setNewActorUseProfile,
    setNewActorProfileId,
    setAddActorError,
    resetAddActorForm,
  } = props;
  const { t } = useTranslation(["actors", "chat", "modals"]);

  const sharedGroup =
    groupDoc?.group_id === selectedGroupId
      ? groupDoc.shared_group
      : groups.find((group) => group.group_id === selectedGroupId)?.shared;
  const memberHandle = sharedGroup?.owner === false ? sharedGroup.handle : undefined;
  // Only the owner's instance supplies the shared Group's foreman.
  const creationRole = memberHandle ? "peer" : newActorRole;
  const { confirmSave, saveDialog } = useActorSaveConfirmation(selectedGroupId, editingActor);
  const {
    actorProfiles,
    actorProfilesBusy,
    actorProfilesError,
    editActorNotesBusy,
    editActorNotesError,
    savedActorNotes,
    retryEditActorNotes,
    loadActorProfiles,
    handleSaveEditActorOnly,
    handleSaveEditActorAndRestart,
    handleSaveEditActorBasics,
    handleSetEditActorForeman,
    handleSaveEditActorAsProfile,
    handleAddActor,
    handleSaveNewActorAsProfile,
    suggestedActorId,
    canAddActor,
    addActorDisabledReason,
    handleCloseAddActor,
    handleCancelEditActor,
  } = useAppModalActorActions({
    confirmSave,
    selectedGroupId,
    memberHandle,
    actors,
    runtimes,
    runtimeDetectionStatus,
    busy,
    setBusy,
    showError,
    showNotice,
    addActorModalOpen,
    editingActor,
    setEditingActor,
    closeModal,
    refreshActors,
    onNativeActorCreated,
    editActorRuntime,
    editActorCommand,
    editActorTitle,
    editActorNotes,
    editActorCapabilityAutoloadText,
    setEditActorNotes,
    newActorId,
    newActorRole: creationRole,
    newActorRuntime,
    newActorCommand,
    newActorUseDefaultCommand,
    newActorSecretsSetText,
    newActorCapabilityAutoloadText,
    newActorNotes,
    newActorUseProfile,
    newActorProfileId,
    setAddActorError,
    resetAddActorForm,
    t,
  });

  // The form opens on Codex. When Codex is not installed but another command-line runtime is, as
  // for someone with only Claude Code, show that one instead of a disabled Add. Detection can finish
  // after the reader has started, so leave the runtime alone once they have picked one themselves
  // (the same one included), or while they use their own command or a Runtime Profile.
  const newActorRuntimePickedRef = useRef(false);
  useEffect(() => {
    if (addActorModalOpen) newActorRuntimePickedRef.current = false;
  }, [addActorModalOpen]);
  useEffect(() => {
    if (!addActorModalOpen || runtimeDetectionStatus !== "ready") return;
    if (newActorRuntimePickedRef.current || !newActorUseDefaultCommand || newActorUseProfile)
      return;
    const installed = installedRuntimeFor(newActorRuntime, runtimes);
    if (!installed || installed === newActorRuntime) return;
    // As when the reader switches: a command typed for the old runtime must not come back with it.
    setNewActorRuntime(installed);
    setNewActorCommand(
      String(runtimes.find((item) => item.name === installed)?.recommended_command || "").trim(),
    );
  }, [
    addActorModalOpen,
    newActorRuntime,
    newActorUseDefaultCommand,
    newActorUseProfile,
    runtimeDetectionStatus,
    runtimes,
    setNewActorCommand,
    setNewActorRuntime,
  ]);
  const pickNewActorRuntime = useCallback(
    (runtime: SupportedRuntime) => {
      newActorRuntimePickedRef.current = true;
      setNewActorRuntime(runtime);
    },
    [setNewActorRuntime],
  );

  const hasForeman = actors.some((a) => a.role === "foreman");
  // The editor keeps its draft while the member list refreshes, so the Group role comes
  // from the current list and not from the copy taken when the editor opened. A member
  // removed and added again under the same ID is someone else: no role change for it here.
  const editingGeneration = editingActor ? actorGenerationIdentity(editingActor) : undefined;
  const editingRosterActor = editingGeneration
    ? actors.find(
        (actor) =>
          actor.id === editingActor?.id && actorGenerationIdentity(actor) === editingGeneration,
      )
    : undefined;
  // Every listed member, disabled ones included, must be seen stopped; the daemon checks
  // again, internal members included.
  const membersSeenStopped = actors.length > 0 && actors.every((a) => a.running === false);

  return (
    <>
      {saveDialog}
      <ActorConfigModal
        mode="edit"
        confirmSave={confirmSave}
        initialSection={editingActorSection}
        isOpen={!!editingActor}
        isDark={isDark}
        busy={busy}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        scopes={groupDoc?.group_id === selectedGroupId ? groupDoc.scopes : undefined}
        activeScopeKey={
          groupDoc?.group_id === selectedGroupId ? groupDoc.active_scope_key : undefined
        }
        onScopeAttached={groupDoc?.group_id === selectedGroupId ? onActorScopeAttached : undefined}
        actorId={editingActor?.id || ""}
        groupRole={editingRosterActor?.role || editingActor?.role || "peer"}
        avatarUrl={editingActor?.avatar_url || undefined}
        avatarBadge={editingActor?.avatar_badge || undefined}
        hasCustomAvatar={!!editingActor?.has_custom_avatar}
        isRunning={
          editingRosterActor?.running ?? editingActor?.running ?? editingActor?.enabled ?? false
        }
        savedRuntime={editingActor?.runtime || "codex"}
        savedActor={editingActor || undefined}
        savedActorNotes={savedActorNotes}
        runtimes={runtimes}
        runtime={editActorRuntime}
        onChangeRuntime={setEditActorRuntime}
        command={editActorCommand}
        onChangeCommand={setEditActorCommand}
        title={editActorTitle}
        onChangeTitle={setEditActorTitle}
        actorNotes={editActorNotes}
        onChangeActorNotes={setEditActorNotes}
        actorNotesBusy={editActorNotesBusy}
        actorNotesError={editActorNotesError}
        onRetryActorNotes={retryEditActorNotes}
        capabilityAutoloadText={editActorCapabilityAutoloadText}
        onChangeCapabilityAutoloadText={setEditActorCapabilityAutoloadText}
        onSave={handleSaveEditActorOnly}
        onSaveAndRestart={handleSaveEditActorAndRestart}
        onSaveBasics={handleSaveEditActorBasics}
        onSetForeman={editingRosterActor ? handleSetEditActorForeman : undefined}
        setForemanBlockedReason={
          editingRosterActor?.runtime_retired
            ? t("common:daemonErrors.runtime_retired")
            : groupDoc?.group_id === selectedGroupId &&
                groupDoc?.state === "stopped" &&
                groupDoc.running === false &&
                membersSeenStopped
              ? undefined
              : t("actors:setForemanStopFirst")
        }
        linkedProfileId={String(editingActor?.profile_id || "") || undefined}
        linkedProfileScope={
          (String(editingActor?.profile_scope || "global").trim() || "global") as "global" | "user"
        }
        linkedProfileOwner={String(editingActor?.profile_owner || "").trim() || undefined}
        actorProfiles={actorProfiles}
        actorProfilesBusy={actorProfilesBusy}
        actorProfilesError={actorProfilesError}
        onRequestActorProfiles={loadActorProfiles}
        onSaveAsProfile={handleSaveEditActorAsProfile}
        onAvatarChanged={async (updated, previous) => {
          const current = useModalStore.getState().editingActor;
          const sameVisit =
            useGroupStore.getState().selectedGroupId === selectedGroupId &&
            current &&
            previous &&
            current.updated_at === previous.updated_at &&
            sameActorConfiguration(current, previous) &&
            // Listing computes the effective role from Group order, while an
            // actor_update response can contain the absent stored role.
            sameActorConfiguration(previous, { ...updated, role: previous.role }) &&
            typeof updated.updated_at === "string";
          if (sameVisit) {
            setEditingActor(
              api.actorWithAvatar(selectedGroupId || "", {
                ...current,
                updated_at: updated.updated_at,
                avatar_asset_path: updated.avatar_asset_path,
                avatar_badge: updated.avatar_badge,
              }),
            );
          }
          await refreshActors(selectedGroupId || undefined);
          return Boolean(sameVisit);
        }}
        onToggleEnabled={
          editingRosterActor &&
          typeof editingRosterActor.running === "boolean" &&
          onToggleActorEnabled
            ? () => onToggleActorEnabled(editingRosterActor, editingRosterActor.running)
            : undefined
        }
        onRelaunch={
          editingRosterActor?.running && onRelaunchActor
            ? () => onRelaunchActor(editingRosterActor)
            : undefined
        }
        onRemove={
          editingRosterActor && onRemoveActor ? () => onRemoveActor(editingRosterActor) : undefined
        }
        onCancel={handleCancelEditActor}
      />

      <ActorConfigModal
        key={`create-actor-${selectedGroupId}`}
        mode="create"
        initialExistingSessions={!!selectedGroupId && existingSessionsGroupId === selectedGroupId}
        onSelectGroup={onSelectGroup}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        scopes={groupDoc?.group_id === selectedGroupId ? groupDoc.scopes : undefined}
        activeScopeKey={
          groupDoc?.group_id === selectedGroupId ? groupDoc.active_scope_key : undefined
        }
        onScopeAttached={groupDoc?.group_id === selectedGroupId ? onActorScopeAttached : undefined}
        isOpen={addActorModalOpen}
        isDark={isDark}
        busy={busy}
        sharedHandle={sharedGroup?.handle}
        hasForeman={!!memberHandle || hasForeman}
        runtimes={runtimes}
        suggestedActorId={suggestedActorId}
        actorId={newActorId}
        onChangeActorId={setNewActorId}
        role={creationRole}
        onChangeRole={setNewActorRole}
        useProfile={newActorUseProfile}
        onChangeUseProfile={setNewActorUseProfile}
        profileId={newActorProfileId}
        onChangeProfileId={setNewActorProfileId}
        actorProfiles={actorProfiles}
        actorProfilesBusy={actorProfilesBusy}
        actorProfilesError={actorProfilesError}
        onRequestActorProfiles={loadActorProfiles}
        runtime={newActorRuntime}
        onChangeRuntime={pickNewActorRuntime}
        command={newActorCommand}
        onChangeCommand={setNewActorCommand}
        useDefaultCommand={newActorUseDefaultCommand}
        onChangeUseDefaultCommand={setNewActorUseDefaultCommand}
        secretsSetText={newActorSecretsSetText}
        onChangeSecretsSetText={setNewActorSecretsSetText}
        capabilityAutoloadText={newActorCapabilityAutoloadText}
        onChangeCapabilityAutoloadText={setNewActorCapabilityAutoloadText}
        actorNotes={newActorNotes}
        onChangeActorNotes={setNewActorNotes}
        error={addActorError}
        onChangeError={setAddActorError}
        canSubmit={canAddActor}
        submitDisabledReason={addActorDisabledReason}
        onCreate={handleAddActor}
        onSaveAsProfile={handleSaveNewActorAsProfile}
        onCancel={handleCloseAddActor}
      />
    </>
  );
}
