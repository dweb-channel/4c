import { useTranslation } from "react-i18next";
import { commandInError } from "../../../utils/commandError";
import { CommandErrorBody } from "../../CommandErrorBody";
import { Button } from "../../ui/button";
import { SettingsNotice } from "../settings/SettingsKit";

export function EditActorFooter({
  secretsError,
  noticeText,
  webSetupRuntime,
  isNativeView,
  isNativeActor,
  managedSwitchDone,
  basicsChanged,
  badgePending,
  hasChanges,
  otherChanges,
  showSaveAndRestart,
  promoteSaveAndRestart,
  applyRunningTarget,
  stagingGrok,
  canSaveBasics,
  nativeNotesMissing,
  actorNotesBusy,
  actorNotesError,
  switchPending,
  managedSwitchBlocked,
  saveDisabled,
  closeDisabled,
  cancelNativeDisabled,
  onOpenSwitchedWebSetup,
  onClose,
  onSaveNativeBasics,
  onSaveFromFooter,
}: {
  secretsError: string;
  noticeText: string;
  webSetupRuntime: string;
  isNativeView: boolean;
  isNativeActor: boolean;
  managedSwitchDone: boolean;
  basicsChanged: boolean;
  badgePending: boolean;
  hasChanges: boolean;
  otherChanges: boolean;
  showSaveAndRestart: boolean;
  promoteSaveAndRestart: boolean;
  applyRunningTarget: boolean;
  stagingGrok: boolean;
  canSaveBasics: boolean;
  nativeNotesMissing: boolean;
  actorNotesBusy: boolean;
  actorNotesError: boolean;
  switchPending: boolean;
  managedSwitchBlocked: boolean;
  saveDisabled: boolean;
  closeDisabled: boolean;
  cancelNativeDisabled: boolean;
  onOpenSwitchedWebSetup: (runtime: string) => void;
  onClose: () => void;
  onSaveNativeBasics: () => void;
  onSaveFromFooter: (restart: boolean) => void;
}) {
  const { t } = useTranslation("actors");
  // A failed save-and-restart can carry an error whose fix is a command, such as the
  // Antigravity ACP login; it gets the same view as in the app's error toast.
  const secretsCommandError = secretsError ? commandInError(secretsError) : null;

  return (
    <>
      {secretsError ? (
        <SettingsNotice tone="error" className="mb-3 break-words">
          {secretsCommandError ? (
            <CommandErrorBody
              key={secretsError}
              error={secretsCommandError}
              original={secretsError}
            />
          ) : (
            secretsError
          )}
        </SettingsNotice>
      ) : null}

      {noticeText ? (
        <div
          className="mb-3 rounded-xl border px-3 py-2 text-xs border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]"
          role="status"
        >
          {noticeText}
        </div>
      ) : null}

      {webSetupRuntime ? (
        <div className="mb-3 flex sm:justify-end">
          <Button
            type="button"
            variant="outline"
            className="w-full sm:w-auto"
            disabled={closeDisabled}
            onClick={() => onOpenSwitchedWebSetup(webSetupRuntime)}
          >
            {t("runtimeSwitch.openWebSetup")}
          </Button>
        </div>
      ) : null}

      {isNativeView ? (
        <div className="flex flex-col-reverse sm:flex-row gap-3 sm:justify-end">
          <Button
            type="button"
            variant="secondary"
            onClick={onClose}
            disabled={cancelNativeDisabled}
          >
            {t(managedSwitchDone ? "common:close" : "common:cancel")}
          </Button>
          <Button
            type="button"
            disabled={
              cancelNativeDisabled ||
              actorNotesBusy ||
              actorNotesError ||
              (isNativeActor && nativeNotesMissing) ||
              switchPending ||
              managedSwitchBlocked ||
              (!isNativeActor && otherChanges) ||
              (basicsChanged && !canSaveBasics)
            }
            onClick={onSaveNativeBasics}
          >
            {t(basicsChanged || badgePending ? "common:save" : "common:done")}
          </Button>
        </div>
      ) : (
        <div className="flex flex-col-reverse sm:flex-row gap-3 sm:justify-end">
          {hasChanges && (
            <Button
              type="button"
              variant="secondary"
              className="w-full sm:w-auto transition-all ease-spring duration-300"
              onClick={onClose}
              disabled={closeDisabled}
            >
              {t("common:cancel")}
            </Button>
          )}
          {promoteSaveAndRestart ? (
            <>
              <Button
                type="button"
                variant="outline"
                className="w-full sm:w-auto font-semibold transition-all ease-spring duration-300"
                onClick={() => onSaveFromFooter(false)}
                disabled={saveDisabled || switchPending || managedSwitchBlocked}
              >
                {t("common:save")}
              </Button>
              <Button
                type="button"
                className="w-full sm:w-auto font-semibold transition-all ease-spring duration-300"
                onClick={() => onSaveFromFooter(true)}
                disabled={saveDisabled || switchPending || managedSwitchBlocked}
              >
                {t("saveAndRestart")}
              </Button>
            </>
          ) : (
            <>
              {showSaveAndRestart && (
                <Button
                  type="button"
                  variant="outline"
                  className="w-full sm:w-auto font-semibold transition-all ease-spring duration-300"
                  onClick={() => onSaveFromFooter(true)}
                  disabled={saveDisabled || switchPending || managedSwitchBlocked}
                >
                  {t("saveAndRestart")}
                </Button>
              )}
              <Button
                type="button"
                className="w-full sm:w-auto font-semibold transition-all ease-spring duration-300"
                onClick={() => (hasChanges ? onSaveFromFooter(false) : onClose())}
                disabled={
                  hasChanges ? saveDisabled || switchPending || managedSwitchBlocked : closeDisabled
                }
              >
                {t(
                  !hasChanges
                    ? "common:done"
                    : applyRunningTarget && !stagingGrok
                      ? "saveAndApply"
                      : "common:save",
                )}
              </Button>
            </>
          )}
        </div>
      )}
    </>
  );
}
