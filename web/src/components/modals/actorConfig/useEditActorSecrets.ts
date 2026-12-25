import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import * as api from "../../../services/api";
import { isWebModelRuntime } from "../../../types";
import {
  emptyActorSecretChanges,
  normalizeLoadedActorSecretKeys,
  type ActorSecretChanges,
} from "../actorSecretManagerModel";
import type { ConfigMode } from "./types";

/**
 * 编辑弹窗私钥键列表与草稿状态管理：
 * 封装 Actor 私钥与 Profile 转自定义时的 Profile 私钥拉取，并在单个 Hook 内先于拉取执行
 * identity 切换重置，彻底避免初始化重置误杀首轮拉取请求。
 */
export function useEditActorSecrets({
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
  onError,
}: {
  isOpen: boolean;
  identity: string;
  groupId: string;
  actorId: string;
  runtime: string;
  isNativeActor: boolean;
  editMode: ConfigMode;
  linked: boolean;
  effectiveLinked: boolean;
  pendingConvertToCustom: boolean;
  linkedProfileId?: string;
  linkedProfileScope?: "global" | "user";
  linkedProfileOwner?: string;
  onError: (message: string) => void;
}) {
  const { t } = useTranslation("actors");
  const [secretKeys, setSecretKeys] = useState<string[]>([]);
  const [secretMasks, setSecretMasks] = useState<Record<string, string>>({});
  const [secretChanges, setSecretChanges] = useState<ActorSecretChanges>(emptyActorSecretChanges);
  const [secretsRefreshing, setSecretsRefreshing] = useState(false);
  const [secretKeysLoadFailed, setSecretKeysLoadFailed] = useState(false);

  const initializedIdentityRef = useRef("");
  const secretFetchSeqRef = useRef(0);
  const modalStateRef = useRef<{
    groupId: string;
    actorId: string;
    linked: boolean;
    editMode: ConfigMode;
    pendingConvert: boolean;
    profileId: string;
  }>({
    groupId: "",
    actorId: "",
    linked: false,
    editMode: "custom",
    pendingConvert: false,
    profileId: "",
  });

  useEffect(() => {
    modalStateRef.current = {
      groupId,
      actorId,
      linked: effectiveLinked,
      editMode,
      pendingConvert: pendingConvertToCustom,
      profileId: String(linkedProfileId || "").trim(),
    };
  }, [groupId, actorId, effectiveLinked, editMode, pendingConvertToCustom, linkedProfileId]);

  // 必须在下方拉取 Effect 之前注册：切换编辑对象时先失效旧请求并清空草稿，随后由拉取 Effect 发起新请求。
  useEffect(() => {
    if (!isOpen) {
      initializedIdentityRef.current = "";
      return;
    }
    if (initializedIdentityRef.current === identity) return;
    initializedIdentityRef.current = identity;
    secretFetchSeqRef.current += 1;
    setSecretsRefreshing(false);
    setSecretKeysLoadFailed(false);
    setSecretMasks({});
    setSecretChanges(emptyActorSecretChanges());
    setSecretKeys([]);
  }, [identity, isOpen]);

  const markSecretsSaved = useCallback((keys: string[]) => {
    secretFetchSeqRef.current += 1;
    setSecretChanges(emptyActorSecretChanges());
    setSecretKeys(keys);
    setSecretMasks({});
    setSecretKeysLoadFailed(false);
    setSecretsRefreshing(false);
  }, []);

  const refreshSecretKeys = useCallback(async () => {
    if (editMode !== "custom" || isWebModelRuntime(runtime)) {
      setSecretsRefreshing(false);
      setSecretKeysLoadFailed(false);
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }

    if (linked && pendingConvertToCustom) {
      const profileId = String(linkedProfileId || "").trim();
      if (!profileId) {
        setSecretsRefreshing(false);
        setSecretKeysLoadFailed(false);
        setSecretKeys([]);
        setSecretMasks({});
        return;
      }
      const requestSeq = ++secretFetchSeqRef.current;
      setSecretsRefreshing(true);
      setSecretKeysLoadFailed(false);
      const resp = await (async () => {
        try {
          return await api.fetchActorProfilePrivateEnvKeys(profileId, {
            scope: linkedProfileScope,
            ownerId: linkedProfileOwner,
          });
        } finally {
          if (requestSeq === secretFetchSeqRef.current) setSecretsRefreshing(false);
        }
      })();
      if (requestSeq !== secretFetchSeqRef.current) return;
      const now = modalStateRef.current;
      if (
        now.groupId !== groupId ||
        now.actorId !== actorId ||
        now.editMode !== "custom" ||
        !now.pendingConvert ||
        now.profileId !== profileId
      ) {
        return;
      }

      if (!resp.ok) {
        onError(resp.error?.message || t("failedToLoadSecrets"));
        setSecretKeysLoadFailed(true);
        setSecretKeys([]);
        setSecretMasks({});
        return;
      }

      const loaded = normalizeLoadedActorSecretKeys(resp.result);
      onError(loaded.error);
      setSecretKeysLoadFailed(loaded.loadFailed);
      setSecretKeys(loaded.keys);
      setSecretMasks(loaded.masks);
      return;
    }

    if (effectiveLinked) {
      setSecretsRefreshing(false);
      setSecretKeysLoadFailed(false);
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }

    if (!groupId || !actorId) {
      setSecretsRefreshing(false);
      setSecretKeysLoadFailed(false);
      return;
    }
    const requestForGroupId = groupId;
    const requestForActorId = actorId;
    const requestSeq = ++secretFetchSeqRef.current;
    setSecretsRefreshing(true);
    setSecretKeysLoadFailed(false);
    const resp = await (async () => {
      try {
        return await api.fetchActorPrivateEnvKeys(requestForGroupId, requestForActorId);
      } finally {
        if (requestSeq === secretFetchSeqRef.current) setSecretsRefreshing(false);
      }
    })();
    if (requestSeq !== secretFetchSeqRef.current) return;
    const now = modalStateRef.current;
    if (
      now.groupId !== requestForGroupId ||
      now.actorId !== requestForActorId ||
      now.linked ||
      now.editMode !== "custom"
    ) {
      return;
    }
    if (!resp.ok) {
      const code = String(resp.error?.code || "").trim();
      if (code === "actor_profile_linked_readonly") {
        // Treat as state transition, not a user-facing error.
        onError("");
        setSecretKeysLoadFailed(false);
        setSecretKeys([]);
        setSecretMasks({});
        return;
      }
      onError(resp.error?.message || t("failedToLoadSecrets"));
      setSecretKeysLoadFailed(true);
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }
    const loaded = normalizeLoadedActorSecretKeys(resp.result);
    onError(loaded.error);
    setSecretKeysLoadFailed(loaded.loadFailed);
    setSecretKeys(loaded.keys);
    setSecretMasks(loaded.masks);
  }, [
    actorId,
    editMode,
    effectiveLinked,
    groupId,
    linked,
    linkedProfileId,
    linkedProfileOwner,
    linkedProfileScope,
    onError,
    pendingConvertToCustom,
    runtime,
    t,
  ]);

  useEffect(() => {
    if (!isOpen) return;
    if (isNativeActor || editMode === "profile" || isWebModelRuntime(runtime)) {
      secretFetchSeqRef.current += 1;
      setSecretsRefreshing(false);
      setSecretKeysLoadFailed(false);
      setSecretKeys([]);
      setSecretMasks({});
      return;
    }
    if (!effectiveLinked) void refreshSecretKeys();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, groupId, actorId, editMode, effectiveLinked, runtime, isNativeActor]);

  return {
    secretKeys,
    secretMasks,
    secretChanges,
    setSecretChanges,
    secretsRefreshing,
    secretKeysLoadFailed,
    refreshSecretKeys,
    markSecretsSaved,
  };
}
