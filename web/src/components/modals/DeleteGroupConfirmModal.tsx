import { useTranslation } from "react-i18next";
import { useModalA11y } from "../../hooks/useModalA11y";
import type { GroupDeletePreview } from "../../services/api/groups";
import { Button } from "../ui/button";
import { ModalFrame } from "./ModalFrame";

const MAX_VISIBLE_ITEMS = 6;

export interface DeleteGroupConfirmModalProps {
  isOpen: boolean;
  isDark: boolean;
  busy: boolean;
  groupTitle: string;
  preview: GroupDeletePreview | null;
  onConfirmAuto: () => void;
  onConfirmDeleteFolder: () => void;
  onConfirmKeepFolder: () => void;
  onCancel: () => void;
}

export function DeleteGroupConfirmModal({
  isOpen,
  isDark,
  busy,
  groupTitle,
  preview,
  onConfirmAuto,
  onConfirmDeleteFolder,
  onConfirmKeepFolder,
  onCancel,
}: DeleteGroupConfirmModalProps) {
  const { t } = useTranslation("modals");
  const { modalRef } = useModalA11y(isOpen, onCancel);
  if (!isOpen || !preview) return null;

  const items = preview.unsynced_items ?? [];
  const visible = items.slice(0, MAX_VISIBLE_ITEMS);
  const remaining = Math.max(0, (preview.unsynced_total || items.length) - visible.length);
  const safe = preview.safe_to_delete_workspace;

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
      panelClassName="w-full sm:max-w-md sm:mt-20"
      modalRef={modalRef}
      footerActions={
        safe ? (
          <div className="flex w-full justify-end gap-2.5">
            <Button type="button" variant="secondary" onClick={onCancel} disabled={busy}>
              {t("common:cancel")}
            </Button>
            <Button type="button" variant="destructive" onClick={onConfirmAuto} disabled={busy}>
              {t("groupDelete.delete")}
            </Button>
          </div>
        ) : (
          <div className="flex w-full flex-col-reverse gap-2 sm:flex-row sm:items-center sm:justify-end">
            <Button type="button" variant="ghost" onClick={onCancel} disabled={busy}>
              {t("common:cancel")}
            </Button>
            <Button type="button" variant="secondary" onClick={onConfirmKeepFolder} disabled={busy}>
              {t("groupDelete.keepFolder")}
            </Button>
            <Button
              type="button"
              variant="destructive"
              onClick={onConfirmDeleteFolder}
              disabled={busy}
            >
              {t("groupDelete.deleteTogether")}
            </Button>
          </div>
        )
      }
    >
      <div className="space-y-3 bg-[var(--color-bg-primary)] px-6 py-4 text-sm text-[var(--color-text-secondary)]">
        {safe ? (
          <p className="leading-relaxed text-[var(--color-text-primary)]">
            {t("groupDelete.syncedBody", { name: groupTitle })}
          </p>
        ) : (
          <>
            <p className="leading-relaxed text-[var(--color-text-primary)]">
              {preview.owner_reachable
                ? t("groupDelete.unsyncedBody", {
                    name: groupTitle,
                    count: preview.unsynced_total || items.length,
                  })
                : t("groupDelete.ownerOfflineBody", {
                    name: groupTitle,
                    count: preview.unsynced_total || items.length,
                  })}
            </p>
            {visible.length > 0 && (
              <ul className="space-y-1 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-2.5 font-mono text-xs text-[var(--color-text-primary)]">
                {visible.map((item) => (
                  <li key={`${item.kind}:${item.path}`} className="truncate" title={item.path}>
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
        )}
      </div>
    </ModalFrame>
  );
}
