import { Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useModalA11y } from "../../hooks/useModalA11y";
import { previewDeleteGroup, type GroupDeletePreview } from "../../services/api/groups";
import { Button } from "../ui/button";
import { ModalFrame } from "./ModalFrame";
import { freedSpace } from "./groupDataSize";

interface ClearGroupDataDialogProps {
  groupId: string;
  groupTitle: string;
  isDark: boolean;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Mounted per request, so each opening checks the Group again. */
export function ClearGroupDataDialog({
  groupId,
  groupTitle,
  isDark,
  busy,
  onConfirm,
  onCancel,
}: ClearGroupDataDialogProps) {
  const { t, i18n } = useTranslation("modals");
  const [check, setCheck] = useState<"checking" | "failed" | GroupDeletePreview>("checking");
  // The Group is already being replaced; closing now could not stop that.
  const close = () => {
    if (!busy) onCancel();
  };
  const { modalRef } = useModalA11y(true, close);

  useEffect(() => {
    let current = true;
    previewDeleteGroup(groupId).then(
      (response) => current && setCheck(response.ok ? response.result : "failed"),
      () => current && setCheck("failed"),
    );
    return () => {
      current = false;
    };
  }, [groupId]);

  const preview = typeof check === "object" ? check : null;
  const shared = !!preview && (preview.shared_member || preview.is_owner);
  const size = freedSpace(preview, i18n.language);

  return (
    <ModalFrame
      isOpen
      isDark={isDark}
      onClose={close}
      titleId="group-clear-confirm-title"
      title={
        <div className="text-lg font-semibold text-[var(--color-text-primary)]">
          {t("groupClear.title")}
        </div>
      }
      closeAriaLabel={t("common:close")}
      panelClassName="w-full min-w-0 max-w-md self-center overflow-hidden max-sm:mx-4 max-sm:rounded-2xl max-h-[85dvh] sm:max-h-[calc(100dvh-8rem)]"
      modalRef={modalRef}
      footerActions={
        <div className="flex w-full justify-end gap-2.5">
          <Button type="button" variant="secondary" onClick={close} disabled={busy}>
            {t("common:cancel")}
          </Button>
          <Button
            type="button"
            variant="destructive"
            onClick={onConfirm}
            disabled={busy || !preview || shared}
          >
            {busy && <Loader2 aria-hidden="true" size={14} className="animate-spin" />}
            {t(busy ? "groupClear.clearing" : "groupClear.clear")}
          </Button>
        </div>
      }
    >
      <div className="min-w-0 space-y-3 overflow-y-auto px-5 py-4 text-sm leading-relaxed text-[var(--color-text-secondary)] sm:px-6">
        {check === "checking" ? (
          <div className="flex items-center gap-2.5 py-1 text-[var(--color-text-primary)]">
            <Loader2
              aria-hidden="true"
              size={16}
              className="shrink-0 animate-spin text-[var(--color-text-muted)]"
            />
            <span>{t("groupClear.checking")}</span>
          </div>
        ) : !preview || shared ? (
          <p className="text-[var(--color-text-primary)]">
            {t(shared ? "groupClear.sharedBody" : "groupClear.failedBody")}
          </p>
        ) : (
          <>
            <p className="text-[var(--color-text-primary)]">
              {t("groupClear.body", { name: groupTitle })}
            </p>
            <p>
              {t("groupClear.removed")}
              <span className="block">
                {size && t("groupDelete.freedSpace", { size })}
                {t("groupDelete.projectKept")}
              </span>
            </p>
            <p>
              {t("groupClear.kept")}
              <span className="block">{t("groupClear.redo")}</span>
            </p>
          </>
        )}
      </div>
    </ModalFrame>
  );
}
