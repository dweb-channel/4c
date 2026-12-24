import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { BodyPortal } from "../../components/ui/BodyPortal";
import { useModalA11y } from "../../hooks/useModalA11y";
import { CodexVoiceAnalystSettingsFields } from "../codexVoice/CodexVoiceAnalystSettings";
import type { useCodexVoiceAnalystSettings } from "../codexVoice/useCodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { structuredVoiceRuntimeLabel } from "../voice/voiceRuntimeOptions";
import { ChetDeleteSettings, ChetIdentitySettings } from "./ChetIdentitySettings";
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
  onDeleted,
}: {
  isOpen: boolean;
  isDark: boolean;
  form: Form;
  controller: CodexVoiceSessionController;
  status: ChetStatus | null;
  /** Lets the shared form read the saved settings while the dialog is open. */
  onActiveChange: (active: boolean) => void;
  onClose: () => void;
  /** The user removed this Chet; its panel closes too. */
  onDeleted: () => void;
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
      onDeleted={onDeleted}
    />
  );
}

function ChetEditPanel({
  isDark,
  form,
  controller,
  status,
  onClose,
  onDeleted,
}: {
  isDark: boolean;
  form: Form;
  controller: CodexVoiceSessionController;
  status: ChetStatus | null;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const { t } = useTranslation("modals");
  const further = useChetScope();
  const name = useChetName();
  // A save or a Profile being edited holds the dialog, as it held the settings page.
  const [managing, setManaging] = useState(false);
  const [profileEditing, setProfileEditing] = useState(false);
  const held = form.saving || form.profileSaving || profileEditing || managing;
  const close = () => {
    if (held) return;
    form.discard();
    onClose();
  };
  const { modalRef } = useModalA11y(true, close);
  // The status names the running Chet; the session read stands in only for the same session.
  const running =
    status?.runtime ||
    (controller.analyst?.generation === status?.generation ? controller.analyst?.runtime : "");
  return (
    <BodyPortal>
      <ModalFrame
        isDark={isDark}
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
        panelClassName="w-full max-w-2xl max-h-[100dvh] sm:max-h-[calc(100dvh-8rem)]"
        modalRef={modalRef}
      >
        <div
          className="min-h-0 flex-1 space-y-4 overflow-auto px-4 pt-4 sm:px-6 sm:pt-6"
          data-chet-edit
        >
          {running ? (
            <p className="text-sm text-[var(--color-text-secondary)]" data-chet-edit-running>
              {t("chet.edit.running", { runtime: structuredVoiceRuntimeLabel(running, "chet") })}
              {status?.restart_required ? (
                <span className="text-amber-700 dark:text-amber-300" data-status-tone="warning">
                  {" "}
                  {t("chet.edit.restartRequired")}
                </span>
              ) : null}
            </p>
          ) : null}
          {further ? <ChetIdentitySettings chet={further} onBusyChange={setManaging} /> : null}
          <CodexVoiceAnalystSettingsFields
            form={form}
            controller={controller}
            onProfileEditingChange={setProfileEditing}
          >
            {further ? (
              <ChetDeleteSettings chet={further} onBusyChange={setManaging} onDeleted={onDeleted} />
            ) : null}
          </CodexVoiceAnalystSettingsFields>
        </div>
      </ModalFrame>
    </BodyPortal>
  );
}
