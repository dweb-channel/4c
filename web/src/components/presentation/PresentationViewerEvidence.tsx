import { useTranslation } from "react-i18next";
import type { PresentationSlot } from "../../types";
import { classNames } from "../../utils/classNames";
import { MarkdownDocumentSurface } from "../document/MarkdownDocumentSurface";
import { GraphicViewer } from "../viewer/GraphicViewer";
import { PdfPreview } from "../viewer/PdfPreview";
import type { PresentationBrowserFrame } from "./PresentationBrowserSurfacePanel";
import {
  PresentationWebPreviewPanel,
  type PresentationWebPreviewMode,
} from "./PresentationWebPreviewPanel";
import {
  IMMERSIVE_VIEWPORT_CLASS_NAME,
  isSameOriginHttp,
  type PresentationLinkedAssetState,
} from "./presentationViewerHelpers";

type PresentationViewerEvidenceProps = {
  groupId: string;
  slot: PresentationSlot | null;
  isDark: boolean;
  isModal: boolean;
  isOpen: boolean;
  visible: boolean;
  reuseExistingSession: boolean;
  href: string;
  resourceKey: string;
  cardMode: string;
  fetchedImage: boolean;
  linkedAsset: PresentationLinkedAssetState;
  useSandboxedPreview: boolean;
  allowLiveBrowser: boolean;
  webPreviewMode: PresentationWebPreviewMode;
  refreshTick: number;
  onInteractiveFrameUpdate: (frame: PresentationBrowserFrame | null) => void;
};

export function PresentationViewerEvidence({
  groupId,
  slot,
  isDark,
  isModal,
  isOpen,
  visible,
  reuseExistingSession,
  href,
  resourceKey,
  cardMode,
  fetchedImage,
  linkedAsset,
  useSandboxedPreview,
  allowLiveBrowser,
  webPreviewMode,
  refreshTick,
  onInteractiveFrameUpdate,
}: PresentationViewerEvidenceProps) {
  const { t } = useTranslation("chat");
  const card = slot?.card || null;

  if (!card) {
    return (
      <div
        className={classNames(
          "flex h-full min-h-[320px] items-center justify-center rounded-3xl border border-dashed text-sm",
          "border-[var(--color-border-primary)] text-[var(--color-text-tertiary)]",
        )}
      >
        {t("presentationMissingCard", { defaultValue: "This presentation slot is empty." })}
      </div>
    );
  }

  if (card.card_type === "markdown") {
    return (
      <MarkdownDocumentSurface
        content={String(
          card.content.mode === "inline" ? card.content.markdown || "" : linkedAsset.content || "",
        )}
        error={linkedAsset.stale ? "" : linkedAsset.error}
        loading={cardMode !== "inline" && linkedAsset.content === null && !linkedAsset.error}
        loadingLabel={t("common:loading")}
        isDark={isDark}
        enableMermaid
        className="!rounded-none !border-0 !bg-transparent !p-3 sm:!p-4"
        minHeightClassName={isModal ? undefined : "min-h-0"}
      />
    );
  }

  if (card.card_type === "table") {
    return (
      <div
        className={classNames(
          "overflow-hidden rounded-3xl border",
          "border-[var(--color-border-primary)] bg-[var(--color-bg-primary)]",
        )}
      >
        <div className="overflow-auto">
          <table className="min-w-full border-collapse text-sm">
            <thead className={"bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)]"}>
              <tr>
                {(card.content.table?.columns || []).map((column) => (
                  <th
                    key={column}
                    className="border-b border-inherit px-4 py-3 text-left font-semibold"
                  >
                    {column}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className={"text-[var(--color-text-secondary)]"}>
              {(card.content.table?.rows || []).map((row, rowIndex) => (
                <tr
                  key={`row-${rowIndex}`}
                  className={
                    rowIndex % 2 === 0 ? "bg-[var(--color-bg-primary)]" : "bg-[var(--glass-tab-bg)]"
                  }
                >
                  {row.map((cell, cellIndex) => (
                    <td
                      key={`cell-${rowIndex}:${cellIndex}`}
                      className="border-b border-[var(--glass-border-subtle)] px-4 py-3 align-top"
                    >
                      {cell}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    );
  }

  if (card.card_type === "image") {
    if (fetchedImage && linkedAsset.content === null) {
      return (
        <p
          role={linkedAsset.error ? "alert" : "status"}
          className="p-4 text-sm text-[var(--color-text-secondary)]"
        >
          {linkedAsset.error
            ? `${t("imagePreviewUnavailable")} (${linkedAsset.error})`
            : t("common:loading")}
        </p>
      );
    }
    return (
      <GraphicViewer
        resourceKey={resourceKey}
        src={fetchedImage ? linkedAsset.content! : href}
        alt={card.title}
      />
    );
  }

  if (card.card_type === "pdf") {
    if (isSameOriginHttp(href)) {
      return (
        <div
          className={classNames(
            IMMERSIVE_VIEWPORT_CLASS_NAME,
            "flex w-full min-w-0 flex-col overflow-hidden rounded-3xl border border-[var(--glass-border-subtle)]",
          )}
        >
          <PdfPreview
            key={resourceKey}
            href={href}
            title={card.title}
            failedText={t("presentationPdfUnavailable")}
          />
        </div>
      );
    }
    return (
      <iframe
        title={card.title}
        src={href}
        className={classNames(
          IMMERSIVE_VIEWPORT_CLASS_NAME,
          "w-full rounded-3xl border border-[var(--glass-border-subtle)] bg-white",
        )}
      />
    );
  }

  if (card.card_type === "web_preview") {
    if (!isOpen) return null;
    return (
      <PresentationWebPreviewPanel
        key={`${slot?.slot_id || ""}:${card.published_at}:${href}`}
        groupId={groupId}
        slotId={slot?.slot_id || ""}
        title={card.title}
        href={href}
        isDark={isDark}
        useSandboxedPreview={useSandboxedPreview}
        allowLiveBrowser={allowLiveBrowser}
        mode={webPreviewMode}
        refreshNonce={refreshTick}
        visible={visible}
        reuseExistingSession={reuseExistingSession}
        viewportClassName={IMMERSIVE_VIEWPORT_CLASS_NAME}
        onInteractiveFrameUpdate={onInteractiveFrameUpdate}
      />
    );
  }

  return (
    <div
      className={classNames(
        "rounded-3xl border p-6",
        "border-[var(--color-border-primary)] bg-[var(--color-bg-primary)]",
      )}
    >
      <div className={classNames("text-base font-semibold", "text-[var(--color-text-primary)]")}>
        {card.title}
      </div>
      <div className={classNames("mt-2 text-sm", "text-[var(--color-text-tertiary)]")}>
        {card.summary ||
          card.source_label ||
          t("presentationFileReady", {
            defaultValue: "This file cannot be previewed in Presentation yet.",
          })}
      </div>
    </div>
  );
}
