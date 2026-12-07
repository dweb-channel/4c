// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vite-plus/test";
import { isOfflineWorkerRegistration, registerOfflineWorker } from "./offlineWorker";

describe("offline worker registration", () => {
  const registration = (scope: string, script: string) =>
    ({
      scope: new URL(scope, window.location.origin).href,
      active: { scriptURL: new URL(script, window.location.origin).href },
      waiting: null,
      installing: null,
    }) as unknown as ServiceWorkerRegistration;

  it("recognizes only its own script in the /ui/ scope", () => {
    expect(isOfflineWorkerRegistration(registration("/ui/", "/ui/offline-sw.js"))).toBe(true);
    expect(isOfflineWorkerRegistration(registration("/ui/", "/ui/sw.js"))).toBe(false);
    expect(isOfflineWorkerRegistration(registration("/ui/push/", "/ui/offline-sw.js"))).toBe(false);
  });

  it("registers in a secure context and stays quiet on failure", async () => {
    const register = vi.fn().mockRejectedValue(new Error("blocked"));
    Object.defineProperty(window, "isSecureContext", { value: true, configurable: true });
    registerOfflineWorker({ register } as unknown as ServiceWorkerContainer);
    expect(register).toHaveBeenCalledWith("/ui/offline-sw.js", {
      scope: "/ui/",
      updateViaCache: "none",
    });
    await Promise.resolve();

    register.mockClear();
    Object.defineProperty(window, "isSecureContext", { value: false, configurable: true });
    registerOfflineWorker({ register } as unknown as ServiceWorkerContainer);
    expect(register).not.toHaveBeenCalled();
  });
});
