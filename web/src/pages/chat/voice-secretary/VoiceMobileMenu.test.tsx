// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { VoiceMobileMenu } from "./VoiceMobileMenu";
import type { VoiceSecretaryCaptureMode } from "./voiceSecretaryTypes";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

describe("mobile voice options", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  const onModeChange = vi.fn();
  const onLanguageChange = vi.fn();
  const onPromptAutoRefineChange = vi.fn();
  const onOptimize = vi.fn();
  const onWorkspace = vi.fn();
  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    vi.clearAllMocks();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });
  async function open(
    settingsLocked = false,
    promptAutoRefine = false,
    languageSaving = false,
    disabled = false,
    mode: VoiceSecretaryCaptureMode = "prompt",
    modes: ComponentProps<typeof VoiceMobileMenu>["modes"] = [
      { key: "prompt", label: "Prompt" },
      { key: "document", label: "Document" },
    ],
  ) {
    await act(async () => {
      root.render(
        <VoiceMobileMenu
          disabled={disabled}
          settingsLocked={settingsLocked}
          promptAutoRefine={promptAutoRefine}
          onPromptAutoRefineChange={onPromptAutoRefineChange}
          mode={mode}
          modes={modes}
          onModeChange={onModeChange}
          language="mixed"
          languageDisabled={settingsLocked || languageSaving}
          languages={[
            { value: "mixed", label: "Mixed" },
            { value: "en-US", label: "English" },
          ]}
          onLanguageChange={onLanguageChange}
          optimizeLabel="Optimize"
          optimizeDisabled={false}
          onOptimize={onOptimize}
          workspaceLabel="Workspace"
          onWorkspace={onWorkspace}
        />,
      );
    });
    if (host.querySelector("button")!.getAttribute("aria-expanded") !== "true") {
      await act(async () => host.querySelector("button")!.click());
    }
  }
  function option(text: string) {
    return [...document.querySelectorAll<HTMLButtonElement>(".voice-mobile-menu button")].find(
      (b) => b.textContent === text,
    )!;
  }
  it("changes language through the collapsible language section", async () => {
    await open();
    const langGrid = document.querySelector<HTMLElement>("[data-voice-language-grid]")!;
    expect(
      langGrid.closest<HTMLElement>("[data-smooth-disclosure]")?.dataset.smoothDisclosure,
    ).toBe("closed");
    const langToggle = document.querySelector<HTMLButtonElement>("[data-voice-language-toggle]")!;
    await act(async () => langToggle.click());
    expect(
      langGrid.closest<HTMLElement>("[data-smooth-disclosure]")?.dataset.smoothDisclosure,
    ).toBe("open");
    await act(async () => option("English").click());
    expect(onLanguageChange).toHaveBeenCalledWith("en-US");
  });

  it("renders segmented mode switch, toggles auto-refine switch, and hides optimize when optimizeVisible is false", async () => {
    await act(async () => {
      root.render(
        <VoiceMobileMenu
          disabled={false}
          settingsLocked={false}
          open={true}
          promptAutoRefine={false}
          onPromptAutoRefineChange={onPromptAutoRefineChange}
          mode="prompt"
          modes={[
            { key: "prompt", label: "Prompt" },
            { key: "document", label: "Document" },
          ]}
          onModeChange={onModeChange}
          language="mixed"
          languageDisabled={false}
          languages={[{ value: "mixed", label: "Mixed" }]}
          onLanguageChange={onLanguageChange}
          optimizeLabel="Optimize"
          optimizeDisabled={true}
          optimizeVisible={false}
          onOptimize={onOptimize}
          workspaceLabel="Workspace"
          onWorkspace={onWorkspace}
        />,
      );
    });
    expect(document.querySelector("[data-voice-mode-segmented]")).not.toBeNull();
    expect(document.querySelector("[data-voice-optimize-action]")).toBeNull();

    const refineSwitch = document.querySelector<HTMLButtonElement>(
      "[data-voice-auto-refine-switch]",
    )!;
    expect(refineSwitch.getAttribute("aria-checked")).toBe("false");
    await act(async () => refineSwitch.click());
    expect(onPromptAutoRefineChange).toHaveBeenCalledWith(true);

    const docMode = document.querySelector<HTMLButtonElement>(
      '[data-voice-mode-option="document"]',
    )!;
    await act(async () => docMode.click());
    expect(onModeChange).toHaveBeenCalledWith("document");
  });
  it("closes an open menu when its control becomes unavailable", async () => {
    await open();
    expect(option("Workspace")).toBeDefined();
    await open(false, true, false, true);
    expect(option("Workspace")).toBeUndefined();
    expect(host.querySelector("button")!.disabled).toBe(true);
    expect(onWorkspace).not.toHaveBeenCalled();
    expect(onModeChange).not.toHaveBeenCalled();
  });
  it("supports controlled open state and exposes data-voice-menu-open", async () => {
    const onOpenChange = vi.fn();
    await act(async () => {
      root.render(
        <VoiceMobileMenu
          disabled={false}
          settingsLocked={false}
          open={true}
          onOpenChange={onOpenChange}
          promptAutoRefine={false}
          onPromptAutoRefineChange={onPromptAutoRefineChange}
          mode="prompt"
          modes={[{ key: "prompt", label: "Prompt" }]}
          onModeChange={onModeChange}
          language="mixed"
          languageDisabled={false}
          languages={[{ value: "mixed", label: "Mixed" }]}
          onLanguageChange={onLanguageChange}
          optimizeLabel="Optimize"
          optimizeDisabled={false}
          onOptimize={onOptimize}
          workspaceLabel="Workspace"
          onWorkspace={onWorkspace}
        />,
      );
    });
    expect(host.querySelector(".voice-mobile-only")?.getAttribute("data-voice-menu-open")).toBe(
      "true",
    );
    expect(option("Workspace")).toBeDefined();
    await act(async () => option("Workspace").click());
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onWorkspace).toHaveBeenCalledTimes(1);
  });
});
