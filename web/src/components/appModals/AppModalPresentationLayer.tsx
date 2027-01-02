import { lazy, Suspense } from "react";
import type { GroupPresentation, LedgerEvent, PresentationMessageRef } from "../../types";
import type { PresentationPinState, PresentationViewerState } from "./types";
import { findPresentationSlot } from "../../utils/presentation";
import { ErrorBoundary } from "../ErrorBoundary";
import { PresentationPinModal } from "../presentation/PresentationPinModal";
import { LazyModalFallback } from "./LazyModalFallback";

const PresentationViewerModal = lazy(() =>
  import("../presentation/PresentationViewerModal").then((module) => ({
    default: module.PresentationViewerModal,
  })),
);

interface AppModalPresentationLayerProps {
  selectedGroupId: string;
  isDark: boolean;
  readOnly?: boolean;
  isSmallScreen: boolean;
  busy: string;
  groupPresentation: GroupPresentation | null;
  presentationPin: PresentationPinState | null;
  presentationViewer: PresentationViewerState | null;
  presentationViewerSlotIds: string[];
  presentationViewerSourceEvent: LedgerEvent | null;
  setPresentationPin: (pin: PresentationPinState | null) => void;
  setPresentationViewer: (viewer: PresentationViewerState | null) => void;
  onPublishUrl: (payload: {
    slotId: string;
    url: string;
    title: string;
    summary: string;
  }) => Promise<void>;
  onPublishWorkspace: (payload: {
    slotId: string;
    path: string;
    title: string;
    summary: string;
  }) => Promise<void>;
  onPublishFile: (payload: {
    slotId: string;
    file: File;
    title: string;
    summary: string;
  }) => Promise<void>;
  onQuoteInChat: (payload: { slotId: string; ref?: PresentationMessageRef | null }) => void;
  onOpenMessageContext: (eventId: string) => Promise<void>;
  onReplyToMessage: (event: LedgerEvent) => Promise<void>;
  onClearSlot: (slotId: string) => Promise<void>;
}

export function AppModalPresentationLayer({
  selectedGroupId,
  isDark,
  readOnly,
  isSmallScreen,
  busy,
  groupPresentation,
  presentationPin,
  presentationViewer,
  presentationViewerSlotIds,
  presentationViewerSourceEvent,
  setPresentationPin,
  setPresentationViewer,
  onPublishUrl,
  onPublishWorkspace,
  onPublishFile,
  onQuoteInChat,
  onOpenMessageContext,
  onReplyToMessage,
  onClearSlot,
}: AppModalPresentationLayerProps) {
  return (
    <>
      <PresentationPinModal
        key={
          presentationPin
            ? `${presentationPin.groupId}:${presentationPin.slotId}:${
                findPresentationSlot(groupPresentation, presentationPin?.slotId || "")?.card
                  ?.published_at || "empty"
              }:${presentationPin.workspacePath || ""}`
            : "presentation-pin-closed"
        }
        isOpen={!!presentationPin && presentationPin.groupId === selectedGroupId}
        groupId={selectedGroupId}
        isDark={isDark}
        slot={
          presentationPin?.groupId === selectedGroupId
            ? findPresentationSlot(groupPresentation, presentationPin?.slotId || "")
            : null
        }
        initialWorkspaceRelPath={presentationPin?.workspacePath || ""}
        busy={busy === "presentation-pin"}
        onClose={() => setPresentationPin(null)}
        onSubmitUrl={onPublishUrl}
        onSubmitWorkspace={onPublishWorkspace}
        onSubmitFile={onPublishFile}
      />

      {presentationViewerSlotIds.length > 0 ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            {presentationViewerSlotIds.map((slotId) => {
              const slot = findPresentationSlot(groupPresentation, slotId);
              const version = String(slot?.card?.published_at || "empty").trim() || "empty";
              return (
                <PresentationViewerModal
                  key={`${selectedGroupId}:${slotId}:${version}`}
                  isOpen={
                    !!presentationViewer &&
                    presentationViewer.surface !== "split" &&
                    presentationViewer.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                  }
                  isDark={isDark}
                  readOnly={readOnly}
                  groupId={selectedGroupId}
                  slotId={slotId}
                  presentation={groupPresentation}
                  reuseExistingSession={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId &&
                    presentationViewer.reuseExistingSession === true
                  }
                  focusRef={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewer.focusRef || null
                      : null
                  }
                  focusEventId={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewer.focusEventId || null
                      : null
                  }
                  sourceEvent={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewerSourceEvent
                      : null
                  }
                  onSelectSlot={(nextSlotId) =>
                    setPresentationViewer({
                      groupId: selectedGroupId,
                      slotId: nextSlotId,
                      surface: "modal",
                      reuseExistingSession: presentationViewer?.reuseExistingSession,
                    })
                  }
                  onPinSlot={(nextSlotId) => {
                    setPresentationViewer(null);
                    setPresentationPin({ groupId: selectedGroupId, slotId: nextSlotId });
                  }}
                  onQuoteInChat={onQuoteInChat}
                  onOpenMessageContext={(eventId) => void onOpenMessageContext(eventId)}
                  onReplyToMessage={(event) => void onReplyToMessage(event)}
                  onReplaceSlot={(nextSlotId) => {
                    const gid = String(selectedGroupId || "").trim();
                    if (!gid || !nextSlotId) return;
                    setPresentationViewer(null);
                    setPresentationPin({ groupId: gid, slotId: nextSlotId });
                  }}
                  onClearSlot={(nextSlotId) => void onClearSlot(nextSlotId)}
                  supportsSplit={!isSmallScreen}
                  onOpenSplit={() => {
                    const gid = String(selectedGroupId || "").trim();
                    if (!gid || !presentationViewer) return;
                    setPresentationViewer({ ...presentationViewer, surface: "split" });
                  }}
                  onClose={() => setPresentationViewer(null)}
                />
              );
            })}
          </Suspense>
        </ErrorBoundary>
      ) : null}
    </>
  );
}
