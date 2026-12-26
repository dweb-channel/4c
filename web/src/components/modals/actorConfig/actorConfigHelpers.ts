import type { RuntimeCategory } from "../../../features/runtimeSwitch/runtimeCategory";
import {
  isRetiredRuntime,
  isWebModelRuntime,
  normalizeRuntimeModeForRuntime,
  type Actor,
  type ActorProfile,
  type RuntimeMode,
  type SupportedRuntime,
} from "../../../types";
import { actorProfileIdentityKey } from "../../../utils/actorProfiles";
import { parseCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { trimBlock } from "../../../utils/helpMarkdown";
import type { ConfigMode } from "./types";

export function normalizeGroupRole(role: unknown): "foreman" | "peer" {
  return String(role || "")
    .trim()
    .toLowerCase() === "foreman"
    ? "foreman"
    : "peer";
}

export function groupRoleBadgeClass(role: "foreman" | "peer"): string {
  return [
    "inline-flex items-center rounded-md border px-1.5 py-0.5 text-[10px] font-medium",
    role === "foreman"
      ? "border-amber-500/25 bg-amber-500/12 text-amber-700 dark:text-amber-300"
      : "border-slate-400/25 bg-slate-500/10 text-slate-600 dark:border-slate-400/20 dark:bg-slate-400/10 dark:text-slate-300",
  ].join(" ");
}

/** 计算编辑弹窗的脏态与保存/保存并重启按钮展示策略。 */
export function computeEditActorDirtyState({
  title,
  actorNotes,
  command,
  capabilityAutoload,
  baseline,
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
}: {
  title: string;
  actorNotes: string;
  command: string;
  capabilityAutoload: string[];
  baseline: {
    title: string;
    command: string;
    actorNotes: string;
    notesLoaded: boolean;
    capabilityAutoloadText: string;
  };
  isRunning: boolean;
  isNativeActor: boolean;
  category: RuntimeCategory;
  editMode: ConfigMode;
  runtime: SupportedRuntime;
  runtimeMode: RuntimeMode;
  acpPluginId: string;
  savedRuntime: string;
  savedActor?: Actor;
  linked: boolean;
  linkedProfileId?: string;
  linkedProfileScope?: "global" | "user";
  linkedProfileOwner?: string;
  attachProfileId: string;
  selectedProfile?: ActorProfile;
  pendingConvertToCustom: boolean;
  defaultScopeKey: string;
  savedDefaultScopeKey: string;
  scopeUnavailable: boolean;
  hasSecretChanges: boolean;
  secretEditorOpen: boolean;
  grokTargetChanged: boolean;
  applyRunningTarget: boolean;
  stagingGrok: boolean;
  fallbackLocked: boolean;
  fallbackReplacingRuntime: boolean;
  fallbackProfileKey: string;
  savedFallbackProfileKey: string;
  badgePending: boolean;
}) {
  const capabilityChanged =
    JSON.stringify(capabilityAutoload) !==
    JSON.stringify(parseCapabilityIdInput(baseline.capabilityAutoloadText));
  const basicsChanged =
    title.trim() !== baseline.title.trim() ||
    (baseline.notesLoaded && trimBlock(actorNotes) !== trimBlock(baseline.actorNotes));
  const fallbackChanged =
    !isNativeActor &&
    category === "managed" &&
    !fallbackLocked &&
    fallbackProfileKey !== savedFallbackProfileKey;
  const runtimeOrOtherChanges =
    scopeUnavailable ||
    hasSecretChanges ||
    defaultScopeKey !== savedDefaultScopeKey ||
    capabilityChanged ||
    grokTargetChanged ||
    pendingConvertToCustom ||
    (editMode === "custom" &&
      (linked ||
        runtime !== savedRuntime ||
        (runtime === "acp_plugin" &&
          acpPluginId.trim() !== String(savedActor?.acp_plugin_id || "").trim()) ||
        normalizeRuntimeModeForRuntime(runtime, runtimeMode) !==
          normalizeRuntimeModeForRuntime(savedRuntime, savedActor?.runtime_mode) ||
        (!isWebModelRuntime(runtime) && command.trim() !== baseline.command.trim()))) ||
    (editMode === "profile" &&
      (!linked ||
        attachProfileId !==
          actorProfileIdentityKey({
            id: linkedProfileId || "",
            scope: linkedProfileScope || "global",
            owner_id: linkedProfileOwner || "",
          })));
  const otherChanges = runtimeOrOtherChanges || fallbackChanged;
  const formChanges = basicsChanged || otherChanges || secretEditorOpen;
  const hasChanges = formChanges || badgePending;
  const runtimeConfigChanged = fallbackLocked
    ? defaultScopeKey !== savedDefaultScopeKey
    : runtimeOrOtherChanges || secretEditorOpen || fallbackReplacingRuntime;
  const showSaveAndRestart =
    Boolean(isRunning) &&
    (runtimeConfigChanged || (!fallbackLocked && linked)) &&
    (!applyRunningTarget || stagingGrok) &&
    // A retired runtime cannot start, so only a plain save applies.
    !isRetiredRuntime(editMode === "profile" ? selectedProfile?.runtime : runtime);
  // 运行中改了运行配置后，高亮主按钮应为「保存并重启」，「保存」退到次要位置，避免误以为保存即生效。
  const promoteSaveAndRestart = showSaveAndRestart && runtimeConfigChanged;

  return {
    capabilityChanged,
    basicsChanged,
    fallbackChanged,
    otherChanges,
    formChanges,
    hasChanges,
    showSaveAndRestart,
    promoteSaveAndRestart,
  };
}
