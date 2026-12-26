// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { AppHeader, type AppHeaderProps } from "./AppHeader";
import { useUIStore } from "../../stores/useUIStore";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "en", changeLanguage: vi.fn() },
  }),
}));

const noop = () => {};
const props: AppHeaderProps = {
  theme: "dark",
  textScale: 100,
  onThemeChange: noop,
  onTextScaleChange: noop,
  selectedGroupId: "g",
  groupDoc: { group_id: "g", title: "基础手机调度平台", state: "idle" },
  selectedGroupRunning: true,
  selectedGroupRuntimeStatus: null,
  sseStatus: "connected",
  onOpenSidebar: noop,
  onOpenSearch: noop,
  onOpenContext: noop,
  onOpenSettings: noop,
  canAccessAccount: false,
  onOpenAccount: noop,
  onOpenMobileMenu: noop,
};

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

afterEach(async () => {
  await act(async () => root?.unmount());
  host?.remove();
  useUIStore.setState({ sseError: null });
});

it("shows a compact connection status pill only when reconnecting or disconnected", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);

  await act(async () => root.render(<AppHeader {...props} sseStatus="connected" />));
  expect(host.querySelector("[data-connection-state]")).toBeNull();

  for (const status of ["connecting", "disconnected"] as const) {
    await act(async () => root.render(<AppHeader {...props} sseStatus={status} />));
    const badge = host.querySelector("[data-connection-state]")!;
    expect(badge).toBeTruthy();
    expect(host.querySelectorAll('[role="status"]')).toHaveLength(1);
    expect(badge.getAttribute("data-connection-state")).toBe(status);
    expect(badge.textContent).toContain(status === "connecting" ? "reconnecting" : "disconnected");
  }
});

it("shows which call failed and the retry countdown when disconnected", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  useUIStore.setState({ sseError: { cause: "socket", nextRetryAt: Date.now() + 7000 } });
  await act(async () => root.render(<AppHeader {...props} sseStatus="disconnected" />));
  const badge = host.querySelector("[data-connection-state]")!;
  const label = badge.getAttribute("aria-label") || "";
  expect(label).toContain("disconnected · realtimeSocketUnreachable · retryingIn");
  // connected removes the transient pill again
  useUIStore.setState({ sseError: null });
  await act(async () => root.render(<AppHeader {...props} sseStatus="connected" />));
  expect(host.querySelector("[data-connection-state]")).toBeNull();
});
