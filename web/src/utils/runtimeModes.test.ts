import { describe, expect, it } from "vitest";
import { runtimeSelectorItems } from "../components/modals/runtimeSelectorModel";
import { supportsRuntimeModeSelection, supportsStructuredMode } from "../types";
import { runtimeDetectionKey } from "./runtimeDetection";
import { commandChangesWithMode, initialRuntimeMode } from "./runtimeModes";

describe("runtimeModes", () => {
  it.each(["claude", "codex"])(
    "defaults structured-capable runtime %s to structured mode",
    (runtime) => {
      expect(initialRuntimeMode(runtime)).toBe("structured");
    },
  );

  it.each(["antigravity", "kimi", "copilot", "hermes", "qoder", "vibe", "acp_plugin"])(
    "defaults active ACP-capable runtime %s to acp mode",
    (runtime) => {
      expect(initialRuntimeMode(runtime)).toBe("acp");
    },
  );

  it.each(["opencode", "custom", "cursor", "pi", "web_model"])(
    "keeps %s in default mode for new members",
    (runtime) => {
      expect(initialRuntimeMode(runtime)).toBe("default");
    },
  );

  it("only marks qoder and vibe as changing command line with mode", () => {
    expect(commandChangesWithMode("qoder")).toBe(true);
    expect(commandChangesWithMode("vibe")).toBe(true);
    expect(commandChangesWithMode("antigravity")).toBe(false);
    expect(commandChangesWithMode("acp_plugin")).toBe(false);
    expect(commandChangesWithMode("copilot")).toBe(false);
  });

  it("hides acp_plugin when no local plugin is available and orders it after built-ins when installed", () => {
    expect(runtimeDetectionKey("acp_plugin", undefined, "ready")).toBe("custom");
    expect(
      runtimeDetectionKey(
        "acp_plugin",
        { name: "acp_plugin", display_name: "ACP Plugin", available: false, category: "plugin" },
        "ready",
        "acp",
      ),
    ).toBe("missing");
    expect(
      runtimeDetectionKey(
        "acp_plugin",
        { name: "acp_plugin", display_name: "ACP Plugin", available: true, category: "plugin" },
        "ready",
        "acp",
      ),
    ).toBe("detected");

    // 本机无可用插件且当前未选中 acp_plugin 时，下拉框不出现该项
    const withoutPlugins = runtimeSelectorItems({
      value: "antigravity",
      runtimes: [
        { name: "antigravity", display_name: "Antigravity CLI", available: true },
        { name: "acp_plugin", display_name: "ACP Plugin", available: false, category: "plugin" },
      ],
      status: "ready",
      allowUndetected: false,
      notDetectedGroup: "Not detected",
      detectionLabel: (key) => `label:${key}`,
    });
    expect(withoutPlugins.find((item) => item.value === "acp_plugin")).toBeUndefined();

    // 编辑已存在的 acp_plugin 成员时保留当前项，避免选择器回显空白
    const editingExistingPlugin = runtimeSelectorItems({
      value: "acp_plugin",
      runtimes: [
        { name: "acp_plugin", display_name: "ACP Plugin", available: false, category: "plugin" },
      ],
      status: "ready",
      allowUndetected: false,
      notDetectedGroup: "Not detected",
      detectionLabel: (key) => `label:${key}`,
    });
    const existingItem = editingExistingPlugin.find((item) => item.value === "acp_plugin");
    expect(existingItem).toBeDefined();
    expect(existingItem?.disabled).toBe(false);

    // 本机有可用插件时显示，并排在内置已检测 CLI 之后、custom 之前
    const withPlugins = runtimeSelectorItems({
      value: "antigravity",
      runtimes: [
        { name: "antigravity", display_name: "Antigravity CLI", available: true },
        { name: "codex", display_name: "Codex CLI", available: true },
        { name: "acp_plugin", display_name: "ACP Plugin", available: true, category: "plugin" },
        { name: "custom", display_name: "Custom", available: true, category: "custom" },
      ],
      status: "ready",
      allowUndetected: false,
      notDetectedGroup: "Not detected",
      detectionLabel: (key) => `label:${key}`,
    });
    const detectedValues = withPlugins.filter((item) => !item.group).map((item) => item.value);
    expect(detectedValues.indexOf("antigravity")).toBeLessThan(
      detectedValues.indexOf("acp_plugin"),
    );
    expect(detectedValues.indexOf("codex")).toBeLessThan(detectedValues.indexOf("acp_plugin"));
    expect(detectedValues.indexOf("acp_plugin")).toBeLessThan(detectedValues.indexOf("custom"));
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
