// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { InstallAppSection } from "./InstallAppSection";
import { captureInstallPrompt, resetInstallForTests } from "./install";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  resetInstallForTests();
  vi.stubGlobal("isSecureContext", true);
  captureInstallPrompt(window);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  resetInstallForTests();
  vi.unstubAllGlobals();
});

const section = () => host.querySelector("[data-install-app]") as HTMLElement;
const button = () => host.querySelector("button");

it("offers the browser's prompt and reports a dismissal", async () => {
  act(() => root.render(<InstallAppSection />));
  expect(section().dataset.installApp).toBe("manual");
  expect(button()).toBeNull();

  const prompt = vi.fn().mockResolvedValue(undefined);
  const event = Object.assign(new Event("beforeinstallprompt"), {
    prompt,
    userChoice: Promise.resolve({ outcome: "dismissed" }),
  });
  act(() => {
    window.dispatchEvent(event);
  });
  expect(section().dataset.installApp).toBe("prompt");
  expect(host.textContent).toContain("installApp.state.prompt");

  await act(async () => {
    button()!.click();
  });
  expect(prompt).toHaveBeenCalledTimes(1);
  expect(section().dataset.installApp).toBe("manual");
  expect(host.textContent).toContain("installApp.dismissed");
});

it("explains why a plain http page cannot install", () => {
  vi.stubGlobal("isSecureContext", false);
  act(() => root.render(<InstallAppSection />));
  expect(section().dataset.installApp).toBe("insecure");
  expect(host.textContent).toContain("installApp.state.insecure");
  expect(button()).toBeNull();
});
