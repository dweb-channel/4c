import type { GroupState } from "../../stores/groupStoreTypes";
import { RUNTIME_INFO, SUPPORTED_RUNTIMES, isRetiredRuntime, type RuntimeInfo } from "../../types";
import { runtimeCatalogCategory } from "../../utils/runtimeCapabilities";
import { runtimeDetectionKey } from "../../utils/runtimeDetection";
import { detectsModesSeparately } from "../../utils/runtimeModes";

/**
 * Options for the runtime picker: detected built-ins first, then available ACP plugin, then Custom, then the not-detected group.
 * ACP Plugin is hidden unless a usable local plugin is detected (or it is the currently edited value), so choices shown are ready to use.
 * A retired current value comes first and cannot be chosen again, so the picker never shows blank.
 */
export function runtimeSelectorItems({
  value,
  runtimes,
  status,
  allowedRuntimes,
  allowUndetected,
  notDetectedGroup,
  detectionLabel,
}: {
  value?: string;
  runtimes: readonly RuntimeInfo[];
  status: GroupState["runtimeDetectionStatus"];
  allowedRuntimes?: readonly string[];
  allowUndetected: boolean;
  notDetectedGroup: string;
  detectionLabel: (key: string) => string;
}) {
  const items = SUPPORTED_RUNTIMES.filter((runtime) => {
    if (allowedRuntimes && !allowedRuntimes.includes(runtime)) return false;
    const info = runtimes.find((item) => item.name === runtime);
    // 本机无可用 ACP 插件时直接隐藏该入口，仅保留当前正在编辑的旧 acp_plugin 成员避免回显空白。
    if (runtimeCatalogCategory(runtime, info) === "plugin") {
      return Boolean(info?.available) || value === runtime;
    }
    return true;
  })
    .map((runtime) => {
      const info = runtimes.find((item) => item.name === runtime);
      const isPlugin = runtimeCatalogCategory(runtime, info) === "plugin";
      const key = runtimeDetectionKey(runtime, info, status);
      const acp = detectsModesSeparately(runtime)
        ? runtimeDetectionKey(runtime, info, status, "acp")
        : null;
      const missing = isPlugin
        ? !info?.available
        : key === "missing" && (acp === null || acp === "missing");
      const description =
        acp !== null
          ? `TUI: ${detectionLabel(key)} · ACP: ${detectionLabel(acp)}`
          : key === "failed" || key === "unknown"
            ? detectionLabel(key)
            : undefined;
      return {
        value: runtime,
        label:
          runtime === "pi"
            ? `${RUNTIME_INFO[runtime].label} (RPC)`
            : RUNTIME_INFO[runtime]?.label || runtime,
        description,
        group: missing && !isPlugin ? notDetectedGroup : undefined,
        disabled: !allowUndetected && missing && value !== runtime,
        isPlugin,
      };
    })
    .sort(
      (left, right) =>
        Number(Boolean(left.group)) - Number(Boolean(right.group)) ||
        Number(left.value === "custom") - Number(right.value === "custom") ||
        Number(left.isPlugin) - Number(right.isPlugin) ||
        left.label.localeCompare(right.label, undefined, { sensitivity: "base" }),
    )
    .map(({ isPlugin: _isPlugin, ...item }) => item);
  if (!value || !isRetiredRuntime(value)) return items;
  return [
    {
      value,
      label: RUNTIME_INFO[value]?.label || value,
      description: detectionLabel("retiredOption"),
      group: undefined,
      disabled: true,
    },
    ...items,
  ];
}
