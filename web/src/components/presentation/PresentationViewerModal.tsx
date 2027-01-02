import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useChatObscuringView } from "../../hooks/useChatObscuringView";
import { useMediaQuery } from "../../hooks/useMediaQuery";
import { focusFirst, useModalA11y } from "../../hooks/useModalA11y";
import { classNames } from "../../utils/classNames";
import { ModalFrame } from "../modals/ModalFrame";
import { UnderlineTabs } from "../ui/underline-tabs";
import { PresentationSlotNavigation } from "./PresentationSlotNavigation";
import {
  PresentationModalDetailsRow,
  PresentationModalHeaderActions,
  PresentationSplitHeader,
  PresentationSplitToolbar,
} from "./PresentationViewerChrome";
import { PresentationViewerEvidence } from "./PresentationViewerEvidence";
import {
  PresentationQuoteActionKey,
  PresentationSnapshotActionKey,
  PresentationSnapshotLightbox,
  PresentationSnapshotPanel,
} from "./PresentationViewerSnapshot";
import { PresentationViewerTitle } from "./PresentationViewerTitle";
import {
  getPresentationCardTypeLabel,
  SHORT_VIEWPORT_QUERY,
  type PresentationSnapshotMobileTab,
  type PresentationViewerModalProps,
  type PresentationViewerProps,
  type PresentationViewerSplitPanelProps,
} from "./presentationViewerHelpers";
import { usePresentationViewerController } from "./usePresentationViewerController";

function PresentationViewer({
  variant,
  embedded = false,
  isOpen = true,
  visible = true,
  reuseExistingSession = false,
  supportsSplit = false,
  onOpenSplit,
  onOpenWindow,
  isDark,
  readOnly,
  groupId,
  slotId,
  presentation,
  sourceEvent,
  focusRef,
  focusEventId,
  onQuoteInChat,
  onOpenMessageContext,
  onReplyToMessage,
  onReplaceSlot,
  onClearSlot,
  onSelectSlot,
  onPinSlot,
  onCollapse,
  onClose,
}: PresentationViewerProps) {
  const { t } = useTranslation("chat");
  const isModal = variant === "modal";
  useChatObscuringView(isModal && isOpen && visible);
  const slotButtonRef = useRef<HTMLButtonElement>(null);
  const hasSlotNavigation = !!onSelectSlot;
  // A short screen, such as a phone turned sideways, folds the slots, the card's details and
  // its keys behind one key, so the card keeps the height and nothing covers it.
  const compact = useMediaQuery(SHORT_VIEWPORT_QUERY);
  const [chromeOpen, setChromeOpen] = useState(false);
  const showChrome = embedded || !compact || chromeOpen;
  const chromeId = useId();
  // Each window names its own title: switching slots keeps the previous window mounted.
  const titleId = useId();
  const snapshotTabsId = useId();
  const chromeToggleRef = useRef<HTMLButtonElement | null>(null);
  // The current slot takes focus on opening; while the slots are folded, the key that
  // unfolds them does. An empty slot opened from an old quote cannot take focus, so the
  // viewer's first key does.
  const initialFocusRef = useMemo(
    () => ({
      get current(): HTMLElement | null {
        const slot = slotButtonRef.current;
        return slot && !slot.disabled ? slot : chromeToggleRef.current;
      },
    }),
    [],
  );
  const { modalRef } = useModalA11y(isModal && isOpen && visible, onClose, {
    initialFocusRef: hasSlotNavigation ? initialFocusRef : undefined,
  });
  // The side panel takes focus as the window does, on the same key.
  const splitRef = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (isModal || embedded || !isOpen || !visible || !hasSlotNavigation) return;
    const target = initialFocusRef.current;
    if (target) target.focus();
    else if (splitRef.current) focusFirst(splitRef.current);
  }, [isModal, embedded, isOpen, visible, hasSlotNavigation, groupId, slotId, initialFocusRef]);
  // Each short screen, and each opening, starts folded: a closed window stays mounted while
  // its Group is open. A key that disappears while focused, because the slots fold or the
  // screen grows taller and the unfold key goes, hands focus to the key that replaces it.
  useEffect(() => setChromeOpen(false), [compact, isOpen]);
  const chromeHadFocusRef = useRef(false);
  // The viewer the unfold key sat in, when it held focus as it went.
  const toggleFocusViewerRef = useRef<HTMLElement | null>(null);
  const trackChromeFocus = useCallback((node: HTMLDivElement | null) => {
    if (!node) return undefined;
    return () => {
      chromeHadFocusRef.current = node.contains(document.activeElement);
    };
  }, []);
  const attachChromeToggle = useCallback((node: HTMLButtonElement | null) => {
    chromeToggleRef.current = node;
    if (!node) return undefined;
    return () => {
      toggleFocusViewerRef.current =
        document.activeElement === node
          ? node.closest<HTMLElement>('[role="dialog"], section')
          : null;
      chromeToggleRef.current = null;
    };
  }, []);
  useLayoutEffect(() => {
    if (!isOpen || !visible) return;
    if (!showChrome && chromeHadFocusRef.current) chromeToggleRef.current?.focus();
    const viewer = toggleFocusViewerRef.current;
    if (!compact && viewer) {
      // An empty slot opened from an old quote cannot take focus; the viewer's first key
      // on screen can.
      const slot = slotButtonRef.current;
      if (slot && !slot.disabled) slot.focus();
      else focusFirst(viewer);
    }
    chromeHadFocusRef.current = false;
    toggleFocusViewerRef.current = null;
  }, [isOpen, visible, showChrome, compact]);

  const controller = usePresentationViewerController({
    variant,
    isOpen,
    visible,
    readOnly,
    groupId,
    slotId,
    presentation,
    sourceEvent,
    focusRef,
    focusEventId,
    onQuoteInChat,
    onClearSlot,
  });

  const { modalRef: snapshotModalRef } = useModalA11y(
    isOpen && visible && controller.snapshotLightboxOpen && !!controller.currentSnapshotUrl,
    () => controller.setSnapshotLightboxOpen(false),
  );

  // On a short screen the window takes the whole screen: the negative margin takes back the
  // 1rem the frame pads it with from 640px wide, and the safe areas keep it clear of a notch.
  const viewerPanelClassName = compact
    ? "h-[100dvh] w-screen max-w-none sm:-m-4 pr-[env(safe-area-inset-right,0px)] pb-[env(safe-area-inset-bottom,0px)] pl-[env(safe-area-inset-left,0px)]"
    : controller.isExpanded
      ? "h-screen w-screen max-w-none sm:h-[96vh] sm:w-[96vw] sm:max-w-[96vw]"
      : "h-screen w-screen max-w-none sm:h-[88vh] sm:w-[min(1280px,96vw)]";
  const chromeLabel = t("presentationSlotsAndDetailsAction", { defaultValue: "Slots and details" });
  const handleToggleChrome = () => setChromeOpen((value) => !value);
  const handleQuoteClick = () => {
    void controller.handleQuoteInChat();
  };
  const handleCopyClick = () => {
    void controller.handleCopyReference();
  };
  const handleClearClick = onClearSlot
    ? () => {
        void controller.handleClearSlot();
      }
    : undefined;

  const snapshotPanel = controller.currentSnapshotUrl ? (
    <PresentationSnapshotPanel
      isDark={isDark}
      currentSnapshotUrl={controller.currentSnapshotUrl}
      snapshotTimestamp={controller.snapshotTimestamp}
      quoteContextChanged={controller.quoteContextChanged}
      onOpenLightbox={() => controller.setSnapshotLightboxOpen(true)}
    />
  ) : null;

  const viewerBody = (
    <div className="flex min-h-0 flex-1 flex-col">
      {isModal && !showChrome && controller.linkedAsset.stale ? (
        <p
          role="status"
          data-status-tone="warning"
          className="shrink-0 truncate border-b border-[var(--glass-border-subtle)] px-3 py-1 text-xs"
          title={`${t("presentationRefreshFailed")} (${controller.linkedAsset.error})`}
        >
          {t("presentationRefreshFailed")}
        </p>
      ) : null}
      <div
        className={classNames(
          "relative min-h-0 flex-1 overflow-hidden",
          variant === "split" ? "px-2 py-2" : "px-4 py-3 max-sm:px-3",
        )}
      >
        {controller.showSnapshotCompare ? (
          <UnderlineTabs
            className="mb-3 lg:hidden"
            ariaLabel={t("presentationSnapshotTabLabel", { defaultValue: "Snapshot" })}
            idBase={snapshotTabsId}
            tabs={[
              {
                id: "live",
                label: t("presentationCurrentLiveViewLabel", { defaultValue: "Current view" }),
              },
              {
                id: "snapshot",
                label: t("presentationSnapshotTabLabel", { defaultValue: "Snapshot" }),
              },
            ]}
            activeId={controller.snapshotMobileTab}
            onChange={(tab) =>
              controller.setSnapshotMobileTab(tab as PresentationSnapshotMobileTab)
            }
          />
        ) : null}
        <div
          className={classNames(
            "h-full min-h-0",
            controller.showSnapshotCompare
              ? "grid gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(320px,0.72fr)]"
              : "",
          )}
        >
          <div
            ref={controller.evidenceScrollRef}
            id={controller.showSnapshotCompare ? `${snapshotTabsId}-panel-live` : undefined}
            className={classNames(
              "h-full min-h-0",
              controller.useOuterEvidenceScroll ? "overflow-auto" : "overflow-hidden",
              !controller.useOuterEvidenceScroll && controller.card ? "flex flex-col" : "",
              controller.useOuterEvidenceScroll && controller.canQuote
                ? isModal
                  ? "sm:pb-20"
                  : "pb-20"
                : "",
              controller.showSnapshotCompare && controller.snapshotMobileTab !== "live"
                ? "hidden lg:block"
                : "",
            )}
          >
            <PresentationViewerEvidence
              groupId={groupId}
              slot={controller.slot}
              isDark={isDark}
              isModal={isModal}
              isOpen={isOpen}
              visible={visible}
              reuseExistingSession={reuseExistingSession}
              href={controller.href}
              resourceKey={controller.resourceKey}
              cardMode={controller.cardMode}
              fetchedImage={controller.fetchedImage}
              linkedAsset={controller.linkedAsset}
              useSandboxedPreview={controller.useSandboxedPreview}
              allowLiveBrowser={controller.allowLiveBrowser}
              webPreviewMode={controller.webPreviewMode}
              refreshTick={controller.refreshTick}
              onInteractiveFrameUpdate={controller.setBrowserFrameForQuote}
            />
          </div>
          {controller.showSnapshotCompare ? (
            <div
              id={`${snapshotTabsId}-panel-snapshot`}
              className={classNames(
                "min-h-0",
                controller.snapshotMobileTab !== "snapshot" ? "hidden lg:block" : "",
              )}
            >
              {snapshotPanel}
            </div>
          ) : null}
        </div>
        {controller.showSnapshotOverlay && snapshotPanel ? (
          <div
            data-presentation-scrim
            className="absolute inset-0 z-20 flex items-center justify-center bg-black/20 p-4 backdrop-blur-[2px]"
          >
            <button
              type="button"
              className="absolute inset-0"
              onClick={() => controller.setSnapshotViewMode("hidden")}
              aria-label={t("presentationCloseSnapshotAction", { defaultValue: "Close snapshot" })}
            />
            <div className="relative z-10 h-full min-h-0 w-full max-w-5xl">{snapshotPanel}</div>
          </div>
        ) : null}
        {controller.snapshotLightboxOpen && controller.currentSnapshotUrl ? (
          <PresentationSnapshotLightbox
            isDark={isDark}
            currentSnapshotUrl={controller.currentSnapshotUrl}
            snapshotTimestamp={controller.snapshotTimestamp}
            quoteContextChanged={controller.quoteContextChanged}
            modalRef={snapshotModalRef}
            onClose={() => controller.setSnapshotLightboxOpen(false)}
          />
        ) : null}
        {(controller.canQuote || !!controller.currentSnapshotUrl) && !compact ? (
          <div
            className={classNames(
              "pointer-events-none absolute bottom-[max(1rem,env(safe-area-inset-bottom))] right-5 z-10 flex items-center gap-2",
              isModal ? "max-sm:hidden" : "",
            )}
          >
            <PresentationSnapshotActionKey
              inDetails={false}
              isDark={isDark}
              currentSnapshotUrl={controller.currentSnapshotUrl}
              snapshotViewMode={controller.snapshotViewMode}
              snapshotToggleLabel={controller.snapshotToggleLabel}
              onToggle={controller.handleToggleSnapshotView}
            />
            {controller.canQuote ? (
              <PresentationQuoteActionKey
                inDetails={false}
                hasSnapshot={!!controller.currentSnapshotUrl}
                quotePending={controller.quotePending}
                onQuote={handleQuoteClick}
              />
            ) : null}
          </div>
        ) : null}
      </div>
    </div>
  );

  const slotNavigation = onSelectSlot ? (
    <PresentationSlotNavigation
      presentation={presentation}
      activeSlotId={slotId}
      selectedButtonRef={slotButtonRef}
      readOnly={readOnly}
      onSelectSlot={onSelectSlot}
      onPinSlot={onPinSlot}
    />
  ) : null;

  if (variant === "split") {
    return (
      <section
        ref={splitRef}
        className={classNames(
          "flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-hidden",
          "bg-[var(--color-bg-primary)]",
        )}
        aria-label={t("presentationTitle", { defaultValue: "Presentation" })}
      >
        {!embedded ? (
          <PresentationSplitHeader
            card={controller.card}
            linkedAssetStale={controller.linkedAsset.stale}
            compact={compact}
            hasSlotNavigation={hasSlotNavigation}
            chromeLabel={chromeLabel}
            chromeOpen={chromeOpen}
            chromeId={chromeId}
            attachChromeToggle={attachChromeToggle}
            onToggleChrome={handleToggleChrome}
            onCollapse={onCollapse}
            onOpenWindow={onOpenWindow}
            onClose={onClose}
          />
        ) : null}
        {controller.linkedAsset.stale && (
          <span role="status" className="sr-only">
            {t("presentationRefreshFailed")}
          </span>
        )}
        <div id={chromeId} hidden={!showChrome} className="shrink-0">
          {showChrome ? (
            <div ref={trackChromeFocus}>
              {slotNavigation}
              <PresentationSplitToolbar
                isDark={isDark}
                compact={compact}
                embedded={embedded}
                readOnly={readOnly}
                slot={controller.slot}
                showWebPreviewModeToggle={controller.showWebPreviewModeToggle}
                webPreviewMode={controller.webPreviewMode}
                previewModeLabel={controller.previewModeLabel}
                previewModeOptions={controller.previewModeOptions}
                onChangeWebPreviewMode={controller.setWebPreviewMode}
                canQuote={controller.canQuote}
                quotePending={controller.quotePending}
                onQuoteInChat={handleQuoteClick}
                currentSnapshotUrl={controller.currentSnapshotUrl}
                snapshotViewMode={controller.snapshotViewMode}
                snapshotToggleLabel={controller.snapshotToggleLabel}
                onToggleSnapshotView={controller.handleToggleSnapshotView}
                sourceEventId={controller.sourceEventId}
                onOpenMessageContext={onOpenMessageContext}
                onOpenWindow={onOpenWindow}
                canRefresh={controller.canRefresh}
                onRefresh={controller.handleRefresh}
                copyReferenceValue={controller.copyReferenceValue}
                copiedReference={controller.copiedReference}
                onCopyReference={handleCopyClick}
                onReplaceSlot={onReplaceSlot}
                onClearSlot={handleClearClick}
                clearingSlotId={controller.clearingSlotId}
              />
            </div>
          ) : null}
        </div>
        {viewerBody}
      </section>
    );
  }

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onClose}
      titleId={titleId}
      title={
        <PresentationViewerTitle
          title={controller.card?.title || t("presentationTitle", { defaultValue: "Presentation" })}
          typeLabel={
            controller.card ? getPresentationCardTypeLabel(controller.card.card_type, t) : ""
          }
          publishedAt={controller.publishedAt}
        />
      }
      closeAriaLabel={t("presentationCloseViewer", { defaultValue: "Close presentation viewer" })}
      closeFirstOnMobile
      headerClassName="max-sm:!gap-2 max-sm:!px-2 max-sm:!py-2"
      panelClassName={viewerPanelClassName}
      headerActions={
        <PresentationModalHeaderActions
          isDark={isDark}
          compact={compact}
          hasSlotNavigation={hasSlotNavigation}
          hasCard={!!controller.card}
          chromeOpen={chromeOpen}
          chromeId={chromeId}
          chromeLabel={chromeLabel}
          attachChromeToggle={attachChromeToggle}
          onToggleChrome={handleToggleChrome}
          sourceEventId={controller.sourceEventId}
          sourceEvent={sourceEvent}
          onOpenMessageContext={onOpenMessageContext}
          onReplyToMessage={onReplyToMessage}
          canRefresh={controller.canRefresh}
          onRefresh={controller.handleRefresh}
          isExpanded={controller.isExpanded}
          onToggleExpanded={controller.handleToggleExpanded}
          supportsSplit={supportsSplit}
          onOpenSplit={onOpenSplit}
        />
      }
      modalRef={modalRef}
    >
      <div id={chromeId} hidden={!showChrome} className="shrink-0">
        {showChrome ? (
          <div ref={trackChromeFocus}>
            {slotNavigation}
            <PresentationModalDetailsRow
              isDark={isDark}
              compact={compact}
              readOnly={readOnly}
              slot={controller.slot}
              card={controller.card}
              isWorkspaceLinked={controller.isWorkspaceLinked}
              linkedAsset={controller.linkedAsset}
              publishedAt={controller.publishedAt}
              showWebPreviewModeToggle={controller.showWebPreviewModeToggle}
              webPreviewMode={controller.webPreviewMode}
              previewModeLabel={controller.previewModeLabel}
              previewModeOptions={controller.previewModeOptions}
              onChangeWebPreviewMode={controller.setWebPreviewMode}
              canQuote={controller.canQuote}
              quotePending={controller.quotePending}
              onQuoteInChat={handleQuoteClick}
              currentSnapshotUrl={controller.currentSnapshotUrl}
              snapshotViewMode={controller.snapshotViewMode}
              snapshotToggleLabel={controller.snapshotToggleLabel}
              onToggleSnapshotView={controller.handleToggleSnapshotView}
              copyReferenceValue={controller.copyReferenceValue}
              copiedReference={controller.copiedReference}
              onCopyReference={handleCopyClick}
              onReplaceSlot={onReplaceSlot}
              onClearSlot={handleClearClick}
              clearingSlotId={controller.clearingSlotId}
            />
          </div>
        ) : null}
      </div>
      {viewerBody}
    </ModalFrame>
  );
}

export function PresentationViewerModal(props: PresentationViewerModalProps) {
  return <PresentationViewer variant="modal" {...props} />;
}

export function PresentationViewerSplitPanel(props: PresentationViewerSplitPanelProps) {
  return <PresentationViewer variant="split" {...props} />;
}
