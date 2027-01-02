import { PanelRightClose } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { LedgerEvent, PresentationCard, PresentationSlot } from "../../types";
import { classNames } from "../../utils/classNames";
import {
  CollapseIcon,
  CopyIcon,
  EditIcon,
  ExpandIcon,
  LcdIcon,
  MessageSquareIcon,
  MoreHorizontalIcon,
  RefreshIcon,
  ReplyIcon,
  SplitViewIcon,
  TrashIcon,
  WindowViewIcon,
} from "../Icons";
import { SidePanelButton, SidePanelHeader } from "../layout/SidePanelHeader";
import { PresentationPreviewModeToggle } from "./PresentationPreviewModeToggle";
import type { PresentationWebPreviewMode } from "./PresentationWebPreviewPanel";
import {
  getPresentationCardTypeLabel,
  getPresentationViewerButtonClasses,
  type PresentationLinkedAssetState,
  type PresentationPreviewModeOptions,
  type PresentationSnapshotViewMode,
} from "./presentationViewerHelpers";
import {
  PresentationQuoteActionKey,
  PresentationSnapshotActionKey,
} from "./PresentationViewerSnapshot";

function PresentationWindowExpandIcon({ expanded }: { expanded: boolean }) {
  const Icon = expanded ? CollapseIcon : ExpandIcon;
  return <Icon aria-hidden="true" className="h-4 w-4" strokeWidth={1.6} />;
}

export function PresentationModalHeaderActions({
  isDark,
  compact,
  hasSlotNavigation,
  hasCard,
  chromeOpen,
  chromeId,
  chromeLabel,
  attachChromeToggle,
  onToggleChrome,
  sourceEventId,
  sourceEvent,
  onOpenMessageContext,
  onReplyToMessage,
  canRefresh,
  onRefresh,
  isExpanded,
  onToggleExpanded,
  supportsSplit,
  onOpenSplit,
}: {
  isDark: boolean;
  compact: boolean;
  hasSlotNavigation: boolean;
  hasCard: boolean;
  chromeOpen: boolean;
  chromeId: string;
  chromeLabel: string;
  attachChromeToggle: (node: HTMLButtonElement | null) => (() => void) | undefined;
  onToggleChrome: () => void;
  sourceEventId: string;
  sourceEvent?: LedgerEvent | null;
  onOpenMessageContext?: (eventId: string) => void;
  onReplyToMessage?: (event: LedgerEvent) => void;
  canRefresh: boolean;
  onRefresh: () => void;
  isExpanded: boolean;
  onToggleExpanded: () => void;
  supportsSplit: boolean;
  onOpenSplit?: () => void;
}) {
  const { t } = useTranslation("chat");
  const jumpToChatLabel = t("presentationJumpToChatAction", { defaultValue: "Jump to chat" });
  const replyInChatLabel = t("presentationReplyInChatAction", { defaultValue: "Reply in chat" });
  const refreshActionLabel = t("presentationRefreshAction", { defaultValue: "Refresh" });
  const fullScreenLabel = isExpanded
    ? t("presentationExitFullScreenAction", { defaultValue: "Exit full screen" })
    : t("presentationFullScreenAction", { defaultValue: "Full screen" });

  // On phones the two chat actions are icon keys, so the title keeps its room beside them.
  return (
    <>
      {compact && (hasSlotNavigation || hasCard) ? (
        <button
          ref={attachChromeToggle}
          type="button"
          data-lcd-key
          data-presentation-action
          aria-expanded={chromeOpen}
          aria-controls={chromeId}
          aria-label={chromeLabel}
          title={chromeLabel}
          onClick={onToggleChrome}
          className={classNames(
            "inline-flex min-h-[40px] min-w-[40px] items-center justify-center rounded-lg border transition-colors",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
        >
          <MoreHorizontalIcon size={16} />
        </button>
      ) : null}
      {sourceEventId && onOpenMessageContext ? (
        <button
          type="button"
          data-lcd-key
          data-presentation-action
          onClick={() => onOpenMessageContext(sourceEventId)}
          className={classNames(
            "inline-flex min-h-[40px] items-center justify-center rounded-lg border px-3 text-sm font-medium transition-colors max-sm:min-w-[40px] max-sm:px-0",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
          title={jumpToChatLabel}
        >
          <MessageSquareIcon aria-hidden="true" size={16} className="sm:hidden" />
          <span className="max-sm:sr-only">{jumpToChatLabel}</span>
        </button>
      ) : null}
      {sourceEvent && onReplyToMessage ? (
        <button
          type="button"
          data-lcd-key
          data-presentation-action
          onClick={() => onReplyToMessage(sourceEvent)}
          className={classNames(
            "inline-flex min-h-[40px] items-center justify-center rounded-lg border px-3 text-sm font-medium transition-colors max-sm:min-w-[40px] max-sm:px-0",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
          title={replyInChatLabel}
        >
          <ReplyIcon aria-hidden="true" size={16} className="sm:hidden" />
          <span className="max-sm:sr-only">{replyInChatLabel}</span>
        </button>
      ) : null}
      {canRefresh ? (
        <button
          type="button"
          data-lcd-key
          data-presentation-action
          onClick={onRefresh}
          className={classNames(
            "inline-flex min-h-[40px] min-w-[40px] items-center justify-center rounded-lg border transition-colors",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
          aria-label={refreshActionLabel}
          title={refreshActionLabel}
        >
          <RefreshIcon size={16} />
        </button>
      ) : null}
      {hasCard && !compact ? (
        <button
          type="button"
          data-lcd-key
          data-presentation-action
          onClick={onToggleExpanded}
          className={classNames(
            "hidden sm:inline-flex min-h-[40px] min-w-[40px] items-center justify-center rounded-lg border transition-colors",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
          aria-label={fullScreenLabel}
          title={fullScreenLabel}
        >
          <PresentationWindowExpandIcon expanded={isExpanded} />
        </button>
      ) : null}
      {supportsSplit && onOpenSplit ? (
        <button
          type="button"
          data-lcd-key
          data-presentation-action
          onClick={onOpenSplit}
          className={classNames(
            "inline-flex min-h-[40px] min-w-[40px] items-center justify-center rounded-lg border transition-colors",
            isDark
              ? "border-white/12 bg-white/[0.06] text-white hover:bg-white/[0.1]"
              : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white",
          )}
          aria-label={t("presentationOpenSplitViewAction", { defaultValue: "Open beside chat" })}
          title={t("presentationOpenSplitViewAction", { defaultValue: "Open beside chat" })}
        >
          <SplitViewIcon size={16} />
        </button>
      ) : null}
    </>
  );
}

export function PresentationModalDetailsRow({
  isDark,
  compact,
  readOnly,
  slot,
  card,
  isWorkspaceLinked,
  linkedAsset,
  publishedAt,
  showWebPreviewModeToggle,
  webPreviewMode,
  previewModeLabel,
  previewModeOptions,
  onChangeWebPreviewMode,
  canQuote,
  quotePending,
  onQuoteInChat,
  currentSnapshotUrl,
  snapshotViewMode,
  snapshotToggleLabel,
  onToggleSnapshotView,
  copyReferenceValue,
  copiedReference,
  onCopyReference,
  onReplaceSlot,
  onClearSlot,
  clearingSlotId,
}: {
  isDark: boolean;
  compact: boolean;
  readOnly?: boolean;
  slot: PresentationSlot | null;
  card: PresentationCard | null;
  isWorkspaceLinked: boolean;
  linkedAsset: PresentationLinkedAssetState;
  publishedAt: string;
  showWebPreviewModeToggle: boolean;
  webPreviewMode: PresentationWebPreviewMode;
  previewModeLabel: string;
  previewModeOptions: PresentationPreviewModeOptions;
  onChangeWebPreviewMode: (mode: PresentationWebPreviewMode) => void;
  canQuote: boolean;
  quotePending: boolean;
  onQuoteInChat: () => void;
  currentSnapshotUrl: string;
  snapshotViewMode: PresentationSnapshotViewMode;
  snapshotToggleLabel: string;
  onToggleSnapshotView: () => void;
  copyReferenceValue: string;
  copiedReference: boolean;
  onCopyReference: () => void;
  onReplaceSlot?: (slotId: string) => void;
  onClearSlot?: () => void;
  clearingSlotId: string;
}) {
  const { t } = useTranslation("chat");
  const { iconButtonClassName, destructiveIconButtonClassName, copiedIconButtonClassName } =
    getPresentationViewerButtonClasses();
  const copyActionLabel = copiedReference
    ? t("presentationCopyReferenceCopied", { defaultValue: "Copied" })
    : t("presentationCopyReferenceAction", { defaultValue: "Copy URL/path" });
  const editActionLabel = t("presentationReplaceAction", { defaultValue: "Edit" });
  const clearActionLabel = clearingSlotId
    ? t("presentationClearingAction", { defaultValue: "Clearing..." })
    : t("presentationClearAction", { defaultValue: "Clear" });

  return (
    <div
      data-presentation-details
      className={classNames(
        "@container/details flex flex-wrap items-center gap-2 border-b px-3 py-2 text-xs",
        isDark ? "border-white/10 text-slate-400" : "border-black/10 text-gray-600",
      )}
    >
      {card ? (
        <>
          <span
            data-presentation-tag
            data-status-tone="neutral"
            className={classNames(
              "rounded-full px-2 py-1 font-medium max-sm:hidden",
              isDark ? "bg-white/[0.08] text-white" : "bg-[rgb(245,245,245)] text-[rgb(35,36,37)]",
            )}
          >
            {getPresentationCardTypeLabel(card.card_type, t)}
          </span>
          {isWorkspaceLinked ? (
            <span
              data-presentation-tag
              data-status-tone="ok"
              className={classNames(
                "rounded-full px-2 py-1 font-medium",
                isDark ? "bg-emerald-500/10 text-emerald-200" : "bg-emerald-50 text-emerald-700",
              )}
            >
              {t("presentationWorkspaceLiveBadge", { defaultValue: "Live workspace link" })}
            </span>
          ) : null}
          {card.source_label ? <span className="max-sm:hidden">{card.source_label}</span> : null}
          {linkedAsset.stale ? (
            <span
              role="status"
              data-status-tone="warning"
              className="min-w-0 flex-1 truncate text-amber-700 dark:text-amber-300"
              title={`${t("presentationRefreshFailed")} (${linkedAsset.error})`}
            >
              {t("presentationRefreshFailed")}
            </span>
          ) : publishedAt ? (
            <span className="max-sm:hidden">{publishedAt}</span>
          ) : null}
          <div className="ml-auto flex flex-wrap items-center justify-end gap-1.5 max-sm:ml-0 max-sm:w-full max-sm:justify-between">
            {showWebPreviewModeToggle ? (
              <PresentationPreviewModeToggle
                value={webPreviewMode}
                label={previewModeLabel}
                options={previewModeOptions}
                onChange={onChangeWebPreviewMode}
              />
            ) : null}
            <div className="ml-auto flex items-center gap-1.5 max-sm:gap-1">
              {canQuote || currentSnapshotUrl ? (
                <div className={classNames("flex items-center gap-1", compact ? "" : "sm:hidden")}>
                  {canQuote ? (
                    <PresentationQuoteActionKey
                      inDetails
                      hasSnapshot={!!currentSnapshotUrl}
                      quotePending={quotePending}
                      onQuote={onQuoteInChat}
                    />
                  ) : null}
                  <PresentationSnapshotActionKey
                    inDetails
                    isDark={isDark}
                    currentSnapshotUrl={currentSnapshotUrl}
                    snapshotViewMode={snapshotViewMode}
                    snapshotToggleLabel={snapshotToggleLabel}
                    onToggle={onToggleSnapshotView}
                  />
                </div>
              ) : null}
              {copyReferenceValue ? (
                <button
                  type="button"
                  onClick={onCopyReference}
                  className={copiedReference ? copiedIconButtonClassName : iconButtonClassName}
                  aria-label={copyActionLabel}
                  title={copyActionLabel}
                >
                  <CopyIcon size={16} />
                </button>
              ) : null}
              {!readOnly && onReplaceSlot ? (
                <button
                  type="button"
                  onClick={() => slot && onReplaceSlot(slot.slot_id)}
                  className={iconButtonClassName}
                  aria-label={editActionLabel}
                  title={editActionLabel}
                >
                  <EditIcon size={16} />
                </button>
              ) : null}
              {!readOnly && onClearSlot ? (
                <button
                  type="button"
                  onClick={onClearSlot}
                  disabled={!!clearingSlotId}
                  className={destructiveIconButtonClassName}
                  aria-label={clearActionLabel}
                  title={clearActionLabel}
                >
                  <TrashIcon size={16} />
                </button>
              ) : null}
            </div>
          </div>
        </>
      ) : (
        <>
          <span>
            {t("presentationMissingCard", { defaultValue: "This presentation slot is empty." })}
          </span>
          {currentSnapshotUrl ? (
            <div className={classNames("ml-auto", compact ? "" : "sm:hidden")}>
              <PresentationSnapshotActionKey
                inDetails
                isDark={isDark}
                currentSnapshotUrl={currentSnapshotUrl}
                snapshotViewMode={snapshotViewMode}
                snapshotToggleLabel={snapshotToggleLabel}
                onToggle={onToggleSnapshotView}
              />
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}

export function PresentationSplitHeader({
  card,
  linkedAssetStale,
  compact,
  hasSlotNavigation,
  chromeLabel,
  chromeOpen,
  chromeId,
  attachChromeToggle,
  onToggleChrome,
  onCollapse,
  onOpenWindow,
  onClose,
}: {
  card: PresentationCard | null;
  linkedAssetStale: boolean;
  compact: boolean;
  hasSlotNavigation: boolean;
  chromeLabel: string;
  chromeOpen: boolean;
  chromeId: string;
  attachChromeToggle: (node: HTMLButtonElement | null) => (() => void) | undefined;
  onToggleChrome: () => void;
  onCollapse?: () => void;
  onOpenWindow?: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("chat");

  return (
    <SidePanelHeader
      title={card?.title || t("presentationTitle")}
      subtitle={
        linkedAssetStale
          ? t("presentationRefreshFailed")
          : card
            ? getPresentationCardTypeLabel(card.card_type, t)
            : undefined
      }
      onClose={onClose}
      closeLabel={t("presentationCloseDockAction")}
    >
      {compact && (hasSlotNavigation || card) ? (
        <SidePanelButton
          ref={attachChromeToggle}
          title={chromeLabel}
          data-presentation-action
          aria-expanded={chromeOpen}
          aria-controls={chromeId}
          onClick={onToggleChrome}
        >
          <MoreHorizontalIcon />
        </SidePanelButton>
      ) : null}
      {onCollapse && (
        <SidePanelButton title={t("presentationCompactSlots")} onClick={onCollapse}>
          <LcdIcon icon={PanelRightClose} glyph="square-chevron-right" />
        </SidePanelButton>
      )}
      {onOpenWindow && (
        <SidePanelButton title={t("presentationOpenWindowAction")} onClick={onOpenWindow}>
          <WindowViewIcon />
        </SidePanelButton>
      )}
    </SidePanelHeader>
  );
}

export function PresentationSplitToolbar({
  isDark,
  compact,
  embedded,
  readOnly,
  slot,
  showWebPreviewModeToggle,
  webPreviewMode,
  previewModeLabel,
  previewModeOptions,
  onChangeWebPreviewMode,
  canQuote,
  quotePending,
  onQuoteInChat,
  currentSnapshotUrl,
  snapshotViewMode,
  snapshotToggleLabel,
  onToggleSnapshotView,
  sourceEventId,
  onOpenMessageContext,
  onOpenWindow,
  canRefresh,
  onRefresh,
  copyReferenceValue,
  copiedReference,
  onCopyReference,
  onReplaceSlot,
  onClearSlot,
  clearingSlotId,
}: {
  isDark: boolean;
  compact: boolean;
  embedded: boolean;
  readOnly?: boolean;
  slot: PresentationSlot | null;
  showWebPreviewModeToggle: boolean;
  webPreviewMode: PresentationWebPreviewMode;
  previewModeLabel: string;
  previewModeOptions: PresentationPreviewModeOptions;
  onChangeWebPreviewMode: (mode: PresentationWebPreviewMode) => void;
  canQuote: boolean;
  quotePending: boolean;
  onQuoteInChat: () => void;
  currentSnapshotUrl: string;
  snapshotViewMode: PresentationSnapshotViewMode;
  snapshotToggleLabel: string;
  onToggleSnapshotView: () => void;
  sourceEventId: string;
  onOpenMessageContext?: (eventId: string) => void;
  onOpenWindow?: () => void;
  canRefresh: boolean;
  onRefresh: () => void;
  copyReferenceValue: string;
  copiedReference: boolean;
  onCopyReference: () => void;
  onReplaceSlot?: (slotId: string) => void;
  onClearSlot?: () => void;
  clearingSlotId: string;
}) {
  const { t } = useTranslation("chat");
  const jumpToChatLabel = t("presentationJumpToChatAction", { defaultValue: "Jump to chat" });
  const refreshActionLabel = t("presentationRefreshAction", { defaultValue: "Refresh" });
  const copyActionLabel = copiedReference
    ? t("presentationCopyReferenceCopied", { defaultValue: "Copied" })
    : t("presentationCopyReferenceAction", { defaultValue: "Copy URL/path" });
  const editActionLabel = t("presentationReplaceAction", { defaultValue: "Edit" });
  const clearActionLabel = clearingSlotId
    ? t("presentationClearingAction", { defaultValue: "Clearing..." })
    : t("presentationClearAction", { defaultValue: "Clear" });

  const shouldRender =
    showWebPreviewModeToggle ||
    canRefresh ||
    copyReferenceValue ||
    (compact && (canQuote || !!currentSnapshotUrl)) ||
    (embedded && ((sourceEventId && onOpenMessageContext) || onOpenWindow)) ||
    (!readOnly && (onReplaceSlot || onClearSlot) && slot);

  if (!shouldRender) return null;

  return (
    <div className="flex shrink-0 flex-wrap items-center gap-1 border-b border-[var(--glass-border-subtle)] px-2 py-1">
      {showWebPreviewModeToggle ? (
        <PresentationPreviewModeToggle
          value={webPreviewMode}
          label={previewModeLabel}
          options={previewModeOptions}
          compact
          onChange={onChangeWebPreviewMode}
        />
      ) : null}
      <div className="ml-auto flex shrink-0 items-center gap-1">
        {compact && (canQuote || currentSnapshotUrl) ? (
          <>
            {canQuote ? (
              <PresentationQuoteActionKey
                inDetails
                hasSnapshot={!!currentSnapshotUrl}
                quotePending={quotePending}
                onQuote={onQuoteInChat}
              />
            ) : null}
            <PresentationSnapshotActionKey
              inDetails
              isDark={isDark}
              currentSnapshotUrl={currentSnapshotUrl}
              snapshotViewMode={snapshotViewMode}
              snapshotToggleLabel={snapshotToggleLabel}
              onToggle={onToggleSnapshotView}
            />
          </>
        ) : null}
        {embedded && sourceEventId && onOpenMessageContext ? (
          <SidePanelButton
            title={jumpToChatLabel}
            onClick={() => onOpenMessageContext(sourceEventId)}
          >
            <MessageSquareIcon />
          </SidePanelButton>
        ) : null}
        {embedded && onOpenWindow ? (
          <SidePanelButton title={t("presentationOpenWindowAction")} onClick={onOpenWindow}>
            <WindowViewIcon />
          </SidePanelButton>
        ) : null}
        {canRefresh && (
          <SidePanelButton title={refreshActionLabel} onClick={onRefresh}>
            <RefreshIcon />
          </SidePanelButton>
        )}
        {copyReferenceValue && (
          <SidePanelButton title={copyActionLabel} onClick={onCopyReference}>
            <CopyIcon />
          </SidePanelButton>
        )}
        {!readOnly && onReplaceSlot && slot && (
          <SidePanelButton title={editActionLabel} onClick={() => onReplaceSlot(slot.slot_id)}>
            <EditIcon />
          </SidePanelButton>
        )}
        {!readOnly && onClearSlot && slot && (
          <SidePanelButton
            title={clearActionLabel}
            data-status-tone="error"
            onClick={onClearSlot}
            disabled={!!clearingSlotId}
            className={
              isDark ? "text-rose-200 hover:bg-rose-500/15" : "text-rose-700 hover:bg-rose-50"
            }
          >
            <TrashIcon />
          </SidePanelButton>
        )}
      </div>
    </div>
  );
}
