import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import { useChetsStore } from "../../stores/useChetsStore";
import type { FurtherChet } from "../../services/api/chets";
import { parseChetUrlTarget, syncChetHistoryUrl } from "../chet/chetNavigation";
import { useChetSession } from "../chet/useChetSession";
import { usePublishVoiceCallTarget } from "./useVoiceCallTargetMarks";

const NO_CHETS: FurtherChet[] = [];

export type ChetOpenOptions = { history?: "push" | "replace" | "none" };

export function useCodexVoiceShell(
  enabled: boolean,
  options: {
    openMessage?: (groupId: string, eventId: string) => void;
    onSelectGroupFromHistory?: (groupId: string) => void;
    onOpenChetFromHistory?: () => void;
  } = {},
) {
  const [chetActive, setChetActive] = useState<boolean>(() => parseChetUrlTarget().active);
  const chetActiveRef = useRef(chetActive);
  chetActiveRef.current = chetActive;
  // Which Chet the workspace shows: one the user added, or the first (null).
  const [furtherId, setFurtherId] = useState<string | null>(() => parseChetUrlTarget().furtherId);
  const [callPanelOpenState, setCallPanelOpenState] = useState(false);
  const furtherChets = useChetsStore((state) => state.chets);
  const furtherChetsLoaded = useChetsStore((state) => state.loaded);
  const refreshChets = useChetsStore((state) => state.refresh);
  // The list is an administrator's; any other page would be refused each time.
  const isWebAdmin = useUIStore((state) => state.isWebAdmin);
  const listed = enabled && isWebAdmin === true;

  // One deleted elsewhere leaves nothing to show (wait for initial list load before dropping a deep link).
  const further = furtherChets.find((entry) => entry.id === furtherId) ?? null;
  const shownGone =
    Boolean(furtherId) &&
    ((isWebAdmin === false && enabled) || (listed && furtherChetsLoaded && !further));

  const chetPanelOpen = enabled && chetActive && (!furtherId || Boolean(further));
  const detailsOpen = chetPanelOpen && !further;
  const callPanelOpen = enabled && callPanelOpenState;
  const setChetStoreActive = useChetsStore((state) => state.setActive);
  useEffect(() => {
    setChetStoreActive(chetPanelOpen);
    return () => setChetStoreActive(false);
  }, [chetPanelOpen, setChetStoreActive]);

  useEffect(() => {
    if (!shownGone) return;
    chetActiveRef.current = false;
    setFurtherId(null);
    setChetActive(false);
    syncChetHistoryUrl(
      { active: false, groupId: useGroupStore.getState().selectedGroupId },
      "replace",
    );
  }, [shownGone]);

  const {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    attachedGroupContext,
    dismissGroupContext,
  } = useChetSession({ enabled, open: detailsOpen });
  const { call, owned: controllerOwned, phase } = controller;
  // The owning page reaches a media phase locally. The host's connected flag comes from
  // the status read on other pages; the target in both cases is the host's call target.
  const mediaConnected =
    controllerOwned && ["listening", "responding", "speaking", "analysing"].includes(phase);
  const confirmedTarget =
    enabled && (call?.connected || mediaConnected) ? (call?.target ?? null) : null;
  usePublishVoiceCallTarget(confirmedTarget);
  useEffect(() => {
    if (!enabled) {
      setCallPanelOpenState(false);
      // Keep the initial URL target until admin access is resolved so reload deep links are preserved.
      if (isWebAdmin !== null) {
        chetActiveRef.current = false;
        setChetActive(false);
      }
    }
  }, [enabled, isWebAdmin]);

  useEffect(() => {
    if (!listed) return undefined;
    void refreshChets();
    // Another browser may have added or removed one; read again when this page shows.
    const onVisible = () => {
      if (document.visibilityState === "visible") void refreshChets();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [listed, refreshChets]);

  const { onSelectGroupFromHistory, onOpenChetFromHistory } = options;
  // Keep Chet and Group workspaces synchronized with browser back/forward navigation.
  useEffect(() => {
    if (typeof window === "undefined") return undefined;
    const onPopState = () => {
      const target = parseChetUrlTarget(window.location.search);
      if (target.active) {
        onOpenChetFromHistory?.();
        useUIStore.getState().setPendingInboxOpen(false);
        chetActiveRef.current = true;
        setFurtherId(target.furtherId);
        setChetActive(true);
        setCallPanelOpenState(false);
      } else {
        chetActiveRef.current = false;
        setChetActive(false);
        setFurtherId(null);
        const params = new URLSearchParams(window.location.search);
        const gid = String(params.get("group") || "").trim();
        if (gid) onSelectGroupFromHistory?.(gid);
      }
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, [onOpenChetFromHistory, onSelectGroupFromHistory]);

  // A call's results open in the Group each message was recorded in, never in whichever Group
  // is shown, and only on the page that holds the call: another tab's call has no results here.
  // This page's last call keeps its results until the next start, as its call panel shows them.
  const openMessage = options.openMessage;
  const lastCallHere = !controller.isEngaged && controller.callLog.length > 0;
  const openCallMessage = useMemo(
    () => (openMessage && (controllerOwned || lastCallHere) ? openMessage : undefined),
    [controllerOwned, lastCallHere, openMessage],
  );

  const openChet = useCallback((id: string | null = null, opts: ChetOpenOptions = {}) => {
    const nextId = id ? String(id).trim() || null : null;
    chetActiveRef.current = true;
    setFurtherId(nextId);
    setChetActive(true);
    setCallPanelOpenState(false);
    useUIStore.getState().setPendingInboxOpen(false);
    const historyMode = opts.history ?? "push";
    if (historyMode !== "none") {
      syncChetHistoryUrl({ active: true, furtherId: nextId }, historyMode);
    }
  }, []);

  const openDetails = useCallback(
    (opts: ChetOpenOptions = {}) => {
      openChet(null, opts);
    },
    [openChet],
  );

  const closeDetails = useCallback((opts: ChetOpenOptions & { groupId?: string } = {}) => {
    const wasActive = chetActiveRef.current;
    chetActiveRef.current = false;
    setChetActive(false);
    setFurtherId(null);
    if (wasActive) {
      const historyMode = opts.history ?? "push";
      if (historyMode !== "none") {
        const gid = opts.groupId ?? useGroupStore.getState().selectedGroupId;
        syncChetHistoryUrl({ active: false, groupId: gid }, historyMode);
      }
    }
  }, []);

  const openCallPanel = useCallback(() => setCallPanelOpenState(true), []);
  const closeCallPanel = useCallback(() => setCallPanelOpenState(false), []);

  return {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    attachedGroupContext,
    dismissGroupContext,
    detailsOpen,
    /** The Chet workspace is open, whichever Chet it shows. */
    chetPanelOpen,
    /** This page may list, add and remove Chets. */
    canManageChets: listed,
    furtherChets: listed ? furtherChets : NO_CHETS,
    openFurtherId: chetPanelOpen ? (further?.id ?? null) : null,
    /** Opens one Chet by ID; without one, the first. */
    openChet,
    openDetails,
    closeDetails,
    callPanelOpen,
    openCallPanel,
    closeCallPanel,
    openSourceMessage: openMessage,
    openCallMessage,
  };
}
export type CodexVoiceShellState = ReturnType<typeof useCodexVoiceShell>;
