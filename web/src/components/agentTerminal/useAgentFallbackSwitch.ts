import { useCallback, useEffect, useState } from "react";
import type { Actor } from "../../types";
import { useUIStore } from "../../stores";
import {
  actorHasFallbackProfile,
  describeFallbackHeaderStatus,
  executeActorFallbackSwitch,
  inferFallbackProfileLabel,
  isActorCurrentlyWorking,
  resolveFallbackProfileName,
  runtimeDisplayLabel,
} from "../../features/runtimeSwitch/fallbackSwitch";
import type { ActorsTranslate } from "./agentStatusPresentation";

export interface AgentFallbackErrorState {
  message: string;
  detail?: string;
  code?: string;
  kind?: "start_failed" | "primary_unavailable" | "switch_failed";
  tone?: "error" | "warning";
}

interface UseAgentFallbackSwitchParams {
  actor: Actor;
  groupId: string;
  isVisible: boolean;
  isNativeSession: boolean;
  isWebModel: boolean;
  locale?: string;
  t: ActorsTranslate;
}

export function useAgentFallbackSwitch({
  actor,
  groupId,
  isVisible,
  isNativeSession,
  isWebModel,
  locale,
  t,
}: UseAgentFallbackSwitchParams) {
  const [fallbackBusy, setFallbackBusy] = useState(false);
  const [fallbackPendingDirection, setFallbackPendingDirection] = useState<
    "activate" | "restore" | null
  >(null);
  const [resolvedFallbackName, setResolvedFallbackName] = useState("");
  const [dismissedAutoError, setDismissedAutoError] = useState("");
  const [fallbackError, setFallbackError] = useState<AgentFallbackErrorState | null>(null);

  const fallbackTransitioning = fallbackBusy || Boolean(actor.fallback_switching);
  const fallbackProfileId = String(actor.fallback_profile_id || "").trim();
  const fallbackProfileScope = actor.fallback_profile_scope;
  const fallbackProfileOwner = actor.fallback_profile_owner;

  useEffect(() => {
    if (!isVisible || !fallbackProfileId) {
      setResolvedFallbackName("");
      return;
    }
    let cancelled = false;
    setResolvedFallbackName(inferFallbackProfileLabel(fallbackProfileId));
    void resolveFallbackProfileName({
      fallback_profile_id: fallbackProfileId,
      fallback_profile_scope: fallbackProfileScope,
      fallback_profile_owner: fallbackProfileOwner,
    }).then((name) => {
      if (!cancelled && name) setResolvedFallbackName(name);
    });
    return () => {
      cancelled = true;
    };
  }, [fallbackProfileId, fallbackProfileOwner, fallbackProfileScope, isVisible]);

  const fallbackProfileName =
    resolvedFallbackName || inferFallbackProfileLabel(actor.fallback_profile_id);

  const fallbackSwitchingText = (() => {
    if (!fallbackTransitioning) return "";
    const restoring =
      fallbackPendingDirection === "restore" ||
      (!fallbackPendingDirection && Boolean(actor.fallback_active));
    if (restoring) {
      const primaryLabel = runtimeDisplayLabel(actor.primary_runtime);
      return primaryLabel
        ? t("fallback.restoringPrimary", { name: primaryLabel })
        : t("fallback.switching");
    }
    return fallbackProfileName
      ? t("fallback.switchingTo", { name: fallbackProfileName })
      : t("fallback.switchingToFallback");
  })();

  const fallbackHeaderStatus = describeFallbackHeaderStatus(
    actor,
    (key, params) => t(key, params),
    { locale },
  );

  const autoFallbackErrorMessage =
    !actor.fallback_active &&
    actor.fallback_auto_error &&
    actor.fallback_auto_error !== dismissedAutoError
      ? actor.fallback_auto_error
      : "";

  const handleFallbackSwitch = useCallback(
    async (active: boolean) => {
      if (fallbackBusy) return;
      setFallbackBusy(true);
      setFallbackPendingDirection(active ? "activate" : "restore");
      setFallbackError(null);
      try {
        const result = await executeActorFallbackSwitch({
          groupId,
          actor,
          active,
          targetLabel: active ? fallbackProfileName || undefined : undefined,
          t: (key, params) => t(key, params),
        });
        if (result.ok) {
          if (result.startError) {
            // 配置已切过去但新引擎未起来：持久化展示简短结论 + 重试 + 可展开原始错误详情。
            setFallbackError({
              message: result.startError.summary,
              detail: result.startError.detail,
              kind: "start_failed",
              tone: "warning",
            });
          } else {
            useUIStore.getState().showNotice({ message: result.notice });
          }
        } else {
          // 终端顶栏下方已有紧贴当事成员的错误提示条，不再重复弹全局 toast。
          setFallbackError({
            message: result.error,
            code: result.code,
            kind:
              result.code === "fallback_primary_unavailable"
                ? "primary_unavailable"
                : "switch_failed",
            tone: "error",
          });
        }
      } finally {
        setFallbackBusy(false);
        setFallbackPendingDirection(null);
      }
    },
    [actor, fallbackBusy, fallbackProfileName, groupId, t],
  );

  const fallbackMenuAction =
    !isNativeSession && !isWebModel && (actor.fallback_active || actorHasFallbackProfile(actor))
      ? {
          active: Boolean(actor.fallback_active),
          label: actor.fallback_active
            ? runtimeDisplayLabel(actor.primary_runtime)
              ? t("fallback.restorePrimaryNamed", {
                  name: runtimeDisplayLabel(actor.primary_runtime),
                })
              : t("fallback.restorePrimary")
            : fallbackProfileName
              ? t("fallback.switchToFallbackNamed", { name: fallbackProfileName })
              : t("fallback.switchToFallback"),
          interruptsTurn: isActorCurrentlyWorking(actor),
          onTrigger: () => void handleFallbackSwitch(!actor.fallback_active),
        }
      : null;

  return {
    fallbackTransitioning,
    fallbackProfileName,
    fallbackSwitchingText,
    fallbackHeaderStatus,
    fallbackError,
    setFallbackError,
    autoFallbackErrorMessage,
    setDismissedAutoError,
    handleFallbackSwitch,
    fallbackMenuAction,
  };
}
