import { useTranslation } from "react-i18next";
import { classNames } from "../../utils/classNames";
import type { RuntimeCategory } from "./runtimeCategory";

export function RuntimeCategoryPicker({
  value,
  current,
  canSwitch,
  choices = current === "web" ? ["managed", "native", "web"] : ["managed", "native"],
  disabled,
  disabledReasons,
  onChange,
}: {
  value: RuntimeCategory;
  current: RuntimeCategory;
  canSwitch: boolean;
  choices?: readonly RuntimeCategory[];
  disabled?: boolean;
  disabledReasons?: Partial<Record<RuntimeCategory, string | undefined>>;
  onChange: (value: RuntimeCategory) => void;
}) {
  const { t } = useTranslation("actors");
  const unavailable = (choice: RuntimeCategory) =>
    !canSwitch && choice !== current && (choice === "native" || current === "native");
  return (
    <div data-actor-choice-panel>
      <div
        className="flex items-center gap-5 border-b border-[var(--glass-border-subtle)]"
        data-actor-choice-row
        role="group"
        aria-label={t("runtimeSwitch.category")}
      >
        {choices.map((choice) => {
          const reason = disabledReasons?.[choice];
          const selected = value === choice;
          return (
            <button
              key={choice}
              type="button"
              aria-pressed={selected}
              data-runtime-category={choice}
              disabled={disabled || unavailable(choice) || Boolean(reason)}
              title={reason || (unavailable(choice) ? t("runtimeSwitch.notAdmin") : undefined)}
              onClick={() => onChange(choice)}
              className={classNames(
                "relative -mb-px min-h-[40px] sm:min-h-[36px] shrink-0 whitespace-nowrap border-b-2 px-0.5 py-2 text-[13px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45 disabled:cursor-not-allowed disabled:opacity-45",
                selected
                  ? "border-[var(--color-text-primary)] font-semibold text-[var(--color-text-primary)]"
                  : "border-transparent font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text-primary)]",
              )}
            >
              <span>{t(`runtimeSwitch.${choice}`)}</span>
            </button>
          );
        })}
      </div>
      {!canSwitch ? (
        <p className="mt-2 text-xs text-[var(--color-text-muted)]">{t("runtimeSwitch.notAdmin")}</p>
      ) : null}
    </div>
  );
}
