// Installing the Web UI as an app (PWA).
//
// Browsers fire `beforeinstallprompt` once, often before React mounts, so the
// event is captured at startup and kept here. The default is not prevented:
// a browser that shows its own install banner keeps doing so, and settings can
// offer the same prompt later from the user's click.

export type InstallState =
  /** Running as the installed app. */
  | "installed"
  /** Installed from this page just now; it still runs in the browser tab. */
  | "justInstalled"
  /** The browser handed us its install prompt. */
  | "prompt"
  /** iPhone/iPad: Share → Add to Home Screen. */
  | "manualIos"
  /** Another browser: its own menu may offer Install / Add to Home screen. */
  | "manual"
  /** Plain http on a non-local address: browsers refuse to install. */
  | "insecure";

interface InstallPromptEvent extends Event {
  prompt(): Promise<unknown>;
  readonly userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

export interface InstallEnvironment {
  secure: boolean;
  standalone: boolean;
  userAgent: string;
  maxTouchPoints: number;
}

let deferred: InstallPromptEvent | null = null;
let justInstalled = false;
let captured = false;
const listeners = new Set<() => void>();
let version = 0;

function emit() {
  version += 1;
  for (const listener of listeners) listener();
}

const STANDALONE_QUERIES = [
  "(display-mode: standalone)",
  "(display-mode: fullscreen)",
  "(display-mode: minimal-ui)",
  "(display-mode: window-controls-overlay)",
];

function standaloneQueries(): MediaQueryList[] {
  if (typeof window.matchMedia !== "function") return [];
  return STANDALONE_QUERIES.map((query) => window.matchMedia(query));
}

export function currentEnvironment(): InstallEnvironment {
  const nav = navigator as Navigator & { standalone?: boolean };
  return {
    secure: window.isSecureContext === true,
    standalone: nav.standalone === true || standaloneQueries().some((query) => query.matches),
    userAgent: nav.userAgent || "",
    maxTouchPoints: nav.maxTouchPoints || 0,
  };
}

/** iPhone, iPod and iPad, including iPadOS that reports itself as a Mac. */
export function isAppleMobile(env: Pick<InstallEnvironment, "userAgent" | "maxTouchPoints">) {
  if (/iPhone|iPad|iPod/i.test(env.userAgent)) return true;
  return /Macintosh/i.test(env.userAgent) && env.maxTouchPoints > 1;
}

export function installState(
  env: InstallEnvironment,
  flags: { hasPrompt: boolean; justInstalled: boolean },
): InstallState {
  if (env.standalone) return "installed";
  if (flags.justInstalled) return "justInstalled";
  if (!env.secure) return "insecure";
  if (flags.hasPrompt) return "prompt";
  if (isAppleMobile(env)) return "manualIos";
  return "manual";
}

/** Call once at startup, before the first render. */
export function captureInstallPrompt(target: Window = window): void {
  if (captured) return;
  captured = true;
  target.addEventListener("beforeinstallprompt", (event) => {
    deferred = event as InstallPromptEvent;
    emit();
  });
  target.addEventListener("appinstalled", () => {
    deferred = null;
    justInstalled = true;
    emit();
  });
  for (const query of standaloneQueries()) {
    query.addEventListener?.("change", emit);
  }
}

export function subscribeInstall(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Changes whenever anything that decides the install state may have changed. */
export function installVersion(): number {
  return version;
}

export function readInstallState(env: InstallEnvironment = currentEnvironment()): InstallState {
  return installState(env, { hasPrompt: deferred !== null, justInstalled });
}

/**
 * Shows the browser's install prompt. It must run from the user's click.
 * The browser allows each prompt once, so it is dropped afterwards.
 */
export async function promptInstall(): Promise<"accepted" | "dismissed" | "unavailable"> {
  const event = deferred;
  if (!event) return "unavailable";
  deferred = null;
  try {
    await event.prompt();
    const { outcome } = await event.userChoice;
    return outcome;
  } catch {
    return "unavailable";
  } finally {
    emit();
  }
}

/** Test hook: forget captured events. */
export function resetInstallForTests(): void {
  deferred = null;
  justInstalled = false;
  captured = false;
  listeners.clear();
  version = 0;
}
