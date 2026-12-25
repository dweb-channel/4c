import { describe, expect, it } from "vitest";
import { runtimeSelectorItems } from "../components/modals/runtimeSelectorModel";
import { supportsRuntimeModeSelection, supportsStructuredMode } from "../types";
import { runtimeDetectionKey } from "./runtimeDetection";
import { commandChangesWithMode, initialRuntimeMode } from "./runtimeModes";

describe("runtimeModes", () => {
  it.each(["qoder", "vibe", "acp_plugin"])(
    "defaults mode-specific or plugin ACP runtime %s to acp mode",
    (runtime) => {
      expect(initialRuntimeMode(runtime)).toBe("acp");
    },
  );

  it.each([
    "antigravity",
    "kimi",
    "claude",
    "codex",
    "opencode",
    "custom",
    "cursor",
    "copilot",
    "hermes",
    "pi",
    "web_model",
  ])("keeps %s in default TUI mode for new members", (runtime) => {
    expect(initialRuntimeMode(runtime)).toBe("default");
  });

  it("only marks qoder and vibe as changing command line with mode", () => {
    expect(commandChangesWithMode("qoder")).toBe(true);
    expect(commandChangesWithMode("vibe")).toBe(true);
    expect(commandChangesWithMode("antigravity")).toBe(false);
    expect(commandChangesWithMode("acp_plugin")).toBe(false);
    expect(commandChangesWithMode("copilot")).toBe(false);
  });

  it("treats acp_plugin as custom/available in detection and selector without Not checked", () => {
    expect(runtimeDetectionKey("acp_plugin", undefined, "ready")).toBe("custom");
    expect(runtimeDetectionKey("acp_plugin", undefined, "ready", "acp")).toBe("custom");

    const items = runtimeSelectorItems({
      value: "acp_plugin",
      runtimes: [],
      status: "ready",
      allowUndetected: false,
      notDetectedGroup: "Not detected",
      detectionLabel: (key) => `label:${key}`,
    });
    const pluginItem = items.find((item) => item.value === "acp_plugin");
    expect(pluginItem).toBeDefined();
    expect(pluginItem?.disabled).toBe(false);
    expect(pluginItem?.group).toBeUndefined();
    expect(pluginItem?.description).toBeUndefined();
  });

  it("exposes structured mode only for Claude Code and Codex and detects it via CLI availability", () => {
    expect(supportsStructuredMode("claude")).toBe(true);
    expect(supportsStructuredMode("codex")).toBe(true);
    expect(supportsStructuredMode("antigravity")).toBe(false);
    expect(supportsStructuredMode("opencode")).toBe(false);
    expect(supportsRuntimeModeSelection("claude")).toBe(true);
    expect(supportsRuntimeModeSelection("codex")).toBe(true);
    expect(supportsRuntimeModeSelection("antigravity")).toBe(true);
    expect(supportsRuntimeModeSelection("opencode")).toBe(false);

    expect(
      runtimeDetectionKey(
        "claude",
        { name: "claude", display_name: "Claude Code", available: true },
        "ready",
        "structured",
      ),
    ).toBe("detected");
    expect(
      runtimeDetectionKey(
        "codex",
        { name: "codex", display_name: "Codex CLI", available: false },
        "ready",
        "structured",
      ),
    ).toBe("missing");
  });
});
