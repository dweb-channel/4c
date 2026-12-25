import { useTranslation } from "react-i18next";
import {
  RUNTIME_INFO,
  normalizeRuntimeModeForRuntime,
  supportsStructuredMode,
  type RuntimeMode,
} from "../../types";
import { SelectCombobox } from "../SelectCombobox";
import { useGroupStore } from "../../stores";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { ANTIGRAVITY_ACP_LOGIN } from "../../utils/commandError";
import { CommandWords } from "../CommandWords";

export function AcpRuntimeMode({
  runtime,
  value,
  onChange,
  disabled,
}: {
  runtime: string;
  value: RuntimeMode;
  onChange(value: RuntimeMode): void;
  disabled?: boolean;
}) {
  const { t } = useTranslation("actors");
  const runtimeName = runtime;
  const info = useGroupStore((s) => s.runtimes.find((item) => item.name === runtimeName));
  const status = useGroupStore((s) => s.runtimeDetectionStatus);
  const isStructuredFamily = supportsStructuredMode(runtime);
  const altMode: RuntimeMode = isStructuredFamily ? "structured" : "acp";
  const normalizedValue = normalizeRuntimeModeForRuntime(runtime, value);
  const runtimeLabel = RUNTIME_INFO[runtime]?.label || runtime;
  const labelText = isStructuredFamily
    ? t("structuredMode.label", { runtime: runtimeLabel })
    : t("acpMode.label", { runtime: runtimeLabel });

  return (
    <div className="mt-3 space-y-2" data-runtime-mode-selector={altMode}>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {labelText}
      </label>
      <SelectCombobox
        className="w-full min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-xl border px-4 py-2.5 text-sm glass-input text-[var(--color-text-primary)] [&>span]:whitespace-normal"
        contentClassName="[&_[role=option]_.truncate]:whitespace-normal"
        value={normalizedValue}
        onChange={(mode) => onChange(normalizeRuntimeModeForRuntime(runtime, mode as RuntimeMode))}
        disabled={disabled}
        ariaLabel={labelText}
        items={[
          {
            value: "default",
            label: t("antigravityMode.tui"),
            description: t(`runtimeDetection.${runtimeDetectionKey(runtime, info, status)}`),
          },
          {
            value: altMode,
            label: isStructuredFamily ? t("structuredMode.option") : t("antigravityMode.acp"),
            description: t(
              `runtimeDetection.${runtimeDetectionKey(runtime, info, status, altMode)}`,
            ),
          },
        ]}
      />
      {normalizedValue === "acp" && (
        <p className="text-xs leading-5 text-[var(--color-text-muted)]">
          {t(runtime === "antigravity" ? "antigravityMode.hint" : "acpMode.hint")}
          {runtime === "antigravity" && (
            <>
              <br />
              <code>
                <CommandWords command={ANTIGRAVITY_ACP_LOGIN} />
              </code>
            </>
          )}
        </p>
      )}
      {normalizedValue === "structured" && (
        <p className="text-xs leading-5 text-[var(--color-text-muted)]">
          {t("structuredMode.hint")}
        </p>
      )}
    </div>
  );
}
