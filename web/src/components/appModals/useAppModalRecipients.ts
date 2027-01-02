import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  Actor,
  ChatMessageData,
  GroupDoc,
  GroupMeta,
  LedgerEvent,
  LedgerEventStatusPayload,
} from "../../types";
import { useGroupStore, useModalStore } from "../../stores";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";
import { getRecipientActorIdsForEvent } from "../../hooks/useSSE";
import { hasPendingActorSwitch } from "../../features/runtimeSwitch/runtimeSwitchState";
import { actorGenerationIdentity } from "../../utils/actorIdentity";
import { CHET_NAME, CHET_PRINCIPAL } from "../../utils/chetIdentity";
import { projectCrossGroupRecipients, projectMessageMode } from "../../utils/crossGroupRecipients";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { keepLiveReceipts } from "../../utils/mergeLedgerEvents";
import { buildToLabel } from "../messageBubble/model";
import * as api from "../../services/api";
import { fetchLocalSessionRecovery } from "../../services/api/localSessions";
import { findChatMessageInLists, type AppModalMessageMeta, type MessageMetaEntry } from "./types";

export function useAppModalRecipients(params: {
  selectedGroupId: string;
  groups: GroupMeta[];
  groupDoc: GroupDoc | null;
  actors: Actor[];
  events: LedgerEvent[];
  chatWindowEvents?: LedgerEvent[];
  senderHistoryEvents?: LedgerEvent[];
  recipientsEventId: string | null;
  readOnly?: boolean;
  canManageGroups: boolean;
  onOpenMember?: (groupId: string, actorId: string) => void;
  mergeEventStatuses: (
    statuses: Record<string, LedgerEventStatusPayload>,
    groupId?: string,
  ) => void;
  showError: (msg: string) => void;
  showNotice: (notice: { message: string; actionLabel?: string; onAction?: () => void }) => void;
}) {
  const {
    selectedGroupId,
    groups,
    groupDoc,
    actors,
    events,
    chatWindowEvents,
    senderHistoryEvents,
    recipientsEventId,
    readOnly,
    canManageGroups,
    onOpenMember,
    mergeEventStatuses,
    showError,
    showNotice,
  } = params;
  const { t } = useTranslation(["actors", "chat", "modals"]);
  const [messageActionBusy, setMessageActionBusy] = useState("");

  // Recipients read as the message head's To line reads: members by name, the user as the
  // message head names them.
  const actorDisplayNames = useActorDisplayNameMap(actors);
  const userRecipientLabel = readOnly ? t("chat:senderUser") : t("chat:messageAuthorYou");

  // Compute messageMeta for RecipientsModal (moved from App.tsx)
  const messageMetaEvent = useMemo(() => {
    if (!recipientsEventId) return null;
    return findChatMessageInLists(
      [events, chatWindowEvents, senderHistoryEvents],
      recipientsEventId,
    );
  }, [chatWindowEvents, events, senderHistoryEvents, recipientsEventId]);

  const messageMeta = useMemo<AppModalMessageMeta | null>(() => {
    if (!messageMetaEvent) return null;
    // Type guard: ensure data.to is an array.
    const metaData = messageMetaEvent.data as ChatMessageData | undefined;
    const dstGroupId = String(metaData?.dst_group_id || "").trim();
    const toTokensList = dstGroupId
      ? projectCrossGroupRecipients(metaData)
      : (Array.isArray(metaData?.to) ? metaData.to : [])
          .map((x) => String(x || "").trim())
          .filter((s) => s.length > 0);
    const toLabel = buildToLabel({
      hasDestination: !!dstGroupId,
      dstGroupId,
      dstTo: toTokensList,
      groupLabelById: {},
      // An old record without recipients lists the whole Group below, so it reads as @all.
      recipients: toTokensList.length > 0 ? toTokensList : ["@all"],
      displayNameMap: actorDisplayNames,
      userLabel: userRecipientLabel,
    });
    const messageMode = projectMessageMode(metaData) || "send";
    const rs =
      messageMetaEvent._read_status && typeof messageMetaEvent._read_status === "object"
        ? messageMetaEvent._read_status
        : null;

    const os =
      messageMetaEvent._obligation_status && typeof messageMetaEvent._obligation_status === "object"
        ? messageMetaEvent._obligation_status
        : null;
    if (metaData?.dst_instance_id) {
      const delivery = messageMetaEvent._connect_delivery || { state: "queued" as const };
      const titles = metaData.dst_actor_titles || {};
      return {
        sourceEventId: String(messageMetaEvent.id || ""),
        toLabel: toTokensList.map((id) => titles[id] || id).join(", "),
        entries: toTokensList.map((id) => ({
          id,
          label: titles[id] || id,
          cleared:
            messageMode === "request_reply"
              ? !!os?.[id]?.replied || !!os?.[id]?.cancelled
              : delivery.state === "sent",
          deliveryState: "",
          read: false,
          replied: !!os?.[id]?.replied,
          replyRequested: messageMode === "request_reply",
          cancelled: !!os?.[id]?.cancelled,
        })),
        statusKind: messageMode === "request_reply" ? ("reply" as const) : ("delivery" as const),
        messageMode,
        remoteDelivery: delivery,
        canCancelReply:
          messageMode === "request_reply" &&
          !messageMetaEvent._connect_cancellation &&
          toTokensList.some((id) => !os?.[id]?.replied && !os?.[id]?.cancelled),
      };
    }
    if (os) {
      const recipientIds = Object.keys(os);
      const recipientIdSet = new Set(recipientIds);
      const entries = [
        ...actors
          .map((a) => String(a.id || ""))
          .filter((id) => id && recipientIdSet.has(id))
          .map((id) => {
            const deliveryState = String(os[id]?.delivery_state || "");
            return {
              id,
              label: actorDisplayNames.get(id),
              cleared:
                messageMode === "mail"
                  ? !!rs?.[id]
                  : messageMode === "request_reply"
                    ? !!os[id]?.replied || !!os[id]?.cancelled
                    : ["accepted", "ambiguous"].includes(deliveryState),
              deliveryState,
              deliveryReason: String(os[id]?.delivery_reason || ""),
              deliveryReasonCode: String(os[id]?.delivery_reason_code || "") || undefined,
              deliveryEvidence: String(os[id]?.delivery_evidence || "") || undefined,
              waitingReason: String(os[id]?.waiting_reason || "") || undefined,
              read: !!rs?.[id],
              replied: !!os[id]?.replied,
              replyRequested: !!os[id]?.reply_requested,
              cancelled: !!os[id]?.cancelled,
            };
          }),
        recipientIdSet.has("user")
          ? {
              id: "user",
              label: userRecipientLabel,
              cleared:
                messageMode === "mail"
                  ? !!rs?.user
                  : messageMode === "request_reply"
                    ? !!os.user?.replied || !!os.user?.cancelled
                    : ["accepted", "ambiguous"].includes(String(os.user?.delivery_state || "")),
              deliveryState: String(os["user"]?.delivery_state || ""),
              read: !!rs?.user,
              replied: !!os["user"]?.replied,
              replyRequested: !!os["user"]?.reply_requested,
              cancelled: !!os["user"]?.cancelled,
            }
          : null,
        // Chet takes a message in its own panel, which this Group's ledger does not
        // record, so only a request's reply or cancellation is shown for it.
        os[CHET_PRINCIPAL]?.reply_requested
          ? {
              id: CHET_PRINCIPAL,
              label: CHET_NAME,
              cleared: !!os[CHET_PRINCIPAL]?.replied || !!os[CHET_PRINCIPAL]?.cancelled,
              deliveryState: "",
              read: false,
              replied: !!os[CHET_PRINCIPAL]?.replied,
              replyRequested: true,
              cancelled: !!os[CHET_PRINCIPAL]?.cancelled,
            }
          : null,
      ].filter(Boolean) as MessageMetaEntry[];
      return {
        sourceEventId: String(messageMetaEvent.id || ""),
        toLabel,
        entries,
        statusKind:
          messageMode === "mail"
            ? ("read" as const)
            : messageMode === "request_reply"
              ? ("reply" as const)
              : ("delivery" as const),
        messageMode,
        canCancelReply: recipientIds.some(
          (id) => !!os[id]?.reply_requested && !os[id]?.replied && !os[id]?.cancelled,
        ),
      };
    }

    const recipientIds = rs
      ? Object.keys(rs)
      : getRecipientActorIdsForEvent(messageMetaEvent, actors);
    const recipientIdSet = new Set(recipientIds);
    const entries = actors
      .map((a) => String(a.id || ""))
      .filter((id) => id && recipientIdSet.has(id))
      .map((id) => ({
        id,
        label: actorDisplayNames.get(id),
        cleared: !!(rs && rs[id]),
        deliveryState: "",
        read: !!(rs && rs[id]),
        replied: false,
        replyRequested: false,
        cancelled: false,
      }));

    return {
      sourceEventId: String(messageMetaEvent.id || ""),
      toLabel,
      entries,
      statusKind:
        messageMode === "mail"
          ? ("read" as const)
          : messageMode === "request_reply"
            ? ("reply" as const)
            : ("delivery" as const),
      messageMode,
      canCancelReply: false,
    };
  }, [actorDisplayNames, actors, messageMetaEvent, userRecipientLabel]);

  const recipientsStatusRefreshRef = useRef<{ seq: number; controller: AbortController | null }>({
    seq: 0,
    controller: null,
  });

  const cancelMessageStatusRefresh = useCallback(() => {
    recipientsStatusRefreshRef.current.seq += 1;
    recipientsStatusRefreshRef.current.controller?.abort();
    recipientsStatusRefreshRef.current.controller = null;
  }, []);

  const refreshMessageStatus = useCallback(
    async (eventId: string, options?: { groupId?: string; requireOpen?: boolean }) => {
      const targetGroupId = String(options?.groupId ?? selectedGroupId ?? "").trim();
      const targetEventId = String(eventId || "").trim();
      if (!targetGroupId || !targetEventId) return;
      cancelMessageStatusRefresh();
      const seq = recipientsStatusRefreshRef.current.seq;
      const controller = new AbortController();
      recipientsStatusRefreshRef.current.controller = controller;
      const beforeBucket = useGroupStore.getState().chatByGroup[targetGroupId];
      const beforeEvent = findChatMessageInLists(
        [
          beforeBucket?.events,
          beforeBucket?.chatWindow?.events,
          beforeBucket?.senderHistory?.events,
        ],
        targetEventId,
      );
      try {
        const statusResp = await api.fetchLedgerStatuses(targetGroupId, [targetEventId], {
          noCache: true,
          signal: controller.signal,
        });
        if (recipientsStatusRefreshRef.current.seq === seq) {
          recipientsStatusRefreshRef.current.controller = null;
        }
        if (
          !statusResp.ok ||
          controller.signal.aborted ||
          recipientsStatusRefreshRef.current.seq !== seq
        ) {
          return;
        }
        if (
          options?.requireOpen &&
          (useGroupStore.getState().selectedGroupId !== targetGroupId ||
            useModalStore.getState().recipientsEventId !== targetEventId)
        ) {
          return;
        }
        const statuses: Record<string, LedgerEventStatusPayload> | undefined =
          statusResp.result.statuses;
        const rawStatus = statuses?.[targetEventId];
        if (!rawStatus) return;
        const liveBucket = useGroupStore.getState().chatByGroup[targetGroupId];
        const liveEvent = findChatMessageInLists(
          [liveBucket?.events, liveBucket?.chatWindow?.events, liveBucket?.senderHistory?.events],
          targetEventId,
        );
        const nextStatus =
          beforeEvent && liveEvent
            ? keepLiveReceipts(rawStatus, beforeEvent, liveEvent)
            : rawStatus;
        mergeEventStatuses({ [targetEventId]: nextStatus }, targetGroupId);
      } catch {
        if (recipientsStatusRefreshRef.current.seq === seq) {
          recipientsStatusRefreshRef.current.controller = null;
        }
      }
    },
    [cancelMessageStatusRefresh, mergeEventStatuses, selectedGroupId],
  );

  const handleDeliverMessage = useCallback(
    async (actorId: string, forceAmbiguous: boolean) => {
      const targetGroupId = String(selectedGroupId || "").trim();
      const eventId = String(messageMeta?.sourceEventId || "").trim();
      if (!targetGroupId || !eventId || !actorId) return;
      const recipient =
        canManageGroups && !readOnly && !forceAmbiguous && onOpenMember
          ? actors.find((actor) => actor.id === actorId)
          : undefined;
      const sourceId =
        recipient?.external_session_kind === "device" ? recipient.external_session_id : undefined;
      const generation = recipient && actorGenerationIdentity(recipient);
      cancelMessageStatusRefresh();
      setMessageActionBusy(`deliver:${actorId}`);
      try {
        const resp = await api.deliverMessage(targetGroupId, eventId, [actorId], forceAmbiguous);
        if (!resp.ok) {
          if (
            resp.error?.code === "delivery_in_progress" &&
            sourceId &&
            generation &&
            onOpenMember
          ) {
            const stillBound = () => {
              const state = useGroupStore.getState();
              if (
                state.selectedGroupId !== targetGroupId ||
                state.selectedGroupActorStatusProvisional
              ) {
                return false;
              }
              const current = state.actors.find((actor) => actor.id === actorId);
              return (
                current?.external_session_id === sourceId &&
                actorGenerationIdentity(current) === generation
              );
            };
            const actionIsCurrent = () =>
              useModalStore.getState().recipientsEventId === eventId && stillBound();
            if (actionIsCurrent()) {
              const status = await fetchLocalSessionRecovery(targetGroupId, actorId);
              if (
                status.ok &&
                status.result.group_id === targetGroupId &&
                status.result.actor_id === actorId &&
                status.result.source_id === sourceId &&
                status.result.remote === true &&
                status.result.recovery.state === "device_access_ended" &&
                actionIsCurrent()
              ) {
                showNotice({
                  message: t("nativeSession.recovery.states.device_access_ended"),
                  actionLabel: t("settings:update.viewMember"),
                  onAction: () => {
                    if (stillBound()) onOpenMember(targetGroupId, actorId);
                  },
                });
                return;
              }
            }
          }
          if (useGroupStore.getState().selectedGroupId === targetGroupId) {
            showError(formatDaemonError(resp.error));
          }
          return;
        }
        if (
          useGroupStore.getState().selectedGroupId === targetGroupId &&
          useModalStore.getState().recipientsEventId === eventId
        ) {
          await refreshMessageStatus(eventId, { groupId: targetGroupId, requireOpen: true });
        }
      } finally {
        setMessageActionBusy("");
      }
    },
    [
      actors,
      canManageGroups,
      cancelMessageStatusRefresh,
      messageMeta?.sourceEventId,
      onOpenMember,
      readOnly,
      refreshMessageStatus,
      selectedGroupId,
      showError,
      showNotice,
      t,
    ],
  );

  const handleCancelReplyRequest = useCallback(async () => {
    const targetGroupId = String(selectedGroupId || "").trim();
    const eventId = String(messageMeta?.sourceEventId || "").trim();
    if (!targetGroupId || !eventId) return;
    cancelMessageStatusRefresh();
    setMessageActionBusy("cancel-reply");
    try {
      const resp = await api.cancelReplyRequest(targetGroupId, eventId);
      if (!resp.ok) {
        if (useGroupStore.getState().selectedGroupId === targetGroupId) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      if (
        useGroupStore.getState().selectedGroupId === targetGroupId &&
        useModalStore.getState().recipientsEventId === eventId
      ) {
        await refreshMessageStatus(eventId, { groupId: targetGroupId, requireOpen: true });
      }
    } finally {
      setMessageActionBusy("");
    }
  }, [
    cancelMessageStatusRefresh,
    messageMeta?.sourceEventId,
    refreshMessageStatus,
    selectedGroupId,
    showError,
  ]);

  const recipientsSourceEventId = String(messageMeta?.sourceEventId || "").trim();
  const recipientsLifecycleKey = useMemo(() => {
    if (!selectedGroupId || !recipientsSourceEventId || !messageMeta) return "";
    const selectedGroupMeta =
      groups.find((g) => String(g.group_id || "") === selectedGroupId) || null;
    const groupState = String(
      (groupDoc?.group_id === selectedGroupId ? groupDoc.state : undefined) ??
        selectedGroupMeta?.state ??
        "",
    );
    const actorById = new Map(actors.map((actor) => [String(actor.id || ""), actor]));
    const recipientStates = messageMeta.entries
      .filter((entry) => entry.id !== "user" && entry.id !== CHET_PRINCIPAL)
      .map((entry) => {
        const actor = actorById.get(entry.id);
        if (!actor) return `${entry.id}:missing`;
        const enabled = actor.enabled === false ? "0" : "1";
        const switching = hasPendingActorSwitch(groupDoc, actor, selectedGroupId) ? "1" : "0";
        return `${entry.id}:${enabled}:${switching}`;
      })
      .sort()
      .join("|");
    return `${groupState}#${recipientStates}`;
  }, [actors, groupDoc, groups, messageMeta, recipientsSourceEventId, selectedGroupId]);

  useEffect(() => {
    if (!selectedGroupId || !recipientsSourceEventId) return;
    void refreshMessageStatus(recipientsSourceEventId, {
      groupId: selectedGroupId,
      requireOpen: true,
    });
    return () => {
      cancelMessageStatusRefresh();
    };
  }, [
    cancelMessageStatusRefresh,
    recipientsLifecycleKey,
    recipientsSourceEventId,
    refreshMessageStatus,
    selectedGroupId,
  ]);

  return {
    messageMetaEvent,
    messageMeta,
    messageActionBusy,
    handleDeliverMessage,
    handleCancelReplyRequest,
  };
}
