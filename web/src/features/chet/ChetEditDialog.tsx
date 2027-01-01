import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { BodyPortal } from "../../components/ui/BodyPortal";
import { useModalA11y } from "../../hooks/useModalA11y";
import { CodexVoiceAnalystSettingsFields } from "../codexVoice/CodexVoiceAnalystSettings";
import type { useCodexVoiceAnalystSettings } from "../codexVoice/useCodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { ChetIdentitySettings } from "./ChetIdentitySettings";
import { useChetName, useChetScope } from "./chetScope";
import type { ChetStatus } from "../../services/api/chet";

type Form = ReturnType<typeof useCodexVoiceAnalystSettings>;

/**
 * Chet's Runtime, edited where Chet is, as a member's settings open from its pane. Closing drops
 * what was not saved, so nothing chosen here waits unseen for a later start.
 */
export function ChetEditDialog({
  isOpen,
  isDark,
  form,
  controller,
  status,
  onActiveChange,
  onClose,
}: {
  isOpen: boolean;
  isDark: boolean;
  form: Form;
  controller: CodexVoiceSessionController;
  status: ChetStatus | null;
  /** Lets the shared form read the saved settings while the dialog is open. */
  onActiveChange: (active: boolean) => void;
  onClose: () => void;
}) {
  useEffect(() => {
    if (!isOpen) return undefined;
    onActiveChange(true);
    return () => onActiveChange(false);
  }, [isOpen, onActiveChange]);
  if (!isOpen) return null;
  return (
    <ChetEditPanel
      isDark={isDark}
      form={form}
      controller={controller}
      status={status}
      onClose={onClose}
    />
  );
}

function ChetEditPanel({
  isDark,
  form,
  controller,
  status,
  onClose,
}: {
  isDark: boolean;
  form: Form;
  controller: CodexVoiceSessionController;
  status: ChetStatus | null;
  onClose: () => void;
}) {
  const { t } = useTranslation("modals");
  const further = useChetScope();
  const name = useChetName();
  // A save or a Profile being edited holds the dialog, as it held the settings page.
  const [managing, setManaging] = useState(false);
  const [profileEditing, setProfileEditing] = useState(false);
  const held =
    form.saving ||
    form.profileSaving ||
    profileEditing ||
    managing ||
    Boolean(form.pendingConfirmation);
  const close = () => {
    if (held) return;
    form.discard();
    onClose();
  };
  const { modalRef } = useModalA11y(true, close, { preserveTerminalKeys: true });
  return (
    <BodyPortal>
      <ModalFrame
        isDark={isDark}
        placement="right"
        onClose={close}
        closeDisabled={held}
        titleId="chet-edit-title"
        title={
          <h2
            id="chet-edit-title"
            className="text-base font-semibold text-[var(--color-text-primary)]"
          >
            {t("chet.edit.title", { name })}
          </h2>
        }
        closeAriaLabel={t("common:close")}
        panelClassName="w-full h-full sm:w-[min(100vw,28rem)] sm:max-w-[28rem]"
        modalRef={modalRef}
      >
        <div
          className="min-h-0 flex-1 space-y-4 overflow-auto px-4 pt-4 sm:px-6 sm:pt-6 [&_[data-settings-save-bar]]:-mx-4 [&_[data-settings-save-bar]]:px-4 sm:[&_[data-settings-save-bar]]:-mx-6 sm:[&_[data-settings-save-bar]]:px-6"
          data-chet-edit
        >
          {status?.restart_required ? (
            <p className="text-sm text-amber-700 dark:text-amber-300" data-status-tone="warning">
              {t("chet.edit.restartRequired")}
            </p>
          ) : null}
          {further ? <ChetIdentitySettings chet={further} onBusyChange={setManaging} /> : null}
          <CodexVoiceAnalystSettingsFields
            form={form}
            controller={controller}
            onProfileEditingChange={setProfileEditing}
            onSaved={onClose}
          />
        </div>
      </ModalFrame>
    </BodyPortal>
  );
}
