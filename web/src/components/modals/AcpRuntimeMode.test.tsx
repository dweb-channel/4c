// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useGroupStore } from "../../stores";
import { normalizeRuntimeModeForRuntime } from "../../types";
import { AcpRuntimeMode } from "./AcpRuntimeMode";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

describe("AcpRuntimeMode unified mode selector", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    useGroupStore.setState({
      runtimes: [
        { name: "claude", display_name: "Claude Code", available: true },
        { name: "codex", display_name: "Codex CLI", available: true },
        { name: "antigravity", display_name: "Antigravity CLI", available: true },
      ],
      runtimeDetectionStatus: "ready",
    });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("renders structured mode without verbose hint copy for Claude Code and Codex", async () => {
    const onChange = vi.fn();
    await act(async () => {
      root.render(<AcpRuntimeMode runtime="claude" value="structured" onChange={onChange} />);
    });

    const wrapper = host.querySelector<HTMLElement>("[data-runtime-mode-selector]")!;
    expect(wrapper.dataset.runtimeModeSelector).toBe("structured");
    expect(host.textContent).toContain("structuredMode.label");
    expect(host.textContent).toContain("structuredMode.option");
    expect(host.textContent).not.toContain("structuredMode.hint");
    expect(host.textContent).not.toContain("antigravityMode.acp");
    expect(host.textContent).not.toContain("acpMode.hint");
  });

  it("keeps ACP mode options without verbose hint copy for ACP-family runtimes such as Antigravity", async () => {
    const onChange = vi.fn();
    await act(async () => {
      root.render(<AcpRuntimeMode runtime="antigravity" value="acp" onChange={onChange} />);
    });

    const wrapper = host.querySelector<HTMLElement>("[data-runtime-mode-selector]")!;
    expect(wrapper.dataset.runtimeModeSelector).toBe("acp");
    expect(host.textContent).toContain("acpMode.label");
    expect(host.textContent).toContain("antigravityMode.acp");
    expect(host.textContent).not.toContain("antigravityMode.hint");
    expect(host.textContent).not.toContain("structuredMode.hint");
    expect(host.querySelector("code")).toBeNull();
  });

  it("normalizes incompatible modes when switching runtimes", () => {
    expect(normalizeRuntimeModeForRuntime("claude", "structured")).toBe("structured");
    expect(normalizeRuntimeModeForRuntime("codex", "structured")).toBe("structured");
    expect(normalizeRuntimeModeForRuntime("claude", "acp")).toBe("default");
    expect(normalizeRuntimeModeForRuntime("antigravity", "structured")).toBe("default");
    expect(normalizeRuntimeModeForRuntime("antigravity", "acp")).toBe("acp");
    expect(normalizeRuntimeModeForRuntime("acp_plugin", "default")).toBe("acp");
    expect(normalizeRuntimeModeForRuntime("opencode", "structured")).toBe("default");
  });
});
