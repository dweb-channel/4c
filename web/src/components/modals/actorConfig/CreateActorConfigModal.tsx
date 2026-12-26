import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LocalSessionsPicker } from "../../../features/localSessions/LocalSessionsPicker";
import { resolveFallbackSelectionRuntime } from "../../../features/runtimeSwitch/fallbackDefaultProfile";
import { FallbackProfileField } from "../../../features/runtimeSwitch/FallbackProfileField";
import { RuntimeCategoryPicker } from "../../../features/runtimeSwitch/RuntimeCategoryPicker";
import { useFallbackWorkspaceTrust } from "../../../features/runtimeSwitch/useFallbackWorkspaceTrust";
import { useChatObscuringView } from "../../../hooks/useChatObscuringView";
import { useModalA11y } from "../../../hooks/useModalA11y";
import { useGroupStore, useModalStore, useUIStore } from "../../../stores";
import {
  isRetiredRuntime,
  isWebModelRuntime,
  normalizeRuntimeModeForRuntime,
  type ActorAvatarBadge,
  type RuntimeMode,
  type SupportedRuntime,
} from "../../../types";
import { actorProfileIdentityKey } from "../../../utils/actorProfiles";
import { parseCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { parsePrivateEnvSetText } from "../../../utils/privateEnvInput";
import { commandChangesWithMode, initialRuntimeMode } from "../../../utils/runtimeModes";
import { Button } from "../../ui/button";
import { actorAdvancedChanges } from "../actorConfigAdvancedModel";
import { ActorConfigForm } from "../ActorConfigSections";
import { ActorNotesField } from "../ActorNotesField";
import {
  applyActorSecretSaveChanges,
  buildActorSecretSaveChanges,
  emptyActorSecretChanges,
  type ActorSecretChanges,
} from "../actorSecretManagerModel";
import { ActorWorkingDirectory } from "../ActorWorkingDirectory";
import { DeepSeekConnectionFields } from "../DeepSeekConnectionFields";
import { deepSeekSettingsError, normalizeDeepSeekSettings } from "../deepseekSettingsModel";
import { ModalFrame } from "../ModalFrame";
import { PendingJumpNotice } from "../PendingJumpNotice";
import {
  RuntimeCommandControl,
  RuntimeConfigurationModePicker,
  RuntimeProfilePicker,
} from "../RuntimeProfileControls";
import { runtimeCommandHint } from "../runtimeProfileControlsModel";
import { SettingsNotice } from "../settings/SettingsKit";
import { WebModelRuntimeNotice } from "./ActorConfigSharedPieces";
import { ActorRuntimeFields } from "./ActorRuntimeFields";
import { CreateActorAdvancedSection } from "./CreateActorAdvancedSection";
import { CreateActorIdentitySection } from "./CreateActorIdentitySection";
import {
  ACTOR_MODAL_CREATE_PANEL_CLASS,
  DEFAULT_SECRETS_PLACEHOLDER,
  SECRETS_PLACEHOLDER,
  type AdvancedTabId,
  type CreateActorConfigProps,
} from "./types";
import { useAcpPlugins } from "./useAcpPlugins";

function CreateActorRuntimeCategoryPicker({
  value,
  existingAllowed,
  busy,
  existingBusy,
  onChange,
}: {
  value: "managed" | "web" | "existing";
  existingAllowed: boolean;
  busy: boolean;
  existingBusy: boolean;
  onChange: (value: "managed" | "web" | "existing") => void;
}) {
  const { t } = useTranslation("actors");
  const category = value === "existing" ? "native" : value;
  const switchingAwayBusy =
    value === "existing" && existingBusy ? t("layout:localSessions.joining") : undefined;
  const busyReason = busy ? t("adding") : switchingAwayBusy;
  return (
    <RuntimeCategoryPicker
      value={category}
      current={category}
      canSwitch={existingAllowed}
      disabledReasons={{
        managed: busyReason,
        web: busyReason,
        native: !existingAllowed ? t("runtimeSwitch.notAdmin") : busy ? t("adding") : undefined,
      }}
      onChange={(next) => onChange(next === "native" ? "existing" : next)}
    />
  );
}

export function CreateActorConfigModal({
  isOpen,
  isDark,
  busy,
  groupId,
  scopes = [],
  activeScopeKey,
  onScopeAttached,
  hasForeman,
  runtimes,
  suggestedActorId,
  actorId,
  onChangeActorId,
  role,
  onChangeRole,
  useProfile,
  onChangeUseProfile,
  profileId,
  onChangeProfileId,
  actorProfiles,
  actorProfilesBusy,
  actorProfilesError,
  onRequestActorProfiles,
  runtime,
  onChangeRuntime,
  command,
  onChangeCommand,
  useDefaultCommand,
  onChangeUseDefaultCommand,
  secretsSetText,
  onChangeSecretsSetText,
  capabilityAutoloadText,
  onChangeCapabilityAutoloadText,
  actorNotes,
  onChangeActorNotes,
  error,
  onChangeError,
  canSubmit,
  submitDisabledReason,
  onCreate,
  onSaveAsProfile,
  onCancel,
  onSelectGroup,
  initialExistingSessions = false,
}: CreateActorConfigProps) {
  const { t } = useTranslation("actors");
  const [createTab, setCreateTab] = useState<"managed" | "web" | "existing">(() => {
    if (initialExistingSessions) return "existing";
    return isWebModelRuntime(runtime) ? "web" : "managed";
  });
  const [existingBusy, setExistingBusy] = useState(false);
  const [pairing, setPairing] = useState(false);
  const [createCategory, setCreateCategory] = useState<"managed" | "web">(
    isWebModelRuntime(runtime) ? "web" : "managed",
  );
  const canJoinNative = useUIStore((state) => state.isWebAdmin === true && !state.webReadOnly);
  const existingAllowed = canJoinNative && Boolean(groupId);
  const activeCreateTab = !existingAllowed && createTab === "existing" ? "managed" : createTab;
  const existingActive = existingAllowed && activeCreateTab === "existing";
  const { modalRef } = useModalA11y(isOpen, onCancel);
  useChatObscuringView(isOpen);
  const [runtimeMode, setRuntimeMode] = useState<RuntimeMode>(() => initialRuntimeMode(runtime));
  const { acpPlugins, acpPluginsLoading, acpPluginId, setAcpPluginId } = useAcpPlugins({
    isOpen,
    runtime,
  });
  const createDrafts = useRef<
    Partial<
      Record<
        "managed" | "web",
        {
          runtime: SupportedRuntime;
          command: string;
          useDefaultCommand: boolean;
          runtimeMode: RuntimeMode;
          useProfile: boolean;
          profileId: string;
        }
      >
    >
  >({});
  const [defaultScopeKey, setDefaultScopeKey] = useState("");
  const [fallbackProfileKey, setFallbackProfileKey] = useState("");
  const [directoryBusy, setDirectoryBusy] = useState(false);
  const [avatarFile, setAvatarFile] = useState<File | null>(null);
  const [avatarBadgeDraft, setAvatarBadgeDraft] = useState<ActorAvatarBadge | null>(null);
  const [avatarBadgeInvalid, setAvatarBadgeInvalid] = useState(false);
  const [capabilitiesPrimed, setCapabilitiesPrimed] = useState(false);
  const [advancedTab, setAdvancedTab] = useState<AdvancedTabId | null>(null);
  const [advancedOpenChoice, setAdvancedOpenChoice] = useState<boolean | null>(null);
  const [deepSeekChanges, setDeepSeekChanges] =
    useState<ActorSecretChanges>(emptyActorSecretChanges);
  const avatarPreviewUrl = useMemo(
    () => (avatarFile ? URL.createObjectURL(avatarFile) : null),
    [avatarFile],
  );

  useEffect(() => {
    if (!isOpen) {
      setRuntimeMode(initialRuntimeMode(runtime));
      setExistingBusy(false);
      setPairing(false);
      setDeepSeekChanges(emptyActorSecretChanges());
      setAdvancedTab(null);
      setAdvancedOpenChoice(null);
      setCapabilitiesPrimed(false);
      setAvatarFile(null);
      setAvatarBadgeDraft(null);
      setAvatarBadgeInvalid(false);
      setFallbackProfileKey("");
    }
  }, [isOpen, runtime]);

  useEffect(() => {
    setCreateTab(
      isOpen && initialExistingSessions
        ? "existing"
        : isWebModelRuntime(runtime)
          ? "web"
          : "managed",
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, initialExistingSessions]);

  useEffect(() => {
    createDrafts.current = {};
    if (isOpen) setCreateCategory(isWebModelRuntime(runtime) ? "web" : "managed");
    // The selected category is a draft during this modal visit.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen]);

  useEffect(() => {
    setDefaultScopeKey("");
  }, [groupId, isOpen]);

  const handleDraftBadgeChange = useCallback((badge: ActorAvatarBadge | null, invalid: boolean) => {
    setAvatarBadgeDraft(badge);
    setAvatarBadgeInvalid(invalid);
  }, []);

  useEffect(() => {
    return () => {
      if (avatarPreviewUrl) URL.revokeObjectURL(avatarPreviewUrl);
    };
  }, [avatarPreviewUrl]);

  const selectableActorProfiles = useMemo(
    () =>
      actorProfiles.filter(
        (profile) =>
          // A new member cannot use a retired runtime, so its Profiles are not offered.
          !isRetiredRuntime(profile.runtime) &&
          isWebModelRuntime(profile.runtime) === (createCategory === "web"),
      ),
    [actorProfiles, createCategory],
  );

  const createFallbackWorkspaceTrust = useFallbackWorkspaceTrust({
    enabled: Boolean(isOpen && groupId && createCategory === "managed"),
    groupId,
    fallbackValue: fallbackProfileKey,
    profiles: actorProfiles,
    scopeKey: defaultScopeKey || activeScopeKey,
  });

  if (!isOpen) return null;

  const selectedProfile = selectableActorProfiles.find(
    (item) => actorProfileIdentityKey(item) === String(profileId || "").trim(),
  );
  const attachedScopes = scopes.filter((scope) => scope.scope_key && scope.url);
  const selectedScope = attachedScopes.find(
    (scope) => scope.scope_key === (defaultScopeKey || activeScopeKey),
  );
  const scopeUnavailable = Boolean(defaultScopeKey && !selectedScope);
  const selectedProfileRuntime = String(selectedProfile?.runtime || "").trim() as SupportedRuntime;
  const runtimeInfo = runtimes.find((r) => r.name === runtime);
  const defaultCommand = runtimeCommandHint(runtime, runtimeMode, runtimeInfo?.recommended_command);
  const previewRuntime = useProfile ? selectedProfileRuntime || null : runtime;
  const previewTitle = String(actorId || "").trim() || suggestedActorId;
  const showRuntimeSetup = !useProfile && runtime === "custom";
  const webModelSetupIsActorBound = !useProfile && isWebModelRuntime(runtime);
  const secretsPlaceholder = (SECRETS_PLACEHOLDER[runtime] ?? DEFAULT_SECRETS_PLACEHOLDER).set;
  const parsedSecrets = parsePrivateEnvSetText(secretsSetText);
  const initialSecrets = parsedSecrets.ok ? parsedSecrets.setVars : {};
  const deepSeekSaveChanges = buildActorSecretSaveChanges(
    normalizeDeepSeekSettings(deepSeekChanges),
  );
  const deepSeekError =
    runtime === "deepseek" && !useProfile
      ? deepSeekSettingsError(applyActorSecretSaveChanges(initialSecrets, deepSeekSaveChanges))
      : "";
  const createAdvancedTabIds: AdvancedTabId[] = [
    ...(!useProfile && !isWebModelRuntime(runtime) ? ["launch" as const] : []),
    ...(previewRuntime ? ["capabilities" as const] : []),
    ...(!useProfile ? ["profile" as const] : []),
  ];
  const activeAdvancedTab =
    advancedTab && createAdvancedTabIds.includes(advancedTab)
      ? advancedTab
      : createAdvancedTabIds[0];
  const selectAdvancedTab = (id: string) => {
    const next = id as AdvancedTabId;
    setAdvancedTab(next);
    if (next === "capabilities") setCapabilitiesPrimed(true);
  };
  const advancedOpen = advancedOpenChoice ?? showRuntimeSetup;
  const advancedChanges = actorAdvancedChanges({
    commandOverridden:
      !useProfile && !isWebModelRuntime(runtime) && runtime !== "custom" && !useDefaultCommand,
    environmentText: !useProfile && !isWebModelRuntime(runtime) ? secretsSetText : "",
    capabilityIds: parseCapabilityIdInput(capabilityAutoloadText),
  });
  const advancedSummary = advancedChanges
    .map((change) =>
      t(`advancedChanged.${change.kind}`, { count: "count" in change ? change.count : 0 }),
    )
    .join(" · ");

  const selectedAcpPlugin =
    runtime === "acp_plugin" && !useProfile
      ? acpPlugins.find((plugin) => plugin.id === acpPluginId)
      : undefined;
  const acpPluginBlockedReason =
    runtime === "acp_plugin" && !useProfile
      ? acpPluginsLoading
        ? t("acpPlugin.scanning")
        : !acpPluginId.trim() || !selectedAcpPlugin
          ? t("acpPlugin.selectRequiredReason")
          : !selectedAcpPlugin.available
            ? t("acpPlugin.commandMissingReason")
            : ""
      : "";
  const effectiveSubmitDisabledReason = submitDisabledReason || acpPluginBlockedReason;

  const handleSubmit = async () => {
    if (scopeUnavailable || directoryBusy) return;
    if (deepSeekError) {
      onChangeError(t(`deepseek.${deepSeekError}`));
      return;
    }
    if (String(secretsSetText || "").trim() && (useProfile || isWebModelRuntime(runtime))) {
      onChangeError(t("secretDraftNotApplied"));
      return;
    }
    if (useProfile && !selectedProfile) {
      onChangeError(t("profileRequired"));
      return;
    }
    if (avatarBadgeInvalid) {
      onChangeError(t("avatarInvalidInitials"));
      return;
    }
    const createPrimaryRuntime = useProfile ? String(selectedProfile?.runtime || "") : runtime;
    const chosenFallbackRuntime = resolveFallbackSelectionRuntime(
      fallbackProfileKey,
      actorProfiles,
    );
    if (
      createCategory === "managed" &&
      chosenFallbackRuntime &&
      createPrimaryRuntime &&
      chosenFallbackRuntime === createPrimaryRuntime.toLowerCase()
    ) {
      onChangeError(t("fallback.errors.sameRuntime"));
      return;
    }
    const effectiveFallbackKey = createCategory === "managed" ? fallbackProfileKey : "";
    try {
      if (runtime === "acp_plugin" && !useProfile && !acpPluginId.trim()) {
        onChangeError(t("acpPlugin.requiredError"));
        return;
      }
      const resolvedRuntimeMode = normalizeRuntimeModeForRuntime(runtime, runtimeMode);
      const ok = await Promise.resolve(
        runtime === "deepseek" && !useProfile
          ? avatarBadgeDraft || effectiveFallbackKey
            ? onCreate(
                avatarFile,
                "default",
                defaultScopeKey,
                deepSeekSaveChanges,
                avatarBadgeDraft,
                effectiveFallbackKey || undefined,
              )
            : onCreate(avatarFile, "default", defaultScopeKey, deepSeekSaveChanges)
          : runtime === "acp_plugin" && !useProfile
            ? onCreate(
                avatarFile,
                "acp",
                defaultScopeKey,
                undefined,
                avatarBadgeDraft ?? undefined,
                effectiveFallbackKey || undefined,
                acpPluginId.trim(),
              )
            : avatarBadgeDraft || effectiveFallbackKey
              ? onCreate(
                  avatarFile,
                  resolvedRuntimeMode,
                  defaultScopeKey,
                  undefined,
                  avatarBadgeDraft,
                  effectiveFallbackKey || undefined,
                )
              : onCreate(avatarFile, resolvedRuntimeMode, defaultScopeKey),
      );
      if (ok) {
        setAvatarFile(null);
        setAvatarBadgeDraft(null);
        setAvatarBadgeInvalid(false);
        setFallbackProfileKey("");
      }
    } catch (e) {
      onChangeError(e instanceof Error ? e.message : t("failedToAddAgent"));
    }
  };

  const handleCancel = () => {
    setAvatarFile(null);
    setAvatarBadgeDraft(null);
    setAvatarBadgeInvalid(false);
    onCancel();
  };

  const handleTabChange = (nextId: string) => {
    const next = nextId as "managed" | "web" | "existing";
    if (next === createTab) return;
    const restoreSourceFocus = () => {
      if (next !== "existing" && createTab !== "existing") return;
      setTimeout(() => {
        [
          ...document.querySelectorAll<HTMLElement>(
            `[data-runtime-category="${next === "existing" ? "native" : next}"][aria-pressed="true"]`,
          ),
        ]
          .find((node) => !node.closest(".hidden,[hidden]"))
          ?.focus();
      }, 0);
    };

    if (next === "existing") {
      createDrafts.current[createCategory] = {
        runtime,
        command,
        useDefaultCommand,
        runtimeMode,
        useProfile,
        profileId,
      };
      setCreateTab("existing");
      restoreSourceFocus();
      return;
    }

    if (createTab === "managed" || createTab === "web") {
      createDrafts.current[createTab] = {
        runtime,
        command,
        useDefaultCommand,
        runtimeMode,
        useProfile,
        profileId,
      };
    }
    setCreateCategory(next);
    setCreateTab(next);

    const draft = createDrafts.current[next];
    const nextRuntime: SupportedRuntime =
      draft?.runtime || (next === "web" ? "web_model" : "codex");
    onChangeUseProfile(draft?.useProfile || false);
    onChangeProfileId(draft?.profileId || "");
    onChangeRuntime(nextRuntime);
    const nextMode = draft?.runtimeMode ?? initialRuntimeMode(nextRuntime);
    onChangeCommand(
      draft?.command ??
        runtimeCommandHint(
          nextRuntime,
          nextMode,
          runtimes.find((item) => item.name === nextRuntime)?.recommended_command,
        ),
    );
    onChangeUseDefaultCommand(draft?.useDefaultCommand ?? true);
    setRuntimeMode(nextMode);
    restoreSourceFocus();
  };

  const formPanelContent = (
    <div className="flex-1 min-h-0 overflow-y-auto scrollbar-hide bg-[var(--color-bg-primary)] px-4 py-3.5 sm:px-5">
      <div className="flex w-full flex-col">
        <ActorConfigForm
          identity={
            <CreateActorIdentitySection
              previewTitle={previewTitle}
              avatarPreviewUrl={avatarPreviewUrl}
              previewRuntime={previewRuntime}
              isDark={isDark}
              disabled={busy === "actor-add"}
              resetDisabled={!avatarFile && !avatarBadgeDraft}
              actorId={actorId}
              suggestedActorId={suggestedActorId}
              role={role}
              hasForeman={hasForeman}
              onSelectFile={(file) => {
                setAvatarFile(file);
                if (file) {
                  setAvatarBadgeDraft(null);
                  setAvatarBadgeInvalid(false);
                }
              }}
              onDraftBadgeChange={handleDraftBadgeChange}
              onResetAvatar={() => {
                setAvatarFile(null);
                setAvatarBadgeDraft(null);
                setAvatarBadgeInvalid(false);
              }}
              onChangeActorId={onChangeActorId}
              onChangeRole={onChangeRole}
            />
          }
          runtime={
            <div className="space-y-3.5">
              <CreateActorRuntimeCategoryPicker
                value={activeCreateTab}
                existingAllowed={existingAllowed}
                busy={busy === "actor-add"}
                existingBusy={existingBusy}
                onChange={handleTabChange}
              />

              <div className="space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="text-xs font-medium text-[var(--color-text-muted)]">
                    {useProfile ? t("actorProfile") : t("runtime")}
                  </label>
                  <RuntimeConfigurationModePicker
                    variant="inline"
                    value={useProfile ? "profile" : "custom"}
                    disabled={busy === "actor-add"}
                    onChange={(mode) => {
                      const nextUsesProfile = mode === "profile";
                      onChangeUseProfile(nextUsesProfile);
                      if (!nextUsesProfile) return;
                      if (!actorProfilesBusy && selectableActorProfiles.length <= 0)
                        void onRequestActorProfiles?.();
                      if (selectableActorProfiles.length > 0 && !profileId)
                        onChangeProfileId(actorProfileIdentityKey(selectableActorProfiles[0]));
                    }}
                  />
                </div>

                {useProfile ? (
                  <RuntimeProfilePicker
                    hideLabel
                    value={profileId}
                    profiles={selectableActorProfiles}
                    busy={actorProfilesBusy}
                    disabled={busy === "actor-add"}
                    onChange={onChangeProfileId}
                  />
                ) : (
                  <div className="space-y-3">
                    <ActorRuntimeFields
                      runtime={runtime}
                      runtimeMode={runtimeMode}
                      category={createCategory}
                      modelCommand={useDefaultCommand ? defaultCommand : command}
                      disabled={busy === "actor-add"}
                      acpPlugins={acpPlugins}
                      acpPluginsLoading={acpPluginsLoading}
                      acpPluginId={acpPluginId}
                      onSelectRuntime={(next) => {
                        const nextMode = initialRuntimeMode(next, runtimes);
                        onChangeRuntime(next);
                        setRuntimeMode(nextMode);
                        if (next === "custom") onChangeUseDefaultCommand(false);
                        else onChangeUseDefaultCommand(true);
                        const nextInfo = runtimes.find((r) => r.name === next);
                        onChangeCommand(
                          runtimeCommandHint(next, nextMode, nextInfo?.recommended_command),
                        );
                      }}
                      onChangeModelCommand={(next) => {
                        onChangeUseDefaultCommand(false);
                        onChangeCommand(next);
                      }}
                      onChangeAcpPluginId={setAcpPluginId}
                    />

                    {runtime === "deepseek" ? (
                      <DeepSeekConnectionFields
                        changes={deepSeekChanges}
                        initialValues={initialSecrets}
                        creating
                        onChange={setDeepSeekChanges}
                        disabled={busy === "actor-add"}
                      />
                    ) : null}
                    {runtime === "custom" ? (
                      <RuntimeCommandControl
                        runtime={runtime}
                        command={command}
                        defaultCommand={defaultCommand}
                        useDefaultCommand={useDefaultCommand}
                        disabled={busy === "actor-add"}
                        onCommandChange={onChangeCommand}
                        onUseDefaultCommandChange={onChangeUseDefaultCommand}
                      />
                    ) : null}

                    {webModelSetupIsActorBound ? <WebModelRuntimeNotice runtime={runtime} /> : null}
                  </div>
                )}
                {createCategory === "managed" ? (
                  <FallbackProfileField
                    value={fallbackProfileKey}
                    primaryRuntime={useProfile ? String(selectedProfile?.runtime || "") : runtime}
                    profiles={actorProfiles}
                    runtimes={runtimes}
                    busy={actorProfilesBusy}
                    error={actorProfilesError}
                    onRetry={
                      onRequestActorProfiles ? () => void onRequestActorProfiles() : undefined
                    }
                    workspaceTrust={createFallbackWorkspaceTrust}
                    onOpenProfilesSettings={() => {
                      onCancel();
                      useModalStore
                        .getState()
                        .openSettingsTarget({ scope: "global", tab: "actorProfiles" });
                    }}
                    disabled={busy === "actor-add"}
                    onChange={setFallbackProfileKey}
                  />
                ) : null}
              </div>
            </div>
          }
          directory={
            attachedScopes.length > 0 || defaultScopeKey || groupId ? (
              <ActorWorkingDirectory
                collapsible
                key={`${groupId}/${isOpen}`}
                groupId={groupId}
                scopes={attachedScopes}
                activeScopeKey={activeScopeKey}
                value={defaultScopeKey}
                onChange={setDefaultScopeKey}
                onScopeAttached={onScopeAttached}
                onBusyChange={setDirectoryBusy}
                disabled={busy === "actor-add"}
                hint={defaultScopeKey ? t("workingDirectoryHint") : undefined}
              />
            ) : null
          }
          notes={
            <ActorNotesField
              value={actorNotes}
              onChange={onChangeActorNotes}
              disabled={busy === "actor-add"}
            />
          }
          advanced={
            createAdvancedTabIds.length > 0 ? (
              <CreateActorAdvancedSection
                isDark={isDark}
                runtime={runtime}
                runtimeMode={runtimeMode}
                previewRuntime={previewRuntime}
                useProfile={useProfile}
                command={command}
                defaultCommand={defaultCommand}
                useDefaultCommand={useDefaultCommand}
                showRuntimeSetup={showRuntimeSetup}
                secretsSetText={secretsSetText}
                secretsPlaceholder={secretsPlaceholder}
                capabilityAutoloadText={capabilityAutoloadText}
                capabilitiesPrimed={capabilitiesPrimed}
                existingActive={existingActive}
                advancedOpen={advancedOpen}
                advancedSummary={advancedSummary}
                createAdvancedTabIds={createAdvancedTabIds}
                activeAdvancedTab={activeAdvancedTab}
                busy={busy}
                deepSeekError={deepSeekError}
                onOpenChange={setAdvancedOpenChoice}
                onSelectTab={selectAdvancedTab}
                onChangeRuntimeMode={(mode) => {
                  setRuntimeMode(mode);
                  if (useDefaultCommand && commandChangesWithMode(runtime)) {
                    onChangeCommand(runtimeCommandHint(runtime, mode));
                  }
                }}
                onChangeCommand={onChangeCommand}
                onChangeUseDefaultCommand={onChangeUseDefaultCommand}
                onChangeSecretsSetText={onChangeSecretsSetText}
                onChangeCapabilityAutoloadText={onChangeCapabilityAutoloadText}
                onSaveAsProfile={() =>
                  void onSaveAsProfile(
                    runtime === "deepseek" ? deepSeekSaveChanges : undefined,
                    normalizeRuntimeModeForRuntime(runtime, runtimeMode),
                  )
                }
              />
            ) : null
          }
        />
      </div>
    </div>
  );

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={handleCancel}
      titleId="actor-config-create-title"
      title={
        <div>
          <div className="text-lg font-semibold text-[var(--color-text-primary)]">
            {t("addAgent")}
          </div>
        </div>
      }
      closeAriaLabel={t("common:close")}
      panelClassName={ACTOR_MODAL_CREATE_PANEL_CLASS}
      modalRef={modalRef}
      footerActions={
        existingActive ? undefined : (
          <>
            {error ? (
              <div className="mb-3 flex items-start justify-between gap-3" role="alert">
                <SettingsNotice tone="error" role={null} className="flex-1 break-words">
                  {error}
                </SettingsNotice>
                <button
                  type="button"
                  className="shrink-0 text-[var(--color-text-secondary)] hover:opacity-80"
                  onClick={() => onChangeError("")}
                  aria-label={t("common:close")}
                >
                  x
                </button>
              </div>
            ) : null}

            {/* Top-aligned: the submit column may carry a hint line, which must not stretch Cancel. */}
            <div className="flex flex-col-reverse gap-2.5 sm:flex-row sm:items-start sm:justify-end">
              <Button
                type="button"
                variant="secondary"
                className="w-full sm:w-auto"
                onClick={handleCancel}
              >
                {t("common:cancel")}
              </Button>
              <div className="w-full sm:w-auto sm:min-w-[7.5rem]">
                <Button
                  type="button"
                  className="w-full font-medium"
                  onClick={() => void handleSubmit()}
                  disabled={
                    !canSubmit ||
                    scopeUnavailable ||
                    directoryBusy ||
                    Boolean(deepSeekError) ||
                    Boolean(acpPluginBlockedReason)
                  }
                >
                  {busy === "actor-add"
                    ? t("adding")
                    : useProfile
                      ? t("createFromProfile")
                      : t("addAgent")}
                </Button>
                {scopeUnavailable || effectiveSubmitDisabledReason ? (
                  <div
                    className="text-[10px] text-amber-700 dark:text-amber-400 mt-1.5"
                    data-status-tone="warning"
                  >
                    {scopeUnavailable
                      ? t("workingDirectoryUnavailable")
                      : effectiveSubmitDisabledReason}
                  </div>
                ) : null}
              </div>
            </div>
          </>
        )
      }
    >
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        {groupId ? (
          <div
            className={
              existingActive ? "flex min-h-0 sm:min-h-[34rem] min-w-0 flex-1 flex-col" : "hidden"
            }
          >
            <div hidden={pairing} className="shrink-0 px-4 pt-4 sm:px-5">
              <CreateActorRuntimeCategoryPicker
                value={activeCreateTab}
                existingAllowed={existingAllowed}
                busy={busy === "actor-add"}
                existingBusy={existingBusy}
                onChange={handleTabChange}
              />
            </div>
            <div className="flex min-h-0 min-w-0 flex-1 flex-col pt-2">
              <LocalSessionsPicker
                active={existingActive}
                groupId={groupId}
                isDark={isDark}
                onClose={handleCancel}
                onSelectGroup={onSelectGroup ?? useGroupStore.getState().setSelectedGroupId}
                onBusyChange={setExistingBusy}
                onPairingChange={setPairing}
              />
            </div>
          </div>
        ) : null}
        <div className={existingActive && groupId ? "hidden" : "contents"}>{formPanelContent}</div>
      </div>
      <PendingJumpNotice />
    </ModalFrame>
  );
}
