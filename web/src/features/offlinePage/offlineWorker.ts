// The worker that shows "CCCC is not reachable" instead of the browser's
// error page when an installed app (or a bookmarked tab) opens while the
// server is down. It never caches, so it cannot serve a stale UI.

export const OFFLINE_WORKER_PATH = "/ui/offline-sw.js";
const OFFLINE_WORKER_SCOPE = "/ui/";

export function isOfflineWorkerRegistration(registration: ServiceWorkerRegistration): boolean {
  const scope = new URL(registration.scope);
  if (scope.origin !== window.location.origin || scope.pathname !== OFFLINE_WORKER_SCOPE) {
    return false;
  }
  return [registration.active, registration.installing, registration.waiting].some((worker) => {
    if (!worker) return false;
    try {
      const url = new URL(worker.scriptURL);
      return url.origin === window.location.origin && url.pathname === OFFLINE_WORKER_PATH;
    } catch {
      return false;
    }
  });
}

/** Registers (or refreshes) the worker; failures leave the page as it is. */
export function registerOfflineWorker(container: ServiceWorkerContainer): void {
  if (!window.isSecureContext || typeof container.register !== "function") return;
  void container
    .register(OFFLINE_WORKER_PATH, { scope: OFFLINE_WORKER_SCOPE, updateViaCache: "none" })
    .catch(() => {});
}
