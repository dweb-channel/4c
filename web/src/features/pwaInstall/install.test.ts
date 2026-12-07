// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  captureInstallPrompt,
  installState,
  installVersion,
  isAppleMobile,
  promptInstall,
  readInstallState,
  resetInstallForTests,
  subscribeInstall,
  type InstallEnvironment,
} from "./install";

const desktop: InstallEnvironment = {
  secure: true,
  standalone: false,
  userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/131.0",
  maxTouchPoints: 0,
};
const iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15";
const ipadAsMac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15";

function promptEvent(outcome: "accepted" | "dismissed") {
  const event = new Event("beforeinstallprompt") as Event & {
    prompt: ReturnType<typeof vi.fn>;
    userChoice: Promise<{ outcome: string }>;
  };
  event.prompt = vi.fn().mockResolvedValue(undefined);
  event.userChoice = Promise.resolve({ outcome });
  return event;
}

beforeEach(() => resetInstallForTests());
afterEach(() => resetInstallForTests());

it("decides the install state from the environment", () => {
  const none = { hasPrompt: false, justInstalled: false };
  expect(installState({ ...desktop, standalone: true }, none)).toBe("installed");
  expect(installState({ ...desktop, standalone: true, secure: false }, none)).toBe("installed");
  expect(installState(desktop, { hasPrompt: true, justInstalled: true })).toBe("justInstalled");
  expect(installState({ ...desktop, secure: false }, { ...none, hasPrompt: true })).toBe(
    "insecure",
  );
  expect(installState(desktop, { ...none, hasPrompt: true })).toBe("prompt");
  expect(installState({ ...desktop, userAgent: iphone }, none)).toBe("manualIos");
  expect(installState(desktop, none)).toBe("manual");
});

it("recognizes iPadOS that reports itself as a Mac", () => {
  expect(isAppleMobile({ userAgent: iphone, maxTouchPoints: 5 })).toBe(true);
  expect(isAppleMobile({ userAgent: ipadAsMac, maxTouchPoints: 5 })).toBe(true);
  expect(isAppleMobile({ userAgent: ipadAsMac, maxTouchPoints: 0 })).toBe(false);
  expect(isAppleMobile({ userAgent: desktop.userAgent, maxTouchPoints: 0 })).toBe(false);
});

it("keeps the browser prompt, offers it once, and leaves the banner alone", async () => {
  captureInstallPrompt(window);
  const listener = vi.fn();
  const unsubscribe = subscribeInstall(listener);
  expect(readInstallState(desktop)).toBe("manual");

  const event = promptEvent("accepted");
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  expect(listener).toHaveBeenCalled();
  expect(readInstallState(desktop)).toBe("prompt");

  const before = installVersion();
  await expect(promptInstall()).resolves.toBe("accepted");
  expect(event.prompt).toHaveBeenCalledTimes(1);
  expect(installVersion()).toBeGreaterThan(before);
  expect(readInstallState(desktop)).toBe("manual");
  await expect(promptInstall()).resolves.toBe("unavailable");
  unsubscribe();
});

it("reports an install made from this tab", () => {
  captureInstallPrompt(window);
  window.dispatchEvent(promptEvent("accepted"));
  window.dispatchEvent(new Event("appinstalled"));
  expect(readInstallState(desktop)).toBe("justInstalled");
  expect(readInstallState({ ...desktop, standalone: true })).toBe("installed");
});

it("treats a failed prompt as unavailable", async () => {
  captureInstallPrompt(window);
  const event = promptEvent("dismissed");
  event.prompt.mockRejectedValue(new Error("not allowed"));
  window.dispatchEvent(event);
  await expect(promptInstall()).resolves.toBe("unavailable");
});
