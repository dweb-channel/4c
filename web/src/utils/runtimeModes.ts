import type { RuntimeMode } from "../types";
import { runtimeDefaultMode, type RuntimeCatalogSource } from "./runtimeCapabilities";

/** Qoder and Mistral Vibe use a mode-specific command line, and new members start in ACP mode. */
export function commandChangesWithMode(runtime: string): boolean {
  return runtime === "qoder" || runtime === "vibe";
}

/**
 * New members default to each runtime's headless structured protocol when available:
 * `structured` for Claude / Codex, `acp` for active ACP-capable runtimes, and `default` otherwise.
 */
export function initialRuntimeMode(runtime: string, source?: RuntimeCatalogSource): RuntimeMode {
  return runtimeDefaultMode(runtime, source);
}

/**
 * The daemon checks these two modes separately only for Mistral Vibe, whose ACP mode is its
 * own program, vibe-acp. Every other ACP runtime, Antigravity included, runs one program in
 * both modes and reports one result, so a second state would repeat the first.
 */
export function detectsModesSeparately(runtime: string): boolean {
  return runtime === "vibe";
}

const SETUP_HINT_KEYS: Readonly<Record<string, string>> = {
  qoder: "qoderRuntimeHint",
  vibe: "vibeRuntimeHint",
};

export function runtimeSetupHintKey(runtime: string): string | undefined {
  return SETUP_HINT_KEYS[runtime];
}
