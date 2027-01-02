import { useTranslation } from "react-i18next";
import type { PresentationMessageRef, VoiceDocumentMessageRef } from "../../types";
import { CloseIcon } from "../../components/Icons";

interface ComposerQuotedRefsProps {
  quotedPresentationRef: PresentationMessageRef | null;
  quotedPresentationRefLabel: string;
  onClearQuotedPresentationRef: () => void;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  quotedVoiceDocumentRefLabel: string;
  onClearQuotedVoiceDocumentRef: () => void;
}

export function ComposerQuotedRefs({
  quotedPresentationRef,
  quotedPresentationRefLabel,
  onClearQuotedPresentationRef,
  quotedVoiceDocumentRef,
  quotedVoiceDocumentRefLabel,
  onClearQuotedVoiceDocumentRef,
}: ComposerQuotedRefsProps) {
  const { t } = useTranslation("chat");

  return (
    <>
      {quotedPresentationRef ? (
        <div className="mx-1 mb-0.5 flex items-center gap-1.5 border-b border-[var(--glass-border-subtle)]/70 px-2 py-1.5 text-xs text-[var(--color-text-secondary)]">
          <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
            {t("presentationQuotedViewLabel", { defaultValue: "Quoted view" })}
          </span>
          <span
            className="min-w-0 flex-1 truncate opacity-80"
            title={quotedPresentationRef.title || quotedPresentationRefLabel}
          >
            {quotedPresentationRefLabel}
          </span>
          <button
            type="button"
            className="shrink-0 !h-7 !w-7 !min-h-7 !min-w-7 inline-flex items-center justify-center rounded-full text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
            onClick={onClearQuotedPresentationRef}
            title={t("presentationRemoveQuotedView", { defaultValue: "Remove quoted view" })}
            aria-label={t("presentationRemoveQuotedView", { defaultValue: "Remove quoted view" })}
          >
            <CloseIcon size={13} />
          </button>
        </div>
      ) : null}

      {quotedVoiceDocumentRef ? (
        <div className="mx-1 mb-0.5 flex items-center gap-1.5 border-b border-[var(--glass-border-subtle)]/70 px-2 py-1.5 text-xs text-[var(--color-text-secondary)]">
          <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
            {t("voiceSecretaryQuotedDocumentLabel", { defaultValue: "Quoted document" })}
          </span>
          <span
            className="min-w-0 flex-1 truncate opacity-80"
            title={quotedVoiceDocumentRef.document_path}
          >
            {quotedVoiceDocumentRefLabel}
          </span>
          <button
            type="button"
            className="shrink-0 !h-7 !w-7 !min-h-7 !min-w-7 inline-flex items-center justify-center rounded-full text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
            onClick={onClearQuotedVoiceDocumentRef}
            title={t("voiceSecretaryRemoveQuotedDocument", {
              defaultValue: "Remove quoted document",
            })}
            aria-label={t("voiceSecretaryRemoveQuotedDocument", {
              defaultValue: "Remove quoted document",
            })}
          >
            <CloseIcon size={13} />
          </button>
        </div>
      ) : null}
    </>
  );
}
