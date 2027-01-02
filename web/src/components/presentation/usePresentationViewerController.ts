import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useUIStore } from "../../stores";
import {
  fetchPresentationBrowserSurfaceSession,
  getGroupBlobUrl,
  uploadPresentationReferenceSnapshot,
} from "../../services/api";
import { copyTextToClipboard } from "../../utils/copy";
import {
  findPresentationSlot,
  shouldPreferPresentationLiveBrowser,
} from "../../utils/presentation";
import {
  canRestorePresentationRefInViewer,
  getPresentationRefViewerScrollTop,
  shouldAutoOpenInteractivePresentation,
} from "../../utils/presentationLocator";
import { buildPresentationRefForSlot } from "../../utils/presentationRefs";
import type { PresentationBrowserFrame } from "./PresentationBrowserSurfacePanel";
import type { PresentationWebPreviewMode } from "./PresentationWebPreviewPanel";
import { getPresentationReferenceHref } from "./presentationAssets";
import {
  dataUrlToFile,
  formatPresentationTimestamp,
  type PresentationPreviewModeOptions,
  type PresentationSnapshotMobileTab,
  type PresentationSnapshotViewMode,
  type PresentationViewerProps,
} from "./presentationViewerHelpers";
import { usePresentationAsset } from "./usePresentationAsset";

type ControllerInput = Pick<
  PresentationViewerProps,
  | "variant"
  | "isOpen"
  | "visible"
  | "readOnly"
  | "groupId"
  | "slotId"
  | "presentation"
  | "sourceEvent"
  | "focusRef"
  | "focusEventId"
  | "onQuoteInChat"
  | "onClearSlot"
>;

export function usePresentationViewerController({
  variant,
  isOpen = true,
  visible = true,
  readOnly,
  groupId,
  slotId,
  presentation,
  sourceEvent,
  focusRef,
  focusEventId,
  onQuoteInChat,
  onClearSlot,
}: ControllerInput) {
  const { t, i18n } = useTranslation("chat");
  const showError = useUIStore((state) => state.showError);

  const [refreshTick, setRefreshTick] = useState(0);
  const [isExpanded, setIsExpanded] = useState(false);
  const [copiedReference, setCopiedReference] = useState(false);
  const [quotePending, setQuotePending] = useState(false);
  const [clearingSlotId, setClearingSlotId] = useState("");
  const [browserFrameForQuote, setBrowserFrameForQuote] = useState<PresentationBrowserFrame | null>(
    null,
  );
  const [snapshotViewMode, setSnapshotViewMode] = useState<PresentationSnapshotViewMode>("hidden");
  const [snapshotMobileTab, setSnapshotMobileTab] = useState<PresentationSnapshotMobileTab>("live");
  const [snapshotLightboxOpen, setSnapshotLightboxOpen] = useState(false);
  const copyResetTimerRef = useRef<number | null>(null);
  const evidenceScrollRef = useRef<HTMLDivElement | null>(null);

  const slot = useMemo(() => findPresentationSlot(presentation, slotId), [presentation, slotId]);
  const card = slot?.card || null;
  const isWorkspaceLinked =
    !!card &&
    card.content.mode === "workspace_link" &&
    !!String(card.content.workspace_rel_path || "").trim();
  const cacheBust = isWorkspaceLinked
    ? `${card?.published_at || "linked"}:${refreshTick}`
    : undefined;
  const href = useMemo(
    () => getPresentationReferenceHref(groupId, slot, cacheBust),
    [cacheBust, groupId, slot],
  );
  const publishedAt = formatPresentationTimestamp(card?.published_at, i18n.language);
  const useSandboxedPreview =
    !!card && card.card_type === "web_preview" && !String(card.content.url || "").trim();
  const cardType = String(card?.card_type || "").trim();
  const cardMode = String(card?.content.mode || "inline").trim();
  const resourceKey = JSON.stringify([
    groupId,
    slotId,
    card?.published_at,
    cardType,
    cardMode,
    card?.content.workspace_rel_path,
    card?.content.url,
  ]);
  const fetchedImage = isWorkspaceLinked && cardType === "image" && !card?.content.url;
  const linkedAsset = usePresentationAsset(
    href,
    resourceKey,
    !isOpen
      ? null
      : fetchedImage
        ? "image"
        : cardType === "markdown" && cardMode !== "inline"
          ? "markdown"
          : null,
  );
  const markdownReady =
    cardType !== "markdown" || cardMode === "inline" || linkedAsset.content !== null;
  const allowLiveBrowser =
    !!card &&
    card.card_type === "web_preview" &&
    !!String(card.content.url || "").trim() &&
    !readOnly;
  const preferredWebPreviewMode: PresentationWebPreviewMode =
    allowLiveBrowser && shouldPreferPresentationLiveBrowser(href) ? "interactive" : "embedded";
  const [webPreviewMode, setWebPreviewMode] =
    useState<PresentationWebPreviewMode>(preferredWebPreviewMode);
  const showWebPreviewModeToggle = !!card && card.card_type === "web_preview" && allowLiveBrowser;
  const canRefresh = !!card && (isWorkspaceLinked || card.card_type === "web_preview");
  const copyReferenceValue = String(
    card?.content.url || card?.content.workspace_rel_path || href || "",
  ).trim();
  const sourceEventId = String(sourceEvent?.id || focusEventId || "").trim();

  const canReuseFocusedReference = useMemo(() => {
    if (!focusRef) return false;
    if (String(focusRef.slot_id || "").trim() !== String(slotId || "").trim()) return false;
    if (!slot?.card) return true;
    const focusedCardType = String(focusRef.card_type || "").trim();
    const currentCardType = String(slot.card.card_type || "").trim();
    if (focusedCardType && currentCardType && focusedCardType !== currentCardType) {
      return false;
    }
    const focusedHref = String(focusRef.href || "").trim();
    if (focusedHref && href && focusedHref !== href) {
      return false;
    }
    return true;
  }, [focusRef, href, slot, slotId]);

  const currentRef = useMemo(() => {
    if (focusRef && canReuseFocusedReference) {
      return focusRef;
    }
    return buildPresentationRefForSlot(slot, { href });
  }, [canReuseFocusedReference, focusRef, href, slot]);

  const quotedSnapshot = focusRef?.snapshot || currentRef?.snapshot;
  const currentSnapshotUrl = useMemo(
    () => getGroupBlobUrl(groupId, String(quotedSnapshot?.path || "").trim()),
    [groupId, quotedSnapshot?.path],
  );
  const prefersInnerViewportScroll =
    cardType === "web_preview" || cardType === "pdf" || cardType === "image";
  const useOuterEvidenceScroll = !prefersInnerViewportScroll;
  const canRestoreRefInViewer = useMemo(
    () => canRestorePresentationRefInViewer(cardType),
    [cardType],
  );
  const targetViewerScrollTop = useMemo(
    () => getPresentationRefViewerScrollTop(currentRef),
    [currentRef],
  );
  const quoteStillMatchesLive = !!card && (!focusRef || canReuseFocusedReference);
  const canCompareSnapshot = !!currentSnapshotUrl && quoteStillMatchesLive;
  const quoteContextChanged = !!focusRef && !quoteStillMatchesLive;
  const showSnapshotCompare = snapshotViewMode === "compare" && canCompareSnapshot;
  const showSnapshotOverlay = snapshotViewMode === "snapshot" && !!currentSnapshotUrl;
  const snapshotTimestamp = formatPresentationTimestamp(quotedSnapshot?.captured_at, i18n.language);
  const snapshotToggleLabel =
    snapshotViewMode === "hidden"
      ? canCompareSnapshot
        ? t("presentationCompareSnapshotAction", { defaultValue: "Compare with snapshot" })
        : t("presentationOpenQuotedSnapshotAction", { defaultValue: "Open quoted snapshot" })
      : t("presentationHideSnapshotAction", { defaultValue: "Hide snapshot" });
  const canQuote = !readOnly && !!card && !!onQuoteInChat;

  const previewModeLabel = t("presentationPreviewModeLabel", { defaultValue: "Web preview mode" });
  const previewModeOptions: PresentationPreviewModeOptions = {
    embedded: {
      label: t("presentationEmbeddedModeLabel", { defaultValue: "Standard" }),
      help: t("presentationEmbeddedModeHelp", {
        defaultValue:
          "Standard mode is lightweight. If links jump out or the page cannot load, switch to enhanced mode.",
      }),
    },
    interactive: {
      label: t("presentationInteractiveModeLabel", { defaultValue: "Enhanced" }),
      help: t("presentationInteractiveModeHelp", {
        defaultValue:
          "Enhanced mode works better for local or private pages and tries to keep navigation inside CCCC.",
      }),
    },
  };

  useEffect(() => {
    setWebPreviewMode(preferredWebPreviewMode);
  }, [preferredWebPreviewMode, slotId, card?.published_at]);

  useEffect(() => {
    let cancelled = false;
    if (!allowLiveBrowser) return undefined;

    const run = async () => {
      const existing = await fetchPresentationBrowserSurfaceSession(groupId, slotId);
      if (cancelled || !existing.ok) return;
      if (
        shouldAutoOpenInteractivePresentation(allowLiveBrowser, existing.result.browser_surface)
      ) {
        setWebPreviewMode("interactive");
      }
    };

    void run();
    return () => {
      cancelled = true;
    };
  }, [allowLiveBrowser, groupId, slotId, card?.published_at]);

  useEffect(() => {
    if (!isOpen || !visible || !isWorkspaceLinked) return;
    // Documents own their reading/navigation state. Reload them only on an
    // explicit refresh or publication, rather than replacing the iframe every tick.
    if (cardType !== "image" && cardType !== "markdown") return;
    const timer = window.setInterval(() => {
      if (!linkedAsset.refreshing.current) setRefreshTick((value) => value + 1);
    }, 5000);
    return () => window.clearInterval(timer);
  }, [
    isOpen,
    visible,
    isWorkspaceLinked,
    groupId,
    slotId,
    cardType,
    card?.published_at,
    linkedAsset.refreshing,
  ]);

  useEffect(() => {
    return () => {
      if (copyResetTimerRef.current !== null) {
        window.clearTimeout(copyResetTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (variant !== "modal") {
      setIsExpanded(false);
    }
  }, [variant]);

  useEffect(() => {
    if (!isOpen) {
      setSnapshotViewMode("hidden");
      setSnapshotMobileTab("live");
      setSnapshotLightboxOpen(false);
      return;
    }
    if (!currentSnapshotUrl) {
      setSnapshotViewMode("hidden");
      setSnapshotMobileTab("live");
      setSnapshotLightboxOpen(false);
      return;
    }
    setSnapshotViewMode("hidden");
    setSnapshotMobileTab("live");
    setSnapshotLightboxOpen(false);
  }, [currentSnapshotUrl, focusEventId, isOpen, slotId]);

  useEffect(() => {
    if (snapshotViewMode === "compare" && !canCompareSnapshot) {
      setSnapshotViewMode(currentSnapshotUrl ? "snapshot" : "hidden");
    }
  }, [canCompareSnapshot, currentSnapshotUrl, snapshotViewMode]);

  useEffect(() => {
    if (!isOpen || !canRestoreRefInViewer || targetViewerScrollTop == null || !markdownReady)
      return;

    let timeoutId: number | null = null;
    let rafIdOne: number | null = null;
    let rafIdTwo: number | null = null;

    const applyScrollRestore = () => {
      const el = evidenceScrollRef.current;
      if (!el) return;
      el.scrollTop = targetViewerScrollTop;
    };

    timeoutId = window.setTimeout(() => {
      applyScrollRestore();
      rafIdOne = window.requestAnimationFrame(() => {
        applyScrollRestore();
        rafIdTwo = window.requestAnimationFrame(() => {
          applyScrollRestore();
        });
      });
    }, 0);

    return () => {
      if (timeoutId !== null) {
        window.clearTimeout(timeoutId);
      }
      if (rafIdOne !== null) {
        window.cancelAnimationFrame(rafIdOne);
      }
      if (rafIdTwo !== null) {
        window.cancelAnimationFrame(rafIdTwo);
      }
    };
  }, [canRestoreRefInViewer, isOpen, markdownReady, slotId, targetViewerScrollTop]);

  const handleRefresh = () => {
    setRefreshTick((value) => value + 1);
  };

  const handleToggleExpanded = () => {
    setIsExpanded((value) => !value);
  };

  const handleClearSlot = async () => {
    if (!slot || !onClearSlot || clearingSlotId) return;
    setClearingSlotId(slot.slot_id);
    try {
      await onClearSlot(slot.slot_id);
    } catch (error) {
      showError(error instanceof Error ? error.message : String(error));
    } finally {
      setClearingSlotId("");
    }
  };

  const handleCopyReference = async () => {
    if (!copyReferenceValue) return;
    const ok = await copyTextToClipboard(copyReferenceValue);
    if (!ok) {
      showError(t("common:copyFailed", { defaultValue: "Copy failed" }));
      return;
    }
    setCopiedReference(true);
    if (copyResetTimerRef.current !== null) {
      window.clearTimeout(copyResetTimerRef.current);
    }
    copyResetTimerRef.current = window.setTimeout(() => {
      copyResetTimerRef.current = null;
      setCopiedReference(false);
    }, 1600);
  };

  const handleQuoteInChat = async () => {
    if (!slot?.card || !onQuoteInChat || quotePending) return;
    const activeCard = slot.card;
    const viewerScrollTop = evidenceScrollRef.current?.scrollTop || 0;
    const nextLocator: Record<string, unknown> = {};
    if (viewerScrollTop > 0) {
      nextLocator.viewer_scroll_top = viewerScrollTop;
    }
    if (activeCard.card_type === "web_preview") {
      const browserUrl = String(browserFrameForQuote?.url || href || "").trim();
      if (browserUrl) nextLocator.url = browserUrl;
      const capturedAt = String(browserFrameForQuote?.capturedAt || "").trim();
      if (capturedAt) nextLocator.captured_at = capturedAt;
    }

    let snapshot = undefined;
    if (activeCard.card_type === "web_preview" && browserFrameForQuote?.dataUrl) {
      setQuotePending(true);
      try {
        const extension = browserFrameForQuote.dataUrl.includes("image/png") ? "png" : "jpg";
        const file = await dataUrlToFile(
          browserFrameForQuote.dataUrl,
          `presentation-ref-${String(slot.slot_id || "slot").trim()}.${extension}`,
        );
        if (file) {
          const upload = await uploadPresentationReferenceSnapshot(groupId, {
            slotId: slot.slot_id,
            file,
            source: "browser_surface",
            capturedAt: browserFrameForQuote.capturedAt,
            width: browserFrameForQuote.width,
            height: browserFrameForQuote.height,
          });
          if (upload.ok) {
            snapshot = upload.result.snapshot;
          }
        }
      } finally {
        setQuotePending(false);
      }
    }

    const ref = buildPresentationRefForSlot(slot, {
      href,
      status: "open",
      locator: Object.keys(nextLocator).length > 0 ? nextLocator : undefined,
      snapshot,
    });
    if (!ref) return;
    onQuoteInChat({ slotId: slot.slot_id, ref });
  };

  const handleToggleSnapshotView = () => {
    if (!currentSnapshotUrl) return;
    if (snapshotViewMode !== "hidden") {
      setSnapshotViewMode("hidden");
      setSnapshotMobileTab("live");
      return;
    }
    if (canCompareSnapshot) {
      setIsExpanded(true);
    }
    setSnapshotViewMode(canCompareSnapshot ? "compare" : "snapshot");
    setSnapshotMobileTab("live");
  };

  return {
    slot,
    card,
    isWorkspaceLinked,
    href,
    publishedAt,
    useSandboxedPreview,
    cardMode,
    resourceKey,
    fetchedImage,
    linkedAsset,
    allowLiveBrowser,
    webPreviewMode,
    setWebPreviewMode,
    showWebPreviewModeToggle,
    previewModeLabel,
    previewModeOptions,
    canRefresh,
    refreshTick,
    copyReferenceValue,
    copiedReference,
    sourceEventId,
    isExpanded,
    quotePending,
    clearingSlotId,
    canQuote,
    currentSnapshotUrl,
    useOuterEvidenceScroll,
    quoteContextChanged,
    showSnapshotCompare,
    showSnapshotOverlay,
    snapshotViewMode,
    setSnapshotViewMode,
    snapshotMobileTab,
    setSnapshotMobileTab,
    snapshotLightboxOpen,
    setSnapshotLightboxOpen,
    snapshotTimestamp,
    snapshotToggleLabel,
    evidenceScrollRef,
    setBrowserFrameForQuote,
    handleRefresh,
    handleToggleExpanded,
    handleClearSlot,
    handleCopyReference,
    handleQuoteInChat,
    handleToggleSnapshotView,
  };
}
