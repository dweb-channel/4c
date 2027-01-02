import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import { CloseIcon, ExpandIcon, ImageIcon, MessageSquareTextIcon } from "../Icons";
import { LcdSpinner } from "../LcdSpinner";
import { GraphicViewer } from "../viewer/GraphicViewer";
import {
  getPresentationViewerButtonClasses,
  type PresentationSnapshotViewMode,
} from "./presentationViewerHelpers";

export function PresentationSnapshotActionKey({
  inDetails,
  isDark,
  currentSnapshotUrl,
  snapshotViewMode,
  snapshotToggleLabel,
  onToggle,
}: {
  inDetails: boolean;
  isDark: boolean;
  currentSnapshotUrl: string;
  snapshotViewMode: PresentationSnapshotViewMode;
  snapshotToggleLabel: string;
  onToggle: () => void;
}) {
  if (!currentSnapshotUrl) return null;
  return (
    <button
      type="button"
      data-lcd-key
      data-presentation-action
      aria-pressed={snapshotViewMode !== "hidden"}
      onClick={onToggle}
      className={classNames(
        "inline-flex items-center border transition-colors",
        inDetails
          ? "h-[44px] w-[44px] justify-center rounded-lg"
          : "pointer-events-auto h-10 gap-2 rounded-full px-3 text-sm font-medium shadow-lg backdrop-blur-xl",
        snapshotViewMode !== "hidden"
          ? isDark
            ? "border-white/12 bg-white/[0.08] text-white hover:bg-white/[0.12]"
            : "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-[rgb(240,240,240)]"
          : isDark
            ? "border-white/10 bg-slate-900/78 text-slate-200 hover:bg-slate-900"
            : "border-black/10 bg-white/88 text-gray-700 hover:bg-white",
      )}
      aria-label={snapshotToggleLabel}
      title={snapshotToggleLabel}
    >
      <ImageIcon aria-hidden="true" className="h-4 w-4" strokeWidth={1.5} />
      {inDetails ? null : <span>{snapshotToggleLabel}</span>}
    </button>
  );
}

// In the details row the Quote label gives way to its icon where the row is too narrow for it
// beside the snapshot key and the three 44px keys, even at 125% text. While quoting, the row
// key keeps its label, which a longer one could rewrap under the reader's finger, and shows a
// spinner in place of its icon, with the pending text as its name.
export function PresentationQuoteActionKey({
  inDetails,
  hasSnapshot,
  quotePending,
  onQuote,
}: {
  inDetails: boolean;
  hasSnapshot: boolean;
  quotePending: boolean;
  onQuote: () => void;
}) {
  const { t } = useTranslation("chat");
  const quoteIconOnly = hasSnapshot
    ? {
        key: "@max-[318px]/details:w-[44px] @max-[318px]/details:justify-center @max-[318px]/details:px-0",
        label: "@max-[318px]/details:hidden",
      }
    : {
        key: "@max-[270px]/details:w-[44px] @max-[270px]/details:justify-center @max-[270px]/details:px-0",
        label: "@max-[270px]/details:hidden",
      };
  const pendingLabel = t("presentationQuotePendingAction", { defaultValue: "Quoting..." });
  const name =
    inDetails && quotePending
      ? pendingLabel
      : t("presentationQuoteInChatAction", { defaultValue: "Quote in chat" });

  return (
    <button
      type="button"
      data-lcd-key
      data-presentation-action
      onClick={onQuote}
      disabled={quotePending}
      className={classNames(
        "inline-flex items-center gap-2 border text-sm font-medium transition-colors",
        inDetails
          ? `h-[44px] rounded-lg px-3 ${quoteIconOnly.key}`
          : "pointer-events-auto h-10 rounded-full px-3.5 shadow-lg backdrop-blur-xl",
        "border-[var(--color-border-primary)] bg-[var(--glass-panel-bg)] text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg-hover)]",
        quotePending ? "opacity-70" : "",
      )}
      aria-label={name}
      title={name}
    >
      {inDetails && quotePending ? (
        <LcdSpinner className="h-4 w-4">
          <MessageSquareTextIcon aria-hidden="true" className="h-4 w-4" strokeWidth={1.5} />
        </LcdSpinner>
      ) : (
        <MessageSquareTextIcon aria-hidden="true" className="h-4 w-4" strokeWidth={1.5} />
      )}
      <span className={inDetails ? quoteIconOnly.label : undefined}>
        {quotePending && !inDetails
          ? pendingLabel
          : t("presentationQuoteAction", { defaultValue: "Quote" })}
      </span>
    </button>
  );
}

export function PresentationSnapshotPanel({
  isDark,
  currentSnapshotUrl,
  snapshotTimestamp,
  quoteContextChanged,
  onOpenLightbox,
}: {
  isDark: boolean;
  currentSnapshotUrl: string;
  snapshotTimestamp: string;
  quoteContextChanged: boolean;
  onOpenLightbox: () => void;
}) {
  const { t } = useTranslation("chat");
  const { iconButtonClassName } = getPresentationViewerButtonClasses();

  if (!currentSnapshotUrl) return null;

  return (
    <div
      className={classNames(
        "flex h-full min-h-0 flex-col overflow-hidden rounded-3xl border",
        "border-[var(--color-border-primary)] bg-[var(--color-bg-primary)]",
      )}
    >
      <div
        data-presentation-snapshot-head
        className={classNames(
          "flex items-start justify-between gap-3 border-b px-4 py-3",
          isDark ? "border-white/10" : "border-black/10",
        )}
      >
        <div className="min-w-0">
          <div
            data-presentation-snapshot-title
            className={classNames(
              "text-xs font-semibold uppercase tracking-[0.16em]",
              isDark ? "text-white/85" : "text-[rgb(35,36,37)]/85",
            )}
          >
            {t("presentationSnapshotFromQuoteLabel", { defaultValue: "Snapshot from this quote" })}
          </div>
          {snapshotTimestamp ? (
            <div className={classNames("mt-1 text-xs", "text-[var(--color-text-tertiary)]")}>
              {snapshotTimestamp}
            </div>
          ) : null}
          {quoteContextChanged ? (
            <div
              data-status-tone="warning"
              className={classNames(
                "mt-1 text-xs",
                isDark ? "text-amber-300/90" : "text-amber-700",
              )}
            >
              {t("presentationSnapshotLiveChangedHint", {
                defaultValue: "The current slot no longer matches this quote.",
              })}
            </div>
          ) : null}
        </div>
        <button
          type="button"
          onClick={onOpenLightbox}
          className={iconButtonClassName}
          aria-label={t("presentationOpenSnapshotLightboxAction", {
            defaultValue: "Open snapshot",
          })}
          title={t("presentationOpenSnapshotLightboxAction", { defaultValue: "Open snapshot" })}
        >
          <ExpandIcon aria-hidden="true" className="h-4 w-4" strokeWidth={1.6} />
        </button>
      </div>
      <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto p-3">
        <button
          type="button"
          onClick={onOpenLightbox}
          className="flex h-full min-h-[240px] w-full items-center justify-center"
          aria-label={t("presentationOpenSnapshotLightboxAction", {
            defaultValue: "Open snapshot",
          })}
        >
          <img
            src={currentSnapshotUrl}
            alt={t("presentationQuotedSnapshotAlt", { defaultValue: "Quoted snapshot" })}
            className="max-h-full w-full rounded-2xl border border-[var(--glass-border-subtle)] object-contain bg-black/5"
          />
        </button>
      </div>
    </div>
  );
}

export function PresentationSnapshotLightbox({
  isDark,
  currentSnapshotUrl,
  snapshotTimestamp,
  quoteContextChanged,
  modalRef,
  onClose,
}: {
  isDark: boolean;
  currentSnapshotUrl: string;
  snapshotTimestamp: string;
  quoteContextChanged: boolean;
  modalRef: RefObject<HTMLDivElement | null>;
  onClose: () => void;
}) {
  const { t } = useTranslation("chat");
  const { iconButtonClassName } = getPresentationViewerButtonClasses();

  return (
    <div className="absolute inset-0 z-30 flex items-center justify-center p-4 sm:p-6">
      <button
        type="button"
        data-presentation-scrim
        className="absolute inset-0 bg-black/60 backdrop-blur-sm"
        onClick={onClose}
        aria-label={t("presentationCloseSnapshotAction", { defaultValue: "Close snapshot" })}
      />
      <div
        ref={modalRef}
        role="dialog"
        data-presentation-snapshot-dialog
        aria-modal="true"
        aria-label={t("presentationSnapshotFromQuoteLabel")}
        className={classNames(
          "relative z-10 flex h-full max-h-full w-full max-w-6xl min-h-0 flex-col overflow-hidden rounded-3xl border shadow-2xl",
          "border-[var(--color-border-primary)] bg-[var(--glass-panel-bg)]",
        )}
      >
        <div
          data-presentation-snapshot-head
          className={classNames(
            "flex items-start justify-between gap-3 border-b px-4 py-3",
            isDark ? "border-white/10" : "border-black/10",
          )}
        >
          <div className="min-w-0">
            <div
              className={classNames("text-sm font-semibold", "text-[var(--color-text-primary)]")}
            >
              {t("presentationSnapshotFromQuoteLabel", {
                defaultValue: "Snapshot from this quote",
              })}
            </div>
            {snapshotTimestamp ? (
              <div className={classNames("mt-1 text-xs", "text-[var(--color-text-tertiary)]")}>
                {snapshotTimestamp}
              </div>
            ) : null}
            {quoteContextChanged ? (
              <div
                data-status-tone="warning"
                className={classNames(
                  "mt-1 text-xs",
                  isDark ? "text-amber-300/90" : "text-amber-700",
                )}
              >
                {t("presentationSnapshotLiveChangedHint", {
                  defaultValue: "The current slot no longer matches this quote.",
                })}
              </div>
            ) : null}
          </div>
          <button
            type="button"
            onClick={onClose}
            className={iconButtonClassName}
            aria-label={t("presentationCloseSnapshotAction", { defaultValue: "Close snapshot" })}
            title={t("presentationCloseSnapshotAction", { defaultValue: "Close snapshot" })}
          >
            <CloseIcon aria-hidden="true" className="h-4 w-4" strokeWidth={1.6} />
          </button>
        </div>
        <div className="min-h-0 flex-1">
          <GraphicViewer
            src={currentSnapshotUrl}
            alt={t("presentationQuotedSnapshotAlt", { defaultValue: "Quoted snapshot" })}
          />
        </div>
      </div>
    </div>
  );
}
