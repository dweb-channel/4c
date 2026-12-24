import { useEffect, useMemo, useState } from "react";
import { useUIStore } from "../../stores";
import { useChetsStore } from "../../stores/useChetsStore";
import type { FurtherChet } from "../../services/api/chets";
import { useChetSession } from "../chet/useChetSession";
import { usePublishVoiceCallTarget } from "./useVoiceCallTargetMarks";

const NO_CHETS: FurtherChet[] = [];

export function useCodexVoiceShell(
  enabled: boolean,
  options: { openMessage?: (groupId: string, eventId: string) => void } = {},
) {
  const [openPanel, setOpenPanel] = useState<"chet" | "call" | null>(null);
  // Which Chet the panel shows: one the user added, or the first.
  const [furtherId, setFurtherId] = useState<string | null>(null);
  const furtherChets = useChetsStore((state) => state.chets);
  const refreshChets = useChetsStore((state) => state.refresh);
  // One deleted elsewhere leaves nothing to show.
  const further = furtherChets.find((entry) => entry.id === furtherId) ?? null;
  const chetPanelOpen = enabled && openPanel === "chet" && (!furtherId || Boolean(further));
  const detailsOpen = chetPanelOpen && !further;
  const shownGone = Boolean(furtherId) && !further;
  useEffect(() => {
    if (!shownGone) return;
    setFurtherId(null);
    setOpenPanel((current) => (current === "chet" ? null : current));
  }, [shownGone]);
  const callPanelOpen = enabled && openPanel === "call";
  const { controller, analystSettings, setAnalystSettingsActive, chet } = useChetSession({
    enabled,
    open: detailsOpen,
  });
  const { call, owned: controllerOwned, phase } = controller;
  // The owning page reaches a media phase locally. The host's connected flag comes from
  // the status read on other pages; the target in both cases is the host's call target.
  const mediaConnected =
    controllerOwned && ["listening", "responding", "speaking", "analysing"].includes(phase);
  const confirmedTarget =
    enabled && (call?.connected || mediaConnected) ? (call?.target ?? null) : null;
  usePublishVoiceCallTarget(confirmedTarget);
  useEffect(() => {
    if (!enabled) setOpenPanel(null);
  }, [enabled]);
  // The list is an administrator's; any other page would be refused each time.
  const isWebAdmin = useUIStore((state) => state.isWebAdmin);
  const listed = enabled && isWebAdmin === true;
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
  // A call's results open in the Group each message was recorded in, never in whichever Group
  // is shown, and only on the page that holds the call: another tab's call has no results here.
  // This page's last call keeps its results until the next start, as its call panel shows them.
  const openMessage = options.openMessage;
  const lastCallHere = !controller.isEngaged && controller.callLog.length > 0;
  const openCallMessage = useMemo(
    () => (openMessage && (controllerOwned || lastCallHere) ? openMessage : undefined),
    [controllerOwned, lastCallHere, openMessage],
  );
  return {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    detailsOpen,
    /** The Chet panel is open, whichever Chet it shows. */
    chetPanelOpen,
    /** This page may list, add and remove Chets. */
    canManageChets: listed,
    furtherChets: listed ? furtherChets : NO_CHETS,
    openFurtherId: chetPanelOpen ? (further?.id ?? null) : null,
    /** Opens one Chet by ID; without one, the first. */
    openChet: (id: string | null = null) => {
      setFurtherId(id);
      setOpenPanel("chet");
    },
    openDetails: () => {
      setFurtherId(null);
      setOpenPanel("chet");
    },
    closeDetails: () => setOpenPanel((current) => (current === "chet" ? null : current)),
    callPanelOpen,
    openCallPanel: () => setOpenPanel("call"),
    closeCallPanel: () => setOpenPanel((current) => (current === "call" ? null : current)),
    openSourceMessage: openMessage,
    openCallMessage,
  };
}
export type CodexVoiceShellState = ReturnType<typeof useCodexVoiceShell>;
