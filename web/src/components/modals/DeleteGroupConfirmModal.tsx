import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useModalA11y } from "../../hooks/useModalA11y";
import type { GroupDeletePreview } from "../../services/api/groups";
import { Button } from "../ui/button";
import { ModalFrame } from "./ModalFrame";
import { freedSpace } from "./groupDataSize";

const MAX_VISIBLE_ITEMS = 6;

export type DeleteGroupDialogPhase = "checking" | "ready" | "preview_failed";

export interface DeleteGroupConfirmModalProps {
  isOpen: boolean;
  isDark: boolean;
  busy: boolean;
  phase: DeleteGroupDialogPhase;
  groupTitle: string;
  preview: GroupDeletePreview | null;
  onConfirmPlain: () => void;
  onConfirmAuto: () => void;
  onConfirmDeleteFolder: () => void;
  onConfirmKeepFolder: () => void;
  onCancel: () => void;
}

export function DeleteGroupConfirmModal({
  isOpen,
  isDark,
  busy,
  phase,
  groupTitle,
  preview,
  onConfirmPlain,
  onConfirmAuto,
  onConfirmDeleteFolder,
  onConfirmKeepFolder,
  onCancel,
}: DeleteGroupConfirmModalProps) {
  const { t, i18n } = useTranslation("modals");
  const { modalRef } = useModalA11y(isOpen, onCancel);
  if (!isOpen) return null;

  const hasManaged = phase === "ready" && !!preview?.has_managed_workspace;
  const safe = hasManaged && !!preview?.safe_to_delete_workspace;
  const unsynced = hasManaged && !safe;
  const items = preview?.unsynced_items ?? [];
  const visible = items.slice(0, MAX_VISIBLE_ITEMS);
  const remaining = Math.max(0, (preview?.unsynced_total || items.length) - visible.length);

  const size = freedSpace(preview, i18n.language);

  let footerActions: React.ReactNode;
  if (phase === "checking") {
    footerActions = (
      <div className="flex w-full justify-end gap-2.5">
        <Button type="button" variant="secondary" onClick={onCancel}>
          {t("common:cancel")}
        </Button>
        <Button type="button" variant="destructive" disabled>
          {t("groupDelete.delete")}
        </Button>
      </div>
    );
  } else if (phase === "preview_failed") {
    footerActions = (
      <div className="flex w-full justify-end gap-2.5">
        <Button type="button" variant="secondary" onClick={onCancel} disabled={busy}>
          {t("common:cancel")}
        </Button>
        <Button type="button" variant="destructive" onClick={onConfirmKeepFolder} disabled={busy}>
          {t("groupDelete.delete")}
        </Button>
      </div>
    );
  } else if (unsynced) {
    footerActions = (
      <div className="flex w-full flex-col-reverse gap-2 sm:flex-row sm:items-center sm:justify-end">
        <Button
          type="button"
          variant="ghost"
          className="w-full max-sm:min-h-10 sm:w-auto"
          onClick={onCancel}
          disabled={busy}
        >
          {t("common:cancel")}
        </Button>
        <Button
          type="button"
          variant="secondary"
          className="w-full max-sm:min-h-10 sm:w-auto"
          onClick={onConfirmKeepFolder}
          disabled={busy}
        >
          {t("groupDelete.keepFolder")}
        </Button>
        <Button
          type="button"
          variant="destructive"
          className="w-full max-sm:min-h-10 sm:w-auto"
          onClick={onConfirmDeleteFolder}
          disabled={busy}
        >
          {t("groupDelete.deleteTogether")}
        </Button>
      </div>
    );
  } else {
    footerActions = (
      <div className="flex w-full justify-end gap-2.5">
        <Button type="button" variant="secondary" onClick={onCancel} disabled={busy}>
          {t("common:cancel")}
        </Button>
        <Button
          type="button"
          variant="destructive"
          onClick={safe ? onConfirmAuto : onConfirmPlain}
          disabled={busy}
        >
          {t("groupDelete.delete")}
        </Button>
      </div>
    );
  }

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onCancel}
      titleId="group-delete-confirm-title"
      title={
        <div className="text-lg font-semibold text-[var(--color-text-primary)]">
          {t("groupDelete.title")}
        </div>
      }
      closeAriaLabel={t("common:close")}
      panelClassName="w-full min-w-0 max-w-md self-center overflow-hidden max-sm:mx-4 max-sm:rounded-2xl max-h-[85dvh] sm:max-h-[calc(100dvh-8rem)]"
      modalRef={modalRef}
      footerActions={footerActions}
    >
      <div className="min-w-0 space-y-3 overflow-y-auto px-5 py-4 text-sm text-[var(--color-text-secondary)] sm:px-6">
        {phase === "checking" ? (
          <div className="flex items-center gap-2.5 py-1 text-[var(--color-text-primary)]">
            <Loader2
              aria-hidden="true"
              size={16}
              className="shrink-0 animate-spin text-[var(--color-text-muted)]"
            />
            <span>{t("groupDelete.checkingBody", { name: groupTitle })}</span>
          </div>
        ) : phase === "preview_failed" ? (
          <p className="leading-relaxed text-[var(--color-text-primary)]">
            {t("groupDelete.previewFailedBody", { name: groupTitle })}
          </p>
        ) : safe ? (
          <p className="leading-relaxed text-[var(--color-text-primary)]">
            {t("groupDelete.syncedBody", { name: groupTitle })}
          </p>
        ) : unsynced ? (
          <>
            <p className="leading-relaxed text-[var(--color-text-primary)]">
              {preview?.owner_reachable
                ? t("groupDelete.unsyncedBody", {
                    name: groupTitle,
                    count: preview?.unsynced_total || items.length,
                  })
                : t("groupDelete.ownerOfflineBody", {
                    name: groupTitle,
                    count: preview?.unsynced_total || items.length,
                  })}
            </p>
            {visible.length > 0 && (
              <ul className="max-h-52 min-w-0 space-y-1.5 overflow-y-auto rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-2.5 font-mono text-xs text-[var(--color-text-primary)]">
                {visible.map((item) => (
                  <li
                    key={`${item.kind}:${item.path}`}
                    className="min-w-0 truncate"
                    title={item.path}
                  >
                    {item.path}
                  </li>
                ))}
                {remaining > 0 && (
                  <li className="pt-0.5 font-sans text-[var(--color-text-muted)]">
                    {t("groupDelete.moreItems", { count: remaining })}
                  </li>
                )}
              </ul>
            )}
          </>
        ) : (
          <p className="leading-relaxed text-[var(--color-text-primary)]">
            {t("groupDelete.plainBody", { name: groupTitle })}
          </p>
        )}
        {phase !== "checking" && (
          <p className="leading-relaxed">
            {t("groupDelete.dataBody")}
            <span className="block">
              {size && t("groupDelete.freedSpace", { size })}
              {phase === "ready" && !hasManaged && t("groupDelete.projectKept")}
            </span>
          </p>
        )}
      </div>
    </ModalFrame>
  );
}
