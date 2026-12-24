import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { BodyPortal } from "../../components/ui/BodyPortal";
import { useModalA11y } from "../../hooks/useModalA11y";
import { ChetCreateForm } from "./ChetCreateForm";

/** Adds a Chet from the list of them. */
export function ChetCreateDialog({
  isDark,
  defaultRuntime,
  onClose,
  onCreated,
}: {
  isDark: boolean;
  defaultRuntime?: string;
  onClose: () => void;
  onCreated: (id: string) => void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const nameRef = useRef<HTMLInputElement>(null);
  const [saving, setSaving] = useState(false);
  const close = () => {
    if (!saving) onClose();
  };
  const { modalRef } = useModalA11y(true, close, { initialFocusRef: nameRef });
  return (
    <BodyPortal>
      <ModalFrame
        isDark={isDark}
        onClose={close}
        closeDisabled={saving}
        titleId="chet-create-title"
        title={
          <h2
            id="chet-create-title"
            className="text-base font-semibold text-[var(--color-text-primary)]"
          >
            {t("modals:chet.create.title")}
          </h2>
        }
        closeAriaLabel={t("common:close")}
        panelClassName="w-full max-w-md max-h-[100dvh] sm:max-h-[calc(100dvh-8rem)]"
        modalRef={modalRef}
      >
        <ChetCreateForm
          defaultRuntime={defaultRuntime}
          nameRef={nameRef}
          saving={saving}
          onSavingChange={setSaving}
          onCancel={close}
          onCreated={onCreated}
        />
      </ModalFrame>
    </BodyPortal>
  );
}
