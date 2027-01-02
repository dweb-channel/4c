import { useCallback, useMemo } from "react";
import { useTranslation } from "react-i18next";
import type { Actor, RuntimeMode } from "../../types";
import { useGroupStore } from "../../stores";
import {
  actorCommandIsCurrent,
  canSwitchActorModel,
} from "../../components/modals/runtimeModelCommand";
import { saveActorModel } from "../../components/modals/saveActorModel";
import type { ComposerQuickSaveResult } from "../../components/modals/ComposerModelQuickSwitch";
import { restartActor } from "../../services/api/actors";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { resolvePrimaryTargetActor } from "./chatComposerHelpers";

export interface ComposerRuntimeTarget {
  actor: Actor;
  runtime: string;
  runtimeMode?: RuntimeMode;
  command: string | string[] | null | undefined;
  effectiveModel: string | null;
  effectiveEffort: string | null;
  actorTitle: string;
  canSwitch: boolean;
  running: boolean;
}

export function useComposerRuntimeTarget(params: {
  actors: Actor[];
  nonInternalLocalActors: Actor[];
  destGroupId: string;
  directRecipientId: string | null;
  fixedReply: boolean;
  selectedGroupId: string;
  sharedChat: boolean;
  sharedDefaultRecipientId: string;
  toTokens: string[];
  memberNames: ReadonlyMap<string, string>;
  webReadOnly: boolean;
}) {
  const {
    actors,
    nonInternalLocalActors,
    destGroupId,
    directRecipientId,
    fixedReply,
    selectedGroupId,
    sharedChat,
    sharedDefaultRecipientId,
    toTokens,
    memberNames,
    webReadOnly,
  } = params;
  const { t } = useTranslation("chat");

  // 与 Chet 输入栏一致：仅当目标成员唯一且属于本机工作组时，展示当前引擎、模型与思考强度。
  const primaryTargetActor = useMemo(
    () =>
      resolvePrimaryTargetActor({
        actors,
        nonInternalLocalActors,
        destGroupId,
        directRecipientId,
        fixedReply,
        selectedGroupId,
        sharedChat,
        sharedDefaultRecipientId,
        toTokens,
      }),
    [
      actors,
      destGroupId,
      directRecipientId,
      fixedReply,
      nonInternalLocalActors,
      selectedGroupId,
      sharedChat,
      sharedDefaultRecipientId,
      toTokens,
    ],
  );

  const composerRuntimeTarget = useMemo<ComposerRuntimeTarget | null>(() => {
    if (!primaryTargetActor) return null;
    const runtime = String(
      primaryTargetActor.effective_runtime || primaryTargetActor.runtime || "",
    ).trim();
    if (!runtime) return null;
    const actorTitle = memberNames.get(primaryTargetActor.id) || primaryTargetActor.id;
    const canSwitch =
      !webReadOnly &&
      !primaryTargetActor.runtime_retired &&
      Boolean(selectedGroupId) &&
      canSwitchActorModel(primaryTargetActor);
    return {
      actor: primaryTargetActor,
      runtime,
      runtimeMode: primaryTargetActor.effective_runtime_mode || primaryTargetActor.runtime_mode,
      command: actorCommandIsCurrent(primaryTargetActor) ? primaryTargetActor.command : null,
      effectiveModel: primaryTargetActor.effective_model ?? null,
      effectiveEffort: primaryTargetActor.effective_effort ?? null,
      actorTitle,
      canSwitch,
      running: Boolean(primaryTargetActor.running),
    };
  }, [memberNames, primaryTargetActor, selectedGroupId, webReadOnly]);

  const handleSaveActorQuickModel = useCallback(
    async (
      nextCommand: string,
      options?: { allowDiscardBusy?: boolean },
    ): Promise<ComposerQuickSaveResult> => {
      if (!selectedGroupId || !composerRuntimeTarget) {
        return { ok: false as const, error: t("common:error") };
      }
      const { actor, running } = composerRuntimeTarget;
      const result = await saveActorModel(
        selectedGroupId,
        actor,
        running,
        nextCommand,
        Boolean(options?.allowDiscardBusy),
        (key) => t(key),
      );
      if (!result.ok) return result;
      if (result.restart) {
        const restartResponse = await restartActor(selectedGroupId, actor.id);
        if (!restartResponse.ok) {
          void useGroupStore.getState().refreshActors(selectedGroupId);
          return { ok: false as const, error: formatDaemonError(restartResponse.error) };
        }
      }
      await useGroupStore.getState().refreshActors(selectedGroupId);
      return { ok: true as const };
    },
    [composerRuntimeTarget, selectedGroupId, t],
  );

  return { composerRuntimeTarget, handleSaveActorQuickModel };
}
