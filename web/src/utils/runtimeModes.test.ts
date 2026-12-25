import { describe, expect, it } from "vitest";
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
});
