import { useCallback, useEffect, useMemo, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { GroupPresentation, LedgerEvent, PresentationMessageRef } from "../../types";
import { useGroupStore } from "../../stores";
import { findPresentationSlot } from "../../utils/presentation";
import { buildPresentationRefForSlot } from "../../utils/presentationRefs";
import { formatDaemonError } from "../../utils/daemonErrorText";
import * as api from "../../services/api";
import {
  sortPresentationSlotIds,
  type OpenChatWindowFn,
  type PresentationPinState,
  type PresentationViewerState,
} from "./types";

export function useAppModalPresentation(params: {
  selectedGroupId: string;
  events: LedgerEvent[];
  chatWindow: { groupId: string; events?: LedgerEvent[] } | null;
  senderHistoryEvents?: LedgerEvent[];
  groupPresentation: GroupPresentation | null;
  presentationViewer: PresentationViewerState | null;
  presentationPin: PresentationPinState | null;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  onStartReply: (ev: LedgerEvent) => void;
  setBusy: (busy: string) => void;
  showError: (msg: string) => void;
  setGroupPresentation: (presentation: GroupPresentation | null) => void;
  setPresentationViewer: (viewer: PresentationViewerState | null) => void;
  setPresentationPin: (pin: PresentationPinState | null) => void;
  clearPresentationSlotAttention: (groupId: string, slotId: string) => void;
  setQuotedPresentationRef: (ref: PresentationMessageRef | null) => void;
  setComposerDestGroupId: (groupId: string) => void;
  setActiveTab: (tab: string) => void;
  setChatMobileSurface: (
    groupId: string,
    surface: "messages" | "files" | "tasks" | "presentation",
  ) => void;
  setGroupWorkView: (groupId: string, view: "messages" | "terminals") => void;
  openChatWindow: OpenChatWindowFn;
}) {
  const {
    selectedGroupId,
    events,
    chatWindow,
    senderHistoryEvents,
    groupPresentation,
    presentationViewer,
    presentationPin,
    composerRef,
    onStartReply,
    setBusy,
    showError,
    setGroupPresentation,
    setPresentationViewer,
    setPresentationPin,
    clearPresentationSlotAttention,
    setQuotedPresentationRef,
    setComposerDestGroupId,
    setActiveTab,
    setChatMobileSurface,
    setGroupWorkView,
    openChatWindow,
  } = params;
  const { t } = useTranslation(["actors", "chat", "modals"]);
  const [presentationViewerCacheByGroup, setPresentationViewerCacheByGroup] = useState<
    Record<string, string[]>
  >({});

  const rememberPresentationViewerSlot = useCallback((groupId: string, slotId: string) => {
    const normalizedGroupId = String(groupId || "").trim();
    const normalizedSlotId = String(slotId || "").trim();
    if (!normalizedGroupId || !normalizedSlotId) return;
    setPresentationViewerCacheByGroup((current) => {
      const existing = current[normalizedGroupId] || [];
      if (existing.includes(normalizedSlotId)) return current;
      return {
        ...current,
        [normalizedGroupId]: sortPresentationSlotIds([...existing, normalizedSlotId]),
      };
    });
  }, []);

  const forgetPresentationViewerSlot = useCallback((groupId: string, slotId: string) => {
    const normalizedGroupId = String(groupId || "").trim();
    const normalizedSlotId = String(slotId || "").trim();
    if (!normalizedGroupId || !normalizedSlotId) return;
    setPresentationViewerCacheByGroup((current) => {
      const existing = current[normalizedGroupId] || [];
      if (!existing.includes(normalizedSlotId)) return current;
      const nextSlots = existing.filter((item) => item !== normalizedSlotId);
      if (nextSlots.length === existing.length) return current;
      if (nextSlots.length === 0) {
        const next = { ...current };
        delete next[normalizedGroupId];
        return next;
      }
      return { ...current, [normalizedGroupId]: nextSlots };
    });
  }, []);

  useEffect(() => {
    if (presentationViewer && presentationViewer.groupId !== selectedGroupId) {
      setPresentationViewer(null);
    }
  }, [presentationViewer, selectedGroupId, setPresentationViewer]);

  useEffect(() => {
    if (!presentationViewer) return;
    if (presentationViewer.groupId !== selectedGroupId) return;
    if (findPresentationSlot(groupPresentation, presentationViewer.slotId)?.card) return;
    if (presentationViewer.focusRef) return;
    setPresentationViewer(null);
  }, [groupPresentation, presentationViewer, selectedGroupId, setPresentationViewer]);

  useEffect(() => {
    if (!presentationViewer) return;
    rememberPresentationViewerSlot(presentationViewer.groupId, presentationViewer.slotId);
  }, [presentationViewer, rememberPresentationViewerSlot]);

  useEffect(() => {
    if (presentationPin && presentationPin.groupId !== selectedGroupId) {
      setPresentationPin(null);
    }
  }, [presentationPin, selectedGroupId, setPresentationPin]);

  const presentationViewerSlotIds = useMemo(() => {
    const gid = String(selectedGroupId || "").trim();
    if (!gid) return [];
    const cachedSlots = (presentationViewerCacheByGroup[gid] || []).filter(
      (slotId) => !!findPresentationSlot(groupPresentation, slotId)?.card,
    );
    const activeSlotId =
      presentationViewer && presentationViewer.groupId === gid
        ? String(presentationViewer.slotId || "").trim()
        : "";
    if (activeSlotId && !cachedSlots.includes(activeSlotId)) {
      cachedSlots.push(activeSlotId);
    }
    return sortPresentationSlotIds(cachedSlots);
  }, [groupPresentation, presentationViewer, presentationViewerCacheByGroup, selectedGroupId]);

  const presentationReferenceEvents = useMemo(() => {
    const next = new Map<string, LedgerEvent>();
    for (const event of events || []) {
      if (!event?.id) continue;
      next.set(String(event.id), event);
    }
    for (const event of senderHistoryEvents || []) {
      if (!event?.id) continue;
      next.set(String(event.id), event);
    }
    if (chatWindow?.groupId === selectedGroupId) {
      for (const event of chatWindow.events || []) {
        if (!event?.id) continue;
        next.set(String(event.id), event);
      }
    }
    return Array.from(next.values());
  }, [chatWindow, events, selectedGroupId, senderHistoryEvents]);

  const presentationViewerSourceEvent = useMemo(() => {
    const focusEventId = String(presentationViewer?.focusEventId || "").trim();
    if (!focusEventId || presentationViewer?.groupId !== selectedGroupId) return null;
    return (
      presentationReferenceEvents.find((event) => String(event.id || "").trim() === focusEventId) ||
      null
    );
  }, [presentationReferenceEvents, presentationViewer, selectedGroupId]);

  const handlePresentationPublishUrl = useCallback(
    async (payload: { slotId: string; url: string; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationUrl(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationPublishFile = useCallback(
    async (payload: { slotId: string; file: File; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationUpload(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationPublishWorkspace = useCallback(
    async (payload: { slotId: string; path: string; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationWorkspace(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationClear = useCallback(
    async (slotId: string) => {
      const gid = String(selectedGroupId || "").trim();
      const normalizedSlotId = String(slotId || "").trim();
      if (!gid || !normalizedSlotId) return;
      const confirmed = window.confirm(
        t("chat:presentationClearConfirm", {
          index: Number(normalizedSlotId.replace("slot-", "") || 0) || normalizedSlotId,
          defaultValue: `Clear ${normalizedSlotId}?`,
        }),
      );
      if (!confirmed) return;
      setBusy("presentation-clear");
      try {
        const resp = await api.clearPresentationSlot(gid, normalizedSlotId);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationViewer(null);
        setPresentationPin(null);
        clearPresentationSlotAttention(gid, normalizedSlotId);
        forgetPresentationViewerSlot(gid, normalizedSlotId);
      } finally {
        setBusy("");
      }
    },
    [
      clearPresentationSlotAttention,
      forgetPresentationViewerSlot,
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationViewer,
      setPresentationPin,
      showError,
      t,
    ],
  );

  const handleQuotePresentationReference = useCallback(
    (payload: { slotId: string; ref?: PresentationMessageRef | null }) => {
      const gid = String(selectedGroupId || "").trim();
      const normalizedSlotId = String(payload.slotId || "").trim();
      if (!gid || !normalizedSlotId) return;
      const slot = findPresentationSlot(groupPresentation, normalizedSlotId);
      const ref = payload.ref || buildPresentationRefForSlot(slot);
      if (!ref) {
        showError(
          t("chat:presentationMissingCard", { defaultValue: "This presentation slot is empty." }),
        );
        return;
      }
      setQuotedPresentationRef(ref);
      setComposerDestGroupId(gid);
      setActiveTab("chat");
      setChatMobileSurface(gid, "messages");
      setGroupWorkView(gid, "messages");
      setPresentationViewer(null);
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [
      composerRef,
      groupPresentation,
      selectedGroupId,
      setActiveTab,
      setChatMobileSurface,
      setComposerDestGroupId,
      setGroupWorkView,
      setPresentationViewer,
      setQuotedPresentationRef,
      showError,
      t,
    ],
  );

  const handleOpenPresentationMessageContext = useCallback(
    async (eventId: string) => {
      const gid = String(selectedGroupId || "").trim();
      const eid = String(eventId || "").trim();
      if (!gid || !eid) return;
      if (
        !(await openChatWindow(gid, eid, { mode: "go" })) &&
        useGroupStore.getState().selectedGroupId === gid
      )
        showError(t("chat:notifications.messageUnavailable"));
    },
    [openChatWindow, selectedGroupId, showError, t],
  );

  const handleReplyToPresentationMessage = useCallback(
    async (event: LedgerEvent) => {
      const gid = String(selectedGroupId || "").trim();
      const eid = String(event.id || "").trim();
      if (!gid || !eid) return;
      const opening = handleOpenPresentationMessageContext(eid);
      onStartReply(event);
      await opening;
    },
    [handleOpenPresentationMessageContext, onStartReply, selectedGroupId],
  );

  return {
    presentationViewerSlotIds,
    presentationViewerSourceEvent,
    handlePresentationPublishUrl,
    handlePresentationPublishFile,
    handlePresentationPublishWorkspace,
    handlePresentationClear,
    handleQuotePresentationReference,
    handleOpenPresentationMessageContext,
    handleReplyToPresentationMessage,
  };
}
