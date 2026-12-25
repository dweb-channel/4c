import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  FallbackActiveEditNotice,
  FallbackProfileField,
} from "../../../features/runtimeSwitch/FallbackProfileField";
import { executeActorFallbackSwitch } from "../../../features/runtimeSwitch/fallbackSwitch";
import type { RuntimeCategory } from "../../../features/runtimeSwitch/runtimeCategory";
import { RuntimeCategoryPicker } from "../../../features/runtimeSwitch/RuntimeCategoryPicker";
import type { useFallbackWorkspaceTrust } from "../../../features/runtimeSwitch/useFallbackWorkspaceTrust";
import type { AcpPluginSummary } from "../../../services/api/acpPlugins";
import { useModalStore, useUIStore } from "../../../stores";
import {
  isWebModelRuntime,
  type Actor,
  type ActorProfile,
  type RuntimeInfo,
  type RuntimeMode,
  type SupportedRuntime,
} from "../../../types";
import { commandChangesWithMode, initialRuntimeMode } from "../../../utils/runtimeModes";
import { Button } from "../../ui/button";
import { Input } from "../../ui/input";
import { Surface } from "../../ui/surface";
import type { ActorSecretChanges } from "../actorSecretManagerModel";
import { DeepSeekConnectionFields } from "../DeepSeekConnectionFields";
import { RuntimeConfigurationModePicker, RuntimeProfilePicker } from "../RuntimeProfileControls";
import { runtimeCommandHint } from "../runtimeProfileControlsModel";
import { WebModelRuntimeNotice } from "./ActorConfigSharedPieces";
import { ActorRuntimeFields } from "./ActorRuntimeFields";
import { StagingGrokUrlField } from "./EditWebModelSection";
import type { ConfigMode } from "./types";

export function EditActorRuntimeSection({
  groupId,
  actorId,
  savedActor,
  isNativeActor,
  category,
  currentCategory,
  canSwitch,
  busy,
  switchPending,
  managedSwitchBlocked,
  nativeSwitchVisited,
  managedSwitchVisited,
  webSwitchVisited,
  fallbackLocked,
  fallbackReplacingRuntime,
  fallbackSwitching,
  fallbackPrimaryUnavailable,
  fallbackProfileKey,
  fallbackChanged,
  defaultScopeKey,
  savedDefaultScopeKey,
  editFallbackWorkspaceTrust,
  editMode,
  effectiveLinked,
  secretEditorOpen,
  attachProfileId,
  selectableActorProfiles,
  selectedProfile,
  selectedProfileName,
  actorProfiles,
  actorProfilesBusy,
  actorProfilesError,
  runtimes,
  runtime,
  runtimeMode,
  command,
  defaultCommand,
  acpPlugins,
  acpPluginsLoading,
  acpPluginId,
  secretKeys,
  secretChanges,
  secretsBusy,
  secretsRefreshing,
  secretKeysLoadFailed,
  stagingGrok,
  grokBotUrl,
  renderSwitchControls,
  onChangeCategory,
  onChangeEditMode,
  onClearPendingConvertAndNotice,
  onRequestActorProfiles,
  onChangeAttachProfileId,
  onConvertToCustomDraft,
  onChangeRuntime,
  onChangeRuntimeMode,
  onChangeCommand,
  onChangeAcpPluginId,
  onChangeSecretChanges,
  onChangeFallbackProfileKey,
  onChangeGrokBotUrl,
  onOpenSharedSettings,
  onChooseNewRuntime,
  onSetFallbackSwitching,
  onSetFallbackPrimaryUnavailable,
  onError,
  onNotice,
  onCancel,
}: {
  groupId: string;
  actorId: string;
  savedActor?: Actor;
  isNativeActor: boolean;
  category: RuntimeCategory;
  currentCategory: RuntimeCategory;
  canSwitch: boolean;
  busy: string;
  switchPending: boolean;
  managedSwitchBlocked: boolean;
  nativeSwitchVisited: boolean;
  managedSwitchVisited: boolean;
  webSwitchVisited: boolean;
  fallbackLocked: boolean;
  fallbackReplacingRuntime: boolean;
  fallbackSwitching: boolean;
  fallbackPrimaryUnavailable: boolean;
  fallbackProfileKey: string;
  fallbackChanged: boolean;
  defaultScopeKey: string;
  savedDefaultScopeKey: string;
  editFallbackWorkspaceTrust: ReturnType<typeof useFallbackWorkspaceTrust>;
  editMode: ConfigMode;
  effectiveLinked: boolean;
  secretEditorOpen: boolean;
  attachProfileId: string;
  selectableActorProfiles: ActorProfile[];
  selectedProfile?: ActorProfile;
  selectedProfileName: string;
  actorProfiles: ActorProfile[];
  actorProfilesBusy: boolean;
  actorProfilesError?: string;
  runtimes: RuntimeInfo[];
  runtime: SupportedRuntime;
  runtimeMode: RuntimeMode;
  command: string;
  defaultCommand: string;
  acpPlugins: AcpPluginSummary[];
  acpPluginsLoading: boolean;
  acpPluginId: string;
  secretKeys: string[];
  secretChanges: ActorSecretChanges;
  secretsBusy: boolean;
  secretsRefreshing: boolean;
  secretKeysLoadFailed: boolean;
  stagingGrok: boolean;
  grokBotUrl: string | undefined;
  renderSwitchControls: (targetKind: "native" | "managed" | "web") => ReactNode;
  onChangeCategory: (next: RuntimeCategory) => void;
  onChangeEditMode: (mode: ConfigMode) => void;
  onClearPendingConvertAndNotice: () => void;
  onRequestActorProfiles?: () => Promise<void> | void;
  onChangeAttachProfileId: (id: string) => void;
  onConvertToCustomDraft: () => void;
  onChangeRuntime: (runtime: SupportedRuntime) => void;
  onChangeRuntimeMode: (mode: RuntimeMode) => void;
  onChangeCommand: (command: string) => void;
  onChangeAcpPluginId: (id: string) => void;
  onChangeSecretChanges: (changes: ActorSecretChanges) => void;
  onChangeFallbackProfileKey: (key: string) => void;
  onChangeGrokBotUrl: (url: string) => void;
  onOpenSharedSettings: () => void;
  onChooseNewRuntime: () => void;
  onSetFallbackSwitching: (value: boolean) => void;
  onSetFallbackPrimaryUnavailable: (value: boolean) => void;
  onError: (message: string) => void;
  onNotice: (message: string) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("actors");

  if (fallbackLocked && savedActor) {
    return (
      <FallbackActiveEditNotice
        actor={savedActor}
        fallbackProfileName={selectedProfileName || undefined}
        switching={fallbackSwitching}
        primaryUnavailable={fallbackPrimaryUnavailable}
        onChooseNewRuntime={onChooseNewRuntime}
        onRestorePrimary={async () => {
          if (!groupId || !savedActor || fallbackSwitching) return;
          onSetFallbackSwitching(true);
          onError("");
          try {
            const result = await executeActorFallbackSwitch({
              groupId,
              actor: savedActor,
              active: false,
              t: (key, params) => t(key, params),
            });
            if (result.ok) {
              if (result.startError) {
                onError(result.startError.summary);
              } else {
                // 切回后弹窗已恢复主配置表单，不再叠加重复 toast。
                useUIStore.getState().dismissNotice();
                onNotice("");
              }
            } else {
              if (result.code === "fallback_primary_unavailable") {
                onSetFallbackPrimaryUnavailable(true);
              }
              onError(result.error);
            }
          } finally {
            onSetFallbackSwitching(false);
          }
        }}
      />
    );
  }

  return (
    <div className="space-y-3.5">
      <RuntimeCategoryPicker
        value={category}
        current={currentCategory}
        canSwitch={canSwitch}
        disabled={busy === "actor-update" || switchPending || managedSwitchBlocked}
        onChange={onChangeCategory}
      />
      {category !== currentCategory && category !== "native" ? (
        <p className="text-xs text-[var(--color-text-muted)]">{t("sectionRuntimeHint")}</p>
      ) : null}
      {nativeSwitchVisited && canSwitch ? (
        <div hidden={category !== "native"}>{renderSwitchControls("native")}</div>
      ) : null}
      {isNativeActor && managedSwitchVisited && canSwitch ? (
        <div hidden={category !== "managed"}>{renderSwitchControls("managed")}</div>
      ) : null}
      {isNativeActor && webSwitchVisited && canSwitch ? (
        <div hidden={category !== "web"}>{renderSwitchControls("web")}</div>
      ) : null}
      {!isNativeActor && category !== "native" ? (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label className="text-xs font-medium text-[var(--color-text-muted)]">
              {editMode === "profile" ? t("actorProfile") : t("runtime")}
            </label>
            <RuntimeConfigurationModePicker
              variant="inline"
              value={editMode}
              disabled={busy === "actor-update"}
              onChange={(mode) => {
                if (mode !== editMode && secretEditorOpen) {
                  onError(t("secretEditorIncomplete"));
                  return;
                }
                onChangeEditMode(mode);
                if (mode !== "profile") return;
                onClearPendingConvertAndNotice();
                if (!actorProfilesBusy && selectableActorProfiles.length <= 0) {
                  void onRequestActorProfiles?.();
                }
              }}
            />
          </div>

          {editMode === "profile" ? (
            <RuntimeProfilePicker
              hideLabel
              value={attachProfileId}
              profiles={selectableActorProfiles}
              busy={actorProfilesBusy}
              disabled={busy === "actor-update" || fallbackLocked}
              emptyHint={
                actorProfiles.length > 0
                  ? "ChatGPT Web Model is managed directly in Settings > ChatGPT Web Model."
                  : undefined
              }
              onChange={onChangeAttachProfileId}
            />
          ) : effectiveLinked ? (
            <Surface
              className="border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-3 text-[var(--color-text-primary)]"
              radius="md"
              padding="none"
            >
              <div className="text-sm font-medium">
                {selectedProfileName
                  ? t("managedByProfileName", { name: selectedProfileName })
                  : t("managedByProfile")}
              </div>
              <div className="mt-1 text-xs text-[var(--color-text-secondary)]">
                {t("managedByProfileCustomHint")}
              </div>
              <Button
                type="button"
                variant="secondary"
                size="sm"
                className="mt-3 transition-all ease-spring duration-300"
                onClick={onConvertToCustomDraft}
                disabled={busy === "actor-update" || fallbackLocked}
              >
                {t("convertToCustom")}
              </Button>
            </Surface>
          ) : (
            <div className="space-y-3">
              <ActorRuntimeFields
                runtime={runtime}
                runtimeMode={runtimeMode}
                category={category}
                modelCommand={command}
                disabled={busy === "actor-update"}
                acpPlugins={acpPlugins}
                acpPluginsLoading={acpPluginsLoading}
                acpPluginId={acpPluginId}
                onSelectRuntime={(next) => {
                  const nextMode = initialRuntimeMode(next, runtimes);
                  onChangeRuntime(next);
                  onChangeRuntimeMode(nextMode);
                  const nextInfo = runtimes.find((r) => r.name === next);
                  onChangeCommand(
                    runtimeCommandHint(next, nextMode, nextInfo?.recommended_command),
                  );
                }}
                onChangeRuntimeMode={(mode) => {
                  onChangeRuntimeMode(mode);
                  if (commandChangesWithMode(runtime) && command.trim() === defaultCommand) {
                    onChangeCommand(runtimeCommandHint(runtime, mode));
                  }
                }}
                onChangeModelCommand={onChangeCommand}
                onChangeAcpPluginId={onChangeAcpPluginId}
              />

              {isWebModelRuntime(runtime) ? <WebModelRuntimeNotice runtime={runtime} /> : null}

              {runtime === "deepseek" ? (
                <DeepSeekConnectionFields
                  keys={secretKeys}
                  changes={secretChanges}
                  onChange={onChangeSecretChanges}
                  disabled={busy === "actor-update" || secretsBusy}
                  loading={secretsRefreshing}
                  loadFailed={secretKeysLoadFailed}
                />
              ) : null}
              {runtime === "custom" ? (
                <div>
                  <label className="block text-xs font-medium mb-1.5 text-[var(--color-text-muted)]">
                    {t("command")}
                  </label>
                  <Input
                    className="font-mono"
                    value={command}
                    onChange={(e) => onChangeCommand(e.target.value)}
                    placeholder={defaultCommand || t("enterCommand")}
                  />
                </div>
              ) : null}
            </div>
          )}
          {category === "managed" && !fallbackLocked && !fallbackReplacingRuntime ? (
            <FallbackProfileField
              value={fallbackProfileKey}
              primaryRuntime={
                editMode === "profile" ? String(selectedProfile?.runtime || "") : runtime
              }
              profiles={actorProfiles}
              runtimes={runtimes}
              busy={actorProfilesBusy}
              error={actorProfilesError}
              onRetry={onRequestActorProfiles ? () => void onRequestActorProfiles() : undefined}
              workspaceTrust={editFallbackWorkspaceTrust}
              trustActionBusy={fallbackSwitching}
              onOpenTrustConfirmation={
                savedActor &&
                !fallbackChanged &&
                defaultScopeKey === savedDefaultScopeKey &&
                Boolean(String(savedActor.fallback_profile_id || "").trim()) &&
                groupId
                  ? () => {
                      if (fallbackSwitching) return;
                      onSetFallbackSwitching(true);
                      onError("");
                      void (async () => {
                        try {
                          const result = await executeActorFallbackSwitch({
                            groupId,
                            actor: savedActor,
                            active: true,
                            t: (key, params) => t(key, params),
                          });
                          if (!result.ok) {
                            onError(result.error);
                            return;
                          }
                          if (result.startError) {
                            onError(result.startError.summary);
                            return;
                          }
                          onCancel();
                          useUIStore.getState().revealTerminal(groupId, actorId);
                        } finally {
                          onSetFallbackSwitching(false);
                        }
                      })();
                    }
                  : undefined
              }
              onOpenProfilesSettings={() => {
                onCancel();
                useModalStore
                  .getState()
                  .openSettingsTarget({ scope: "global", tab: "actorProfiles" });
              }}
              disabled={busy === "actor-update" || secretsBusy}
              fallbackActive={fallbackLocked}
              onChange={onChangeFallbackProfileKey}
            />
          ) : null}
          {stagingGrok && (
            <StagingGrokUrlField
              value={grokBotUrl ?? ""}
              disabled={busy === "actor-update" || secretsBusy}
              onChange={onChangeGrokBotUrl}
              onOpenSharedSettings={onOpenSharedSettings}
            />
          )}
        </div>
      ) : null}
    </div>
  );
}
