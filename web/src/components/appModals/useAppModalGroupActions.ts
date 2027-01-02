import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ChatMessageData, GroupDoc, GroupSettings, LedgerEvent } from "../../types";
import { useChatOutboxStore } from "../../stores/chatOutboxStore";
import { requestWorkspaceNavigation } from "../../stores/workspaceNavigation";
import { useGroupStore, useInboxStore, useUIStore } from "../../stores";
import type { ModalKey } from "./types";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { formatGroupSettingsUpdateError } from "../../utils/groupSettingsErrors";
import { appendQuotedOriginalPerspective, getMessageInsight } from "../../utils/messagePerspective";
import * as api from "../../services/api";

export function useAppModalGroupActions(params: {
  selectedGroupId: string;
  groupDoc: GroupDoc | null;
  events: LedgerEvent[];
  chatWindow: { groupId: string; events?: LedgerEvent[] } | null;
  senderHistoryEvents?: LedgerEvent[];
  relayEventId: string | null;
  relaySource: { groupId: string; event: LedgerEvent } | null;
  inboxTarget: { groupId: string; actorId: string } | null;
  inboxMessages: LedgerEvent[];
  editGroupTitle: string;
  editGroupTopic: string;
  createGroupPath: string;
  createGroupName: string;
  setDirectoryBrowseError: (error: string) => void;
  setBusy: (busy: string) => void;
  showError: (msg: string) => void;
  closeModal: (modal: ModalKey) => void;
  setRelayModal: (eventId: string | null) => void;
  setInboxMessages: (target: { groupId: string; actorId: string }, messages: LedgerEvent[]) => void;
  resetCreateGroupForm: () => void;
  refreshGroups: () => Promise<void>;
  refreshSettings: (groupId?: string) => Promise<void>;
  refreshActors: (groupId?: string, opts?: { includeUnread?: boolean }) => Promise<void>;
  loadGroup: (groupId: string) => Promise<void>;
  setSelectedGroupId: (groupId: string) => void;
  onSelectGroup?: (groupId: string) => void;
  onDeleteGroup: (groupId: string, afterConfirm?: () => void) => Promise<void>;
}) {
  const {
    selectedGroupId,
    groupDoc,
    events,
    chatWindow,
    senderHistoryEvents,
    relayEventId,
    relaySource,
    inboxTarget,
    inboxMessages,
    editGroupTitle,
    editGroupTopic,
    createGroupPath,
    createGroupName,
    setDirectoryBrowseError,
    setBusy,
    showError,
    closeModal,
    setRelayModal,
    setInboxMessages,
    resetCreateGroupForm,
    refreshGroups,
    refreshSettings,
    refreshActors,
    loadGroup,
    setSelectedGroupId,
    onSelectGroup,
    onDeleteGroup,
  } = params;
  const { t } = useTranslation(["actors", "chat", "modals"]);
  const [clearDialog, setClearDialog] = useState<{ groupId: string; title: string } | null>(null);

  const handleActorScopeAttached = useCallback(
    (groupId: string, scope: api.AttachScopeResult["scope"]) => {
      useGroupStore.setState((state) => {
        const doc = state.groupDoc;
        if (state.selectedGroupId !== groupId || doc?.group_id !== groupId) return state;
        const scopes = doc.scopes || [];
        return {
          groupDoc: {
            ...doc,
            scopes: scopes.some((item) => item.scope_key === scope.scope_key)
              ? scopes.map((item) => (item.scope_key === scope.scope_key ? scope : item))
              : [...scopes, scope],
          },
        };
      });
    },
    [],
  );

  const handleUpdateSettings = async (settings: Partial<GroupSettings>): Promise<boolean> => {
    const targetGroupId = String(selectedGroupId || "").trim();
    if (!targetGroupId) return false;
    setBusy("settings-update");
    try {
      const resp = await api.updateSettings(targetGroupId, settings);
      if (!resp.ok) {
        throw new Error(formatGroupSettingsUpdateError(t, resp.error));
      }
      await refreshSettings(targetGroupId);
      return true;
    } finally {
      setBusy("");
    }
  };

  const handleMarkAllRead = async () => {
    if (!inboxTarget || inboxTarget.groupId !== selectedGroupId) return;
    const { groupId, actorId } = inboxTarget;
    if (inboxMessages.length === 0) return;
    const busyKey = `inbox-read:${groupId}:${actorId}`;
    setBusy(busyKey);
    try {
      const resp = await api.readInbox(groupId, actorId, inboxMessages.length);
      if (!resp.ok) {
        if (useInboxStore.getState().inboxTarget === inboxTarget) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      const [inboxResp] = await Promise.all([
        api.fetchInbox(groupId, actorId),
        refreshActors(groupId, { includeUnread: true }),
      ]);
      if (inboxResp.ok) {
        setInboxMessages(inboxTarget, inboxResp.result.messages || []);
      }
    } finally {
      if (useUIStore.getState().busy === busyKey) setBusy("");
    }
  };

  const handleSaveGroupEdit = async () => {
    const targetGroupId = String(selectedGroupId || "").trim();
    if (!targetGroupId) return;
    setBusy("group-update");
    try {
      const resp = await api.updateGroup(targetGroupId, editGroupTitle, editGroupTopic);
      if (!resp.ok) {
        if (useGroupStore.getState().selectedGroupId === targetGroupId) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      if (useGroupStore.getState().selectedGroupId === targetGroupId) {
        closeModal("groupEdit");
      }
      await refreshGroups();
      if (useGroupStore.getState().selectedGroupId === targetGroupId) {
        await loadGroup(targetGroupId);
      }
    } finally {
      setBusy("");
    }
  };

  // The editor closes only once the deletion is confirmed; cancelling keeps its unsaved edits.
  const handleDeleteGroup = () => onDeleteGroup(selectedGroupId, () => closeModal("groupEdit"));

  const openClearDialog = () => {
    if (selectedGroupId)
      setClearDialog({ groupId: selectedGroupId, title: groupDoc?.title || selectedGroupId });
  };

  const handleClearGroupData = async () => {
    if (!clearDialog) return;
    const { groupId } = clearDialog;
    setBusy("group-clear");
    const resp = await api.clearGroupData(groupId);
    if (!resp.ok) {
      showError(formatDaemonError(resp.error));
      setBusy("");
      return;
    }
    useChatOutboxStore.getState().clearGroup(groupId);
    // The Group keeps its ID, so everything this page cached for it is out of date.
    const reload = () => window.location.reload();
    if (resp.result.cleanup_error) {
      showError(t("clearDataLeftover"));
      window.setTimeout(reload, 5000);
    } else reload();
  };

  const handleCreateGroup = async () => {
    const path = createGroupPath.trim();
    if (!path) return;
    const dirName = path.split("/").filter(Boolean).pop() || "working-group";
    const title = createGroupName.trim() || dirName;
    setBusy("create");
    setDirectoryBrowseError("");
    try {
      const resp = await api.createGroupWithScope(title, path);
      if (!resp.ok) {
        const message = formatDaemonError(resp.error);
        setDirectoryBrowseError(message);
        showError(message);
        return;
      }
      const groupId = resp.result.group_id;
      resetCreateGroupForm();
      closeModal("createGroup");
      await refreshGroups();
      // Like a click in the Group list, this also leaves a remote Group or the waiting list.
      requestWorkspaceNavigation(() => (onSelectGroup ?? setSelectedGroupId)(groupId));
    } finally {
      setBusy("");
    }
  };

  const relaySourceGroupId = useMemo(() => {
    const fromStore = relaySource?.groupId ? String(relaySource.groupId) : "";
    if (fromStore.trim()) return fromStore.trim();
    return String(selectedGroupId || "").trim();
  }, [relaySource, selectedGroupId]);

  const relaySourceEvent = useMemo(() => {
    if (relaySource?.event) return relaySource.event;
    const eid = String(relayEventId || "").trim();
    if (!eid) return null;
    const fromWindow =
      chatWindow && String(chatWindow.groupId || "") === String(selectedGroupId || "")
        ? (chatWindow.events || []).find((ev) => String(ev.id || "") === eid) || null
        : null;
    if (fromWindow) return fromWindow;
    const fromLive = (events || []).find((ev) => String(ev.id || "") === eid) || null;
    if (fromLive) return fromLive;
    return (senderHistoryEvents || []).find((ev) => String(ev.id || "") === eid) || null;
  }, [chatWindow, events, relayEventId, relaySource, selectedGroupId, senderHistoryEvents]);

  const handleRelayMessage = async (dstGroupId: string, toTokens: string[], note: string) => {
    const src = relaySourceEvent;
    const srcGroupId = relaySourceGroupId;
    const dstGroup = String(dstGroupId || "").trim();
    const srcEventId = src?.id ? String(src.id) : "";
    if (!src || !srcGroupId || !srcEventId) return;
    if (!dstGroup) return;
    if (dstGroup === srcGroupId) {
      showError(t("destGroupDifferent"));
      return;
    }

    const d = src.data as ChatMessageData | undefined;
    const srcText = typeof d?.text === "string" ? d.text : "";
    const srcInsight = getMessageInsight(d);
    const srcQuoteText = typeof d?.quote_text === "string" ? d.quote_text.trim() : "";
    const noteText = String(note || "").trim();
    const relayBody = [noteText, String(srcText || "").trim()].filter(Boolean).join("\n\n");
    const relayText = appendQuotedOriginalPerspective(relayBody, srcInsight, src.by || "sender");
    if (!relayText.trim()) {
      showError(t("relayTextEmpty"));
      return;
    }

    const to = (toTokens || []).map((token) => String(token || "").trim()).filter((token) => token);

    setBusy("relay");
    try {
      const resp = await api.relayMessage(
        dstGroup,
        relayText,
        to,
        { groupId: srcGroupId, eventId: srcEventId },
        srcQuoteText,
      );
      if (!resp.ok) {
        showError(formatDaemonError(resp.error));
        return;
      }
      setRelayModal(null);
      await refreshGroups();
    } finally {
      setBusy("");
    }
  };

  return {
    clearDialog,
    setClearDialog,
    relaySourceGroupId,
    relaySourceEvent,
    handleActorScopeAttached,
    handleUpdateSettings,
    handleMarkAllRead,
    handleSaveGroupEdit,
    handleDeleteGroup,
    openClearDialog,
    handleClearGroupData,
    handleCreateGroup,
    handleRelayMessage,
  };
}
