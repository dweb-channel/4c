import type { MutableRefObject } from "react";
import { useTranslation } from "react-i18next";
import { resolveFallbackSelectionRuntime } from "../../../features/runtimeSwitch/fallbackDefaultProfile";
import type { RuntimeCategory } from "../../../features/runtimeSwitch/runtimeCategory";
import { secretsDeletedBySwitch } from "../../../features/runtimeSwitch/switchedAwaySecrets";
import {
  isWebModelRuntime,
  normalizeRuntimeModeForRuntime,
  type Actor,
  type ActorProfile,
  type RuntimeMode,
  type SupportedRuntime,
} from "../../../types";
import { actorProfileIdentityKey } from "../../../utils/actorProfiles";
import { isGrokBotUrl } from "../../../utils/webModelTargetDraft";
import {
  buildActorSecretSaveChanges,
  emptyActorSecretChanges,
  type ActorSecretChanges,
  type ActorSecretSaveChanges,
} from "../actorSecretManagerModel";
import { normalizeDeepSeekSettings } from "../deepseekSettingsModel";
import type { ConfigMode, EditActorSavePayload, SaveActorProfileResult } from "./types";

/**
 * 编辑弹窗提交、运行时切换校验与「存为 Profile」操作封装：
 * 集中处理普通保存、保存并重启、运行时热切换（`actor_runtime_switch`）、密钥提交与 Profile 绑定。
 */
export function useEditActorSubmit({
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
  baselineCommand,
  grokTargetChanged,
  grokBotUrl,
  applyRunningTarget,
  stagingGrok,
  onSave,
  onSaveAndRestart,
  onSaveAsProfile,
  onSetSecretsBusy,
  onSetSecretsError,
  onSetLocalNotice,
  onSetManagedSwitchBlocked,
  onResetSecretChanges,
  onAttachSavedProfile,
  onMarkSecretsSaved,
}: {
  groupId: string;
  actorId: string;
  identity: string;
  initializedDraftIdentityRef: MutableRefObject<string>;
  busy: string;
  scopeUnavailable: boolean;
  directoryBusy: boolean;
  deepSeekError: string;
  secretEditorOpen: boolean;
  editMode: ConfigMode;
  runtime: SupportedRuntime;
  runtimeMode: RuntimeMode;
  acpPluginId: string;
  savedRuntime: string;
  savedActor?: Actor;
  currentCategory: RuntimeCategory;
  category: RuntimeCategory;
  canSwitch: boolean;
  managedSwitchBlocked: boolean;
  fallbackLocked: boolean;
  fallbackReplacingRuntime: boolean;
  fallbackChanged: boolean;
  fallbackProfileKey: string;
  actorProfiles: ActorProfile[];
  selectedProfile?: ActorProfile;
  linked: boolean;
  effectiveLinked: boolean;
  pendingConvertToCustom: boolean;
  attachProfileId: string;
  linkedProfileId?: string;
  linkedProfileScope?: "global" | "user";
  linkedProfileOwner?: string;
  basicsChanged: boolean;
  actorNotesBusy: boolean;
  capabilityChanged: boolean;
  capabilityAutoload: string[];
  defaultScopeKey: string;
  secretChanges: ActorSecretChanges;
  launchChanges: ActorSecretSaveChanges;
  hasSecretChanges: boolean;
  baselineCommand: string;
  grokTargetChanged: boolean;
  grokBotUrl: string | undefined;
  applyRunningTarget: boolean;
  stagingGrok: boolean;
  onSave: (payload: EditActorSavePayload) => Promise<void>;
  onSaveAndRestart: (payload: EditActorSavePayload) => Promise<void>;
  onSaveAsProfile: (
    secrets?: ActorSecretSaveChanges,
    runtimeMode?: RuntimeMode,
    options?: { savedActor?: boolean },
  ) => Promise<SaveActorProfileResult | void> | void;
  onSetSecretsBusy: (busy: boolean) => void;
  onSetSecretsError: (message: string) => void;
  onSetLocalNotice: (message: string) => void;
  onSetManagedSwitchBlocked: (blocked: boolean) => void;
  onResetSecretChanges: () => void;
  onAttachSavedProfile: (profileId: string, profileName: string) => void;
  onMarkSecretsSaved: (keys: string[]) => void;
}) {
  const { t } = useTranslation("actors");

  const saveAsProfile = async () => {
    if (deepSeekError) {
      onSetSecretsError(t(`deepseek.${deepSeekError}`));
      return;
    }
    if (secretEditorOpen) {
      onSetSecretsError(t("secretEditorIncomplete"));
      return;
    }
    if (isWebModelRuntime(runtime) && hasSecretChanges) {
      onSetSecretsError(t("secretDraftNotApplied"));
      return;
    }
    onSetSecretsError("");
    onSetLocalNotice("");
    onSetSecretsBusy(true);
    try {
      const result = await onSaveAsProfile(
        buildActorSecretSaveChanges(
          isWebModelRuntime(runtime)
            ? emptyActorSecretChanges()
            : runtime === "deepseek"
              ? normalizeDeepSeekSettings(secretChanges)
              : secretChanges,
        ),
        normalizeRuntimeModeForRuntime(runtime, runtimeMode),
      );
      const profileId = String(result?.profileId || "").trim();
      if (profileId && result?.useNow) {
        onResetSecretChanges();
        onAttachSavedProfile(profileId, String(result.profileName || profileId));
      }
    } catch (e) {
      onSetSecretsError(e instanceof Error ? e.message : t("saveFailed"));
    } finally {
      onSetSecretsBusy(false);
    }
  };

  const submit = async (restart: boolean) => {
    if (!groupId || !actorId) return;
    if (busy === "actor-update" || scopeUnavailable || directoryBusy) return;
    if (deepSeekError) {
      onSetSecretsError(t(`deepseek.${deepSeekError}`));
      return;
    }
    if (secretEditorOpen) {
      onSetSecretsError(t("secretEditorIncomplete"));
      return;
    }
    const callback = restart ? onSaveAndRestart : onSave;
    const nextRuntime = editMode === "profile" ? selectedProfile?.runtime : runtime;
    const chosenFallbackRuntime =
      category === "managed"
        ? resolveFallbackSelectionRuntime(fallbackProfileKey, actorProfiles)
        : "";
    if (
      !fallbackLocked &&
      !fallbackReplacingRuntime &&
      category === "managed" &&
      chosenFallbackRuntime &&
      nextRuntime &&
      chosenFallbackRuntime === String(nextRuntime).toLowerCase()
    ) {
      onSetSecretsError(t("fallback.errors.sameRuntime"));
      return;
    }
    if (hasSecretChanges && (editMode === "profile" || isWebModelRuntime(nextRuntime))) {
      onSetSecretsError(t("secretDraftNotApplied"));
      return;
    }
    const profileChanged =
      editMode === "profile" &&
      (!linked ||
        attachProfileId !==
          actorProfileIdentityKey({
            id: linkedProfileId || "",
            scope: linkedProfileScope || "global",
            owner_id: linkedProfileOwner || "",
          }));
    if (
      fallbackLocked &&
      (profileChanged ||
        pendingConvertToCustom ||
        fallbackChanged ||
        hasSecretChanges ||
        (editMode === "custom" && (linked || nextRuntime !== savedRuntime)))
    ) {
      onSetSecretsError(t("fallback.errors.activeReadOnly"));
      return;
    }
    const profileRevisionChanged =
      linked &&
      editMode === "profile" &&
      (selectedProfile?.revision === undefined ||
        selectedProfile.revision !== savedActor?.profile_revision_applied);
    // 备用态切不回主配置而点「重新选择运行配置」后，保存一律走 actor_runtime_switch 永久更换运行时。
    const needsSwitch =
      currentCategory !== "native" &&
      Boolean(nextRuntime) &&
      (fallbackReplacingRuntime ||
        (restart &&
          ((linked && editMode === "custom") ||
            profileChanged ||
            profileRevisionChanged ||
            nextRuntime !== savedRuntime ||
            (nextRuntime === "acp_plugin" &&
              acpPluginId.trim() !== String(savedActor?.acp_plugin_id || "").trim()) ||
            normalizeRuntimeModeForRuntime(nextRuntime, runtimeMode) !==
              (savedActor?.runtime_mode || "default"))));

    const invoke = async (payload: EditActorSavePayload) => {
      if (needsSwitch && nextRuntime) {
        if (!canSwitch) {
          onSetSecretsError(t("runtimeSwitch.managedChangeRequiresAdmin"));
          return;
        }
        if (managedSwitchBlocked) {
          onSetSecretsError(t("runtimeSwitch.unknown"));
          return;
        }
        if (
          basicsChanged ||
          actorNotesBusy ||
          capabilityChanged ||
          launchChanges.clear ||
          launchChanges.unsetKeys.length ||
          Object.keys(launchChanges.setVars).length
        ) {
          onSetSecretsError(t("runtimeSwitch.dirty"));
          return;
        }
        if (linked && editMode === "custom" && savedActor) {
          const keys = await secretsDeletedBySwitch(groupId, savedActor, {
            kind: "managed",
            patch: { runtime: nextRuntime },
          });
          const warning = !keys
            ? t("runtimeSwitch.mayDeleteSecrets")
            : keys.length
              ? t("runtimeSwitch.deletesSecrets", { keys: keys.join(", ") })
              : "";
          if (warning && !window.confirm(warning)) return;
        }
        try {
          await onSaveAndRestart({ ...payload, runtimeSwitch: { start: true } });
        } catch (error: unknown) {
          const message = error instanceof Error ? error.message : t("saveFailed");
          if (
            message.startsWith("actor_switch_unknown:") ||
            message.startsWith("actor_switch_conflict:")
          ) {
            onSetManagedSwitchBlocked(true);
          }
          onSetLocalNotice("");
          onSetSecretsError(message.replace(/^actor_switch_[a-z_]+:\s*/, ""));
        }
        return;
      }
      if (
        !restart &&
        currentCategory === "managed" &&
        isWebModelRuntime(nextRuntime) &&
        !linked &&
        baselineCommand.trim() &&
        !window.confirm(t("runtimeSwitch.managedToWebSaveConfirm"))
      )
        return;
      if (
        !restart &&
        currentCategory === "web" &&
        nextRuntime !== savedRuntime &&
        !window.confirm(t("runtimeSwitch.oldWebSaveConfirm"))
      )
        return;
      await callback(payload);
    };

    if (grokTargetChanged && !isGrokBotUrl(grokBotUrl || "")) {
      onSetSecretsError(t("settings:grokActor.invalidUrl"));
      return;
    }
    if (
      applyRunningTarget &&
      !stagingGrok &&
      !restart &&
      !window.confirm(t("applyWebModelTargetConfirm", { label: actorId }))
    )
      return;

    if (editMode === "profile") {
      const profileId = String(attachProfileId || "").trim();
      if (!profileId) {
        onSetSecretsError(t("profileRequired"));
        return;
      }
      onSetSecretsError("");
      onSetLocalNotice("");
      onSetSecretsBusy(true);
      try {
        await invoke({
          mode: "profile",
          setVars: {},
          unsetKeys: [],
          clear: false,
          capabilityAutoload,
          defaultScopeKey,
          profileId,
          ...(category === "managed" ? { fallbackProfileKey } : {}),
          ...(grokTargetChanged ? { grokBotUrl: grokBotUrl!.trim() } : {}),
        });
      } catch (e) {
        onSetLocalNotice("");
        onSetSecretsError(e instanceof Error ? e.message : t("saveFailed"));
        return;
      } finally {
        onSetSecretsBusy(false);
      }
      return;
    }

    if (effectiveLinked) {
      onSetSecretsError(t("profileControlsRuntimeFields"));
      return;
    }

    if (runtime === "acp_plugin" && !acpPluginId.trim()) {
      onSetSecretsError(t("acpPlugin.requiredError"));
      return;
    }

    onSetSecretsError("");
    const secretSaveChanges = buildActorSecretSaveChanges(
      isWebModelRuntime(runtime)
        ? emptyActorSecretChanges()
        : runtime === "deepseek"
          ? normalizeDeepSeekSettings(secretChanges)
          : secretChanges,
    );

    onSetSecretsBusy(true);
    try {
      await invoke({
        mode: "custom",
        runtimeMode: normalizeRuntimeModeForRuntime(runtime, runtimeMode),
        ...(runtime === "acp_plugin" ? { acpPluginId: acpPluginId.trim() } : {}),
        setVars: secretSaveChanges.setVars,
        unsetKeys: secretSaveChanges.unsetKeys,
        clear: secretSaveChanges.clear,
        capabilityAutoload,
        defaultScopeKey,
        ...(category === "managed" ? { fallbackProfileKey } : {}),
        convertToCustom: linked && pendingConvertToCustom,
        onSecretsSaved: (keys) => {
          if (initializedDraftIdentityRef.current !== identity) return;
          onMarkSecretsSaved(keys);
        },
        ...(grokTargetChanged ? { grokBotUrl: grokBotUrl!.trim() } : {}),
      });
    } catch (e) {
      onSetLocalNotice("");
      onSetSecretsError(e instanceof Error ? e.message : t("saveFailed"));
      return;
    } finally {
      onSetSecretsBusy(false);
    }
  };

  return { saveAsProfile, submit };
}
