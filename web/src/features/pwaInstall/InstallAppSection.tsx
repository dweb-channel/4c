import { useState } from "react";
import { useTranslation } from "react-i18next";
import { primaryButtonClass } from "../../components/modals/settings/types";
import { promptInstall } from "./install";
import { useInstallState } from "./useInstallState";

/** "Install as app" in settings: the browser's prompt, or how to add it by hand. */
export function InstallAppSection() {
  const { t } = useTranslation("settings");
  const state = useInstallState();
  const [busy, setBusy] = useState(false);
  const [dismissed, setDismissed] = useState(false);

  const install = async () => {
    if (busy) return;
    setBusy(true);
    setDismissed(false);
    try {
      setDismissed((await promptInstall()) === "dismissed");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section
      className="space-y-3 border-t border-[var(--glass-border-subtle)] pt-4"
      data-install-app={state}
    >
      <h3 className="text-sm font-medium text-[var(--color-text-primary)]">
        {t("installApp.title")}
      </h3>
      <p role="status" className="text-sm text-[var(--color-text-secondary)]">
        {t(`installApp.state.${state}`)}
      </p>
      {state === "prompt" && (
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            className={`${primaryButtonClass()} aria-disabled:cursor-not-allowed aria-disabled:opacity-50`}
            aria-disabled={busy || undefined}
            onClick={() => void install()}
          >
            {t("installApp.install")}
          </button>
        </div>
      )}
      {dismissed && state !== "installed" && state !== "justInstalled" && (
        <p className="text-xs leading-5 text-[var(--color-text-muted)]">
          {t("installApp.dismissed")}
        </p>
      )}
    </section>
  );
}
