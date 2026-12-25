import { RUNTIME_INFO, type ActorProfile } from "../../types";
import { runtimeVoiceMode } from "../../utils/runtimeCapabilities";

// Chet and Runtime Profiles share the managed runtime catalog.
export const structuredVoiceRuntimes = [
  "codex",
  "claude",
  "grok",
  "opencode",
  "kilo",
  "pi",
  "antigravity",
  "copilot",
  "devin",
  "kimi",
  "auggie",
  "kiro",
  "hermes",
  "droid",
  "qoder",
  "vibe",
] as const;

export const secretaryRuntimes = structuredVoiceRuntimes.filter((runtime) => runtime !== "vibe");

export function voiceRuntimeUsesAcp(runtime?: string): boolean {
  return runtimeVoiceMode(runtime) === "acp";
}

/**
 * Chet 与语音秘书共用的结构化会话模式规则：优先读取后端 `/api/v1/runtimes` 下发的
 * `voice_mode` 元数据，未下发时回退静态默认（ACP 家族走 `acp`，Claude / Codex 走 `structured`）。
 */
export function voiceRuntimeMode(runtime?: string): "acp" | "structured" | undefined {
  return runtimeVoiceMode(runtime);
}

/** Chet or the Voice Secretary. */
export type StructuredVoiceRole = "chet" | "secretary";

/**
 * Chet runs Hermes Agent as a member's default mode does: managed through the Hermes Gateway, with
 * Hermes's native terminal on the same session. Both roles run every other runtime that has an ACP
 * mode in that mode.
 */
export function chetUsesHermesGateway(runtime: string): boolean {
  return runtime === "hermes";
}

/**
 * Chet accepts a Profile of a runtime with an ACP mode only in that mode, except Grok Build and
 * Hermes Agent: Chet runs those the same way whichever mode the Profile was saved in, and
 * Profiles saved before Grok had a mode choice use the default mode.
 * Claude / Codex Profiles are accepted in either default or structured mode.
 */
export function voiceRoleAcceptsProfileMode(
  profile: Pick<ActorProfile, "runtime" | "runtime_mode">,
): boolean {
  const runtime = String(profile.runtime || "")
    .trim()
    .toLowerCase();
  const expectedMode = voiceRuntimeMode(runtime);
  if (expectedMode === "structured") {
    return (
      !profile.runtime_mode ||
      profile.runtime_mode === "default" ||
      profile.runtime_mode === "structured"
    );
  }
  return (
    expectedMode !== "acp" ||
    profile.runtime_mode === "acp" ||
    runtime === "grok" ||
    chetUsesHermesGateway(runtime)
  );
}

export function structuredVoiceRuntimeLabel(runtime: string, role: StructuredVoiceRole): string {
  const label = RUNTIME_INFO[runtime]?.label || runtime;
  if (role === "chet" && chetUsesHermesGateway(runtime)) return label;
  return voiceRuntimeMode(runtime) === "acp"
    ? `${label} (ACP)`
    : runtime === "pi"
      ? `${label} (RPC)`
      : label;
}
