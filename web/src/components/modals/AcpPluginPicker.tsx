import { useTranslation } from "react-i18next";
import type { AcpPluginSummary } from "../../services/api/acpPlugins";

export interface AcpPluginPickerProps {
  plugins: readonly AcpPluginSummary[];
  loading: boolean;
  value: string;
  disabled?: boolean;
  onChange: (pluginId: string) => void;
}

/**
 * 新建与编辑成员弹窗共用的声明式 ACP 插件选择器（读取 ~/.cccc/acp-plugins/*.yaml）。
 */
export function AcpPluginPicker({
  plugins,
  loading,
  value,
  disabled = false,
  onChange,
}: AcpPluginPickerProps) {
  const { t } = useTranslation("actors");
  const selected = plugins.find((plugin) => plugin.id === value);

  return (
    <div className="mt-3 space-y-1.5" data-acp-plugin-picker>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {t("acpPlugin.label")}
      </label>
      {loading ? (
        <div className="text-xs text-[var(--color-text-tertiary)]">{t("acpPlugin.scanning")}</div>
      ) : plugins.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--color-border-secondary)] px-3 py-2 text-xs text-[var(--color-text-secondary)]">
          {t("acpPlugin.emptyPrefix")} <code>~/.cccc/acp-plugins/</code>{" "}
          {t("acpPlugin.emptySuffix")}
        </div>
      ) : (
        <>
          <select
            className="w-full rounded-xl border px-3 py-2 text-sm glass-input text-[var(--color-text-primary)]"
            value={value}
            disabled={disabled}
            onChange={(event) => onChange(event.target.value)}
            aria-label={t("acpPlugin.label")}
          >
            {plugins.map((plugin) => (
              <option key={plugin.id} value={plugin.id}>
                {plugin.title} ({plugin.id}) · MCP:{plugin.mcp_inject}
                {plugin.available ? "" : ` ${t("acpPlugin.missingCommandTag")}`}
              </option>
            ))}
          </select>
          {selected ? (
            <div className="text-xs text-[var(--color-text-tertiary)]">
              {selected.description ? `${selected.description} · ` : ""}
              {t("acpPlugin.commandLabel")}
              <code>{selected.command.join(" ")}</code>
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}
