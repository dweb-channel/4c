import {
  isRetiredRuntime,
  isWebModelRuntime,
  supportsAcpMode,
  supportsStructuredMode,
  type RuntimeCatalogCategory,
  type RuntimeInfo,
  type RuntimeMode,
} from "../types";

export type RuntimeCatalogSource = RuntimeInfo | readonly RuntimeInfo[] | undefined;

const runtimeCatalog = new Map<string, RuntimeInfo>();

/** 将 `/api/v1/runtimes` 下发的最新元数据同步到轻量只读镜像，供非组件纯函数消费。 */
export function syncRuntimeCatalog(runtimes: readonly RuntimeInfo[]): void {
  runtimeCatalog.clear();
  for (const item of runtimes) {
    if (item?.name) runtimeCatalog.set(item.name, item);
  }
}

export function resolveRuntimeInfo(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): RuntimeInfo | undefined {
  const name = String(runtime || "")
    .trim()
    .toLowerCase();
  if (!name) return undefined;
  if (Array.isArray(source)) {
    const matched = source.find((item) => item.name === name);
    if (matched) return matched;
  } else if (source && !Array.isArray(source)) {
    const info = source as RuntimeInfo;
    if (info.name === name) return info;
  }
  return runtimeCatalog.get(name);
}

/** 优先消费后端 `supported_modes`，冷启动或旧测试夹具未提供时回退到静态默认集合。 */
export function runtimeSupportedModes(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): readonly RuntimeMode[] {
  const info = resolveRuntimeInfo(runtime, source);
  if (info?.supported_modes?.length) return info.supported_modes;
  const name = String(runtime || "")
    .trim()
    .toLowerCase();
  if (name === "acp_plugin") return ["acp"];
  if (supportsAcpMode(name)) return ["default", "acp"];
  if (supportsStructuredMode(name)) return ["default", "structured"];
  return ["default"];
}

/** 是否提供默认模式之外的模式切换项（`supported_modes.length > 1` 且非已退役运行时）。 */
export function runtimeSupportsModeSelection(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): boolean {
  if (isRetiredRuntime(runtime)) return false;
  return runtimeSupportedModes(runtime, source).length > 1;
}

/**
 * 返回可在默认 TUI 之外切换的结构化模式（`"acp"` 或 `"structured"`）；
 * 仅支持单一模式（如 `acp_plugin`、`pi`、`web_model`）时返回 `undefined`。
 */
export function runtimeAlternateMode(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): "acp" | "structured" | undefined {
  const modes = runtimeSupportedModes(runtime, source);
  if (modes.length <= 1) return undefined;
  if (modes.includes("structured")) return "structured";
  if (modes.includes("acp")) return "acp";
  return undefined;
}

/** 按单源能力元数据将模式值规范化，避免切换运行时后携带不合法模式。 */
export function runtimeNormalizedMode(
  runtime: string | null | undefined,
  mode?: RuntimeMode | null,
  source?: RuntimeCatalogSource,
): RuntimeMode {
  const modes = runtimeSupportedModes(runtime, source);
  if (mode && modes.includes(mode)) return mode;
  return modes[0] ?? "default";
}

/** 新建成员时的默认模式：优先读后端 `default_mode`，无元数据时回退静态规则（默认走结构化/ACP）。 */
export function runtimeDefaultMode(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): RuntimeMode {
  const info = resolveRuntimeInfo(runtime, source);
  if (info?.default_mode) return info.default_mode;
  const name = String(runtime || "")
    .trim()
    .toLowerCase();
  if (isRetiredRuntime(name)) return "default";
  if (supportsStructuredMode(name)) return "structured";
  if (supportsAcpMode(name)) return "acp";
  return "default";
}

/**
 * Chet 与语音秘书使用的结构化模式：优先读后端 `voice_mode`；
 * 后端未下发或已退役运行时读取旧配置时回退静态规则。
 */
export function runtimeVoiceMode(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): "acp" | "structured" | undefined {
  const info = resolveRuntimeInfo(runtime, source);
  if (info && info.voice_mode !== undefined) {
    return info.voice_mode === "acp" || info.voice_mode === "structured"
      ? info.voice_mode
      : undefined;
  }
  const name = String(runtime || "")
    .trim()
    .toLowerCase();
  if (name === "acp_plugin") return undefined;
  if (supportsAcpMode(name)) return "acp";
  if (supportsStructuredMode(name)) return "structured";
  return undefined;
}

/** 运行时目录分类：优先读后端 `category`，无元数据时回退静态判断。 */
export function runtimeCatalogCategory(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): RuntimeCatalogCategory {
  const info = resolveRuntimeInfo(runtime, source);
  if (info?.category) return info.category;
  const name = String(runtime || "")
    .trim()
    .toLowerCase();
  if (name === "acp_plugin") return "plugin";
  if (isWebModelRuntime(name)) return "web_model";
  if (name === "custom") return "custom";
  return "cli";
}

/** 判断运行时是否属于 Web Model 分类（优先消费后端 `category === "web_model"`）。 */
export function runtimeIsWebModel(
  runtime: string | null | undefined,
  source?: RuntimeCatalogSource,
): boolean {
  const info = resolveRuntimeInfo(runtime, source);
  if (info?.category) return info.category === "web_model";
  return isWebModelRuntime(runtime ?? undefined);
}
