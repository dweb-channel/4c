import { useCallback, useEffect, useState, type MutableRefObject } from "react";
import { useTranslation } from "react-i18next";
import { joinRuntimeSentences } from "../../../features/runtimeSwitch/runtimeSwitchOutcome";
import * as api from "../../../services/api";
import type { Actor, ActorAvatarBadge, ActorAvatarBadgeColor } from "../../../types";
import { formatDaemonError } from "../../../utils/daemonErrorText";

/**
 * 编辑弹窗头像上传、文字徽章应用、清除与保存前待应用徽章结算 Hook。
 */
export function useEditActorAvatar({
  isOpen,
  groupId,
  actorId,
  savedActor,
  avatarVisitRef,
  onAvatarChanged,
  onError,
  onNotice,
  onConflict,
}: {
  isOpen: boolean;
  groupId: string;
  actorId: string;
  savedActor?: Actor;
  avatarVisitRef: MutableRefObject<{ identity: string }>;
  onAvatarChanged?: (updated: Actor, previous?: Actor) => Promise<boolean | void>;
  onError: (message: string) => void;
  onNotice: (message: string) => void;
  onConflict: () => void;
}) {
  const { t } = useTranslation("actors");
  const [avatarBusy, setAvatarBusy] = useState<"" | "upload" | "badge" | "clear">("");
  // Initials chosen in the avatar field but not yet applied; Save applies them first.
  const [pendingBadge, setPendingBadge] = useState<{
    badge: ActorAvatarBadge | null;
    invalid: boolean;
  }>({ badge: null, invalid: false });

  useEffect(() => {
    setPendingBadge({ badge: null, invalid: false });
  }, [groupId, actorId, isOpen]);

  const handlePendingBadgeChange = useCallback(
    (badge: ActorAvatarBadge | null, invalid: boolean) =>
      setPendingBadge((prev) =>
        prev.badge === badge && prev.invalid === invalid ? prev : { badge, invalid },
      ),
    [],
  );

  const badgePending = Boolean(pendingBadge.badge) || pendingBadge.invalid;

  const handleUploadAvatar = async (file: File | null) => {
    if (!file || !groupId || !actorId || avatarBusy !== "") return;
    const visit = avatarVisitRef.current;
    setAvatarBusy("upload");
    onError("");
    onNotice("");
    try {
      const resp = await api.uploadActorAvatar(groupId, actorId, file);
      if (avatarVisitRef.current !== visit) return;
      if (!resp.ok) {
        onError(formatDaemonError(resp.error, t("avatarUploadFailed")));
        return;
      }
      const adopted = await onAvatarChanged?.(resp.result.actor, savedActor);
      if (avatarVisitRef.current !== visit) return;
      if (adopted === false) {
        onConflict();
        onError(joinRuntimeSentences([t("avatarSaved"), t("runtimeSwitch.conflict")]));
        return;
      }
      onNotice(t("avatarSaved"));
    } catch {
      if (avatarVisitRef.current === visit) onError(t("avatarUploadFailed"));
    } finally {
      if (avatarVisitRef.current === visit) setAvatarBusy("");
    }
  };

  /** Resolves true once the badge is saved and adopted, so a caller may continue. */
  const handleApplyAvatarBadge = async (payload: {
    initials: string;
    color: ActorAvatarBadgeColor;
  }): Promise<boolean> => {
    if (!groupId || !actorId || avatarBusy !== "") return false;
    const visit = avatarVisitRef.current;
    setAvatarBusy("badge");
    onError("");
    onNotice("");
    try {
      const resp = await api.setActorAvatarBadge(groupId, actorId, payload);
      if (avatarVisitRef.current !== visit) return false;
      if (!resp.ok) {
        onError(formatDaemonError(resp.error, t("saveFailed")));
        return false;
      }
      const adopted = await onAvatarChanged?.(resp.result.actor, savedActor);
      if (avatarVisitRef.current !== visit) return false;
      if (adopted === false) {
        onConflict();
        onError(joinRuntimeSentences([t("avatarSaved"), t("runtimeSwitch.conflict")]));
        return false;
      }
      onNotice(t("avatarSaved"));
      return true;
    } catch {
      if (avatarVisitRef.current === visit) onError(t("saveFailed"));
      return false;
    } finally {
      if (avatarVisitRef.current === visit) setAvatarBusy("");
    }
  };

  /**
   * Initials chosen but not applied. Alone, Save applies them. With other changes, saving waits
   * for Apply: those saves can still be cancelled at a confirmation, and an applied badge
   * replaces a stored image and is copied into messages sent afterwards.
   * Returns true when the caller may continue.
   */
  const applyPendingBadge = async (otherChanges: boolean): Promise<boolean> => {
    if (!badgePending) return true;
    if (pendingBadge.invalid || !pendingBadge.badge) {
      onError(t("avatarInvalidInitials"));
      return false;
    }
    if (otherChanges) {
      onError(t("avatarDraftIncomplete"));
      return false;
    }
    return handleApplyAvatarBadge({
      initials: pendingBadge.badge.text,
      color: pendingBadge.badge.color,
    });
  };

  const handleClearAvatar = async () => {
    if (!groupId || !actorId || avatarBusy !== "") return;
    const visit = avatarVisitRef.current;
    setAvatarBusy("clear");
    onError("");
    onNotice("");
    try {
      const resp = await api.clearActorAvatar(groupId, actorId);
      if (avatarVisitRef.current !== visit) return;
      if (!resp.ok) {
        onError(formatDaemonError(resp.error, t("saveFailed")));
        return;
      }
      const adopted = await onAvatarChanged?.(resp.result.actor, savedActor);
      if (avatarVisitRef.current !== visit) return;
      if (adopted === false) {
        onConflict();
        onError(joinRuntimeSentences([t("avatarReset"), t("runtimeSwitch.conflict")]));
        return;
      }
      onNotice(t("avatarReset"));
    } catch {
      if (avatarVisitRef.current === visit) onError(t("saveFailed"));
    } finally {
      if (avatarVisitRef.current === visit) setAvatarBusy("");
    }
  };

  return {
    avatarBusy,
    setAvatarBusy,
    badgePending,
    handlePendingBadgeChange,
    handleUploadAvatar,
    handleApplyAvatarBadge,
    handleClearAvatar,
    applyPendingBadge,
  };
}
