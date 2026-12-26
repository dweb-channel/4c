import { isRetiredRuntime, type RuntimeInfo, type RuntimeMode } from "../types";
import type { GroupState } from "../stores/groupStoreTypes";
import { runtimeAlternateMode, runtimeCatalogCategory } from "./runtimeCapabilities";

export function runtimeDetectionKey(
  runtime: string,
  info: RuntimeInfo | undefined,
  status: GroupState["runtimeDetectionStatus"],
  mode: RuntimeMode = "default",
): string {
  if (isRetiredRuntime(runtime)) return "retired";
  const category = runtimeCatalogCategory(runtime, info);
  if (category === "web_model") return "web";
  if (category === "custom") return "custom";
  if (category === "plugin") {
    if (info?.available === true) return "detected";
    if (info?.available === false) return "missing";
    return "custom";
  }
  if (status === "idle" || status === "loading") return "checking";
  if (status === "error") return "failed";
  const altMode = runtimeAlternateMode(runtime, info);
  const available =
    altMode === "acp"
      ? (info?.mode_availability?.[mode] ?? (mode === "default" ? info?.available : undefined))
      : altMode === "structured"
        ? (info?.mode_availability?.[mode] ?? info?.available)
        : info?.available;
  if (available === undefined) return "unknown";
  return available ? "detected" : "missing";
}
