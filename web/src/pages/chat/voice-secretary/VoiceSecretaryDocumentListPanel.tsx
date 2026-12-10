import type { TFunction } from "i18next";
import type { ReactNode } from "react";
import { PlusIcon } from "../../../components/Icons";
import { VoiceDocumentRow, type VoiceDocumentRowContext } from "./VoiceDocumentRow";
import type { AssistantVoiceDocument } from "../../../types";
import { classNames } from "../../../utils/classNames";

type VoiceSecretaryDocumentListPanelProps = VoiceDocumentRowContext & {
  navigation?: ReactNode;
  footer?: ReactNode;
  headerActions?: ReactNode;
  /** Replaces the flat document list, e.g. with a folder tree. */
  children?: ReactNode;
  creatingDocument: boolean;
  documents: AssistantVoiceDocument[];
  newDocumentTitleDraft: string;
  onCancelCreateDocument: () => void;
  onCreateDocument: () => void;
  onNewDocumentTitleChange: (value: string) => void;
  onStartCreateDocument: () => void;
};

export function VoiceDocumentListEmpty({ t }: { t: TFunction }) {
  return (
    <div className="px-2 py-4 text-sm leading-6 text-[var(--color-text-muted)]">
      {t("voiceSecretaryNoDocumentsHint", {
        defaultValue: "Start recording or create a document.",
      })}
    </div>
  );
}

export function VoiceSecretaryDocumentListPanel(props: VoiceSecretaryDocumentListPanelProps) {
  const {
    actionBusy,
    navigation,
    footer,
    headerActions,
    children,
    creatingDocument,
    documents,
    isDark,
    newDocumentTitleDraft,
    t,
    documentKey,
    onCancelCreateDocument,
    onCreateDocument,
    onNewDocumentTitleChange,
    onStartCreateDocument,
  } = props;
  const rowContext: VoiceDocumentRowContext = props;
  return (
    <aside className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--glass-border-subtle)]/70 px-3 py-2.5">
        <div
          data-voice-documents-title
          className="min-w-0 truncate text-xs font-semibold uppercase tracking-wide text-[var(--color-text-secondary)]"
        >
          {t("voiceSecretaryDocumentsTitle", { defaultValue: "Documents" })}
        </div>
        <div className="flex shrink-0 items-center gap-0.5">
          {headerActions}
          <button
            type="button"
            data-lcd-key
            onClick={onStartCreateDocument}
            disabled={!!actionBusy}
            className="inline-flex min-h-7 items-center gap-1 whitespace-nowrap rounded-lg px-2 text-xs font-semibold text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-bg-tertiary)] hover:text-[var(--color-text-primary)] disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
          >
            <PlusIcon size={14} aria-hidden="true" />
            {actionBusy === "new_doc"
              ? t("voiceSecretaryCreatingDocument", { defaultValue: "Creating..." })
              : t("voiceSecretaryNewDocumentShort", { defaultValue: "New" })}
          </button>
        </div>
      </div>
      <div className="min-h-0 flex-1 space-y-0.5 overflow-auto scrollbar-hide px-2 py-2">
        {navigation}
        {creatingDocument ? (
          <div
            data-voice-document-create
            className="mb-2 space-y-2 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] p-2.5 shadow-sm"
          >
            <input
              data-lcd-field
              data-voice-document-new-input
              value={newDocumentTitleDraft}
              autoFocus
              onChange={(event) => onNewDocumentTitleChange(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  onCreateDocument();
                }
                if (event.key === "Escape") {
                  event.preventDefault();
                  onCancelCreateDocument();
                }
              }}
              placeholder={t("voiceSecretaryNewDocumentNamePlaceholder", {
                defaultValue: "Document name",
              })}
              className={classNames(
                "w-full rounded-lg border px-2.5 py-1.5 text-xs outline-none transition-colors pointer-coarse:min-h-[44px]",
                isDark
                  ? "border-white/10 bg-black/20 text-slate-100 placeholder:text-slate-500 focus:border-white/30"
                  : "border-black/10 bg-white text-gray-900 placeholder:text-gray-400 focus:border-black/25",
              )}
            />
            <div className="flex items-center justify-end gap-1.5">
              <button
                type="button"
                data-lcd-key
                onClick={onCancelCreateDocument}
                disabled={actionBusy === "new_doc"}
                className="rounded-lg px-2.5 py-1 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-bg-tertiary)] hover:text-[var(--color-text-primary)] disabled:opacity-60"
              >
                {t("cancel", { defaultValue: "Cancel" })}
              </button>
              <button
                type="button"
                data-lcd-primary
                onClick={onCreateDocument}
                disabled={actionBusy === "new_doc"}
                className="rounded-lg bg-[var(--primary)] px-2.5 py-1 text-xs font-semibold text-[var(--primary-foreground)] transition-opacity hover:opacity-90 disabled:opacity-60"
              >
                {actionBusy === "new_doc"
                  ? t("voiceSecretaryCreatingDocument", { defaultValue: "Creating..." })
                  : t("voiceSecretaryCreateDocument", { defaultValue: "Create" })}
              </button>
            </div>
          </div>
        ) : null}
        {children ??
          (documents.length ? (
            documents.map((document) => (
              <VoiceDocumentRow
                key={documentKey(document) || document.title}
                ctx={rowContext}
                document={document}
              />
            ))
          ) : (
            <VoiceDocumentListEmpty t={t} />
          ))}
      </div>
      {footer}
    </aside>
  );
}
