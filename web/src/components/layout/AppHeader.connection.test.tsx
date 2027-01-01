// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { AppHeader, type AppHeaderProps } from "./AppHeader";
import { useModalStore } from "../../stores/useModalStore";
import { useUIStore } from "../../stores/useUIStore";

vi.mock("../modals/BugReportModal", () => ({ BugReportModal: () => null }));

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
  useModalStore.setState({
    bugReportPrefill: null,
    modals: { ...useModalStore.getState().modals, bugReport: false },
  });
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
  const reportBtn = host.querySelector<HTMLButtonElement>("[data-connection-report-bug]")!;
  expect(reportBtn).not.toBeNull();
  await act(async () => {
    reportBtn.click();
    await Promise.resolve();
    await Promise.resolve();
  });
  expect(useModalStore.getState().modals.bugReport).toBe(true);
  expect(useModalStore.getState().bugReportPrefill?.title).toContain("disconnected");
  expect(useModalStore.getState().bugReportPrefill?.description).toContain("socket");

  // read-only views and connecting state omit the report shortcut
  await act(async () => root.render(<AppHeader {...props} sseStatus="disconnected" webReadOnly />));
  expect(host.querySelector("[data-connection-report-bug]")).toBeNull();
  await act(async () => root.render(<AppHeader {...props} sseStatus="connecting" />));
  expect(host.querySelector("[data-connection-report-bug]")).toBeNull();

  // connected removes the transient pill again
  useUIStore.setState({ sseError: null });
  await act(async () => root.render(<AppHeader {...props} sseStatus="connected" />));
  expect(host.querySelector("[data-connection-state]")).toBeNull();
});

it("shows a minimal non-running pill only when paused or stopped and keeps running clean", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  const onControlGroup = vi.fn();

  // 正常 running 态零噪音。
  await act(async () =>
    root.render(
      <AppHeader
        {...props}
        groupDoc={{ group_id: "g", title: "Demo", state: "active" }}
        selectedGroupRunning={true}
        onControlGroup={onControlGroup}
      />,
    ),
  );
  expect(host.querySelector("[data-group-state-pill]")).toBeNull();

  // paused 态展示克制微胶囊，点击触发 resume。
  await act(async () =>
    root.render(
      <AppHeader
        {...props}
        groupDoc={{ group_id: "g", title: "Demo", state: "paused" }}
        selectedGroupRunning={true}
        onControlGroup={onControlGroup}
      />,
    ),
  );
  const pausedPill = host.querySelector<HTMLButtonElement>('[data-group-state-pill="paused"]')!;
  expect(pausedPill).not.toBeNull();
  expect(pausedPill.textContent).toContain("statusPaused");
  await act(async () => pausedPill.click());
  expect(onControlGroup).toHaveBeenCalledWith("g", "activate");

  // stopped 态点击触发 launch。
  await act(async () =>
    root.render(
      <AppHeader
        {...props}
        groupDoc={{ group_id: "g", title: "Demo", state: "stopped" }}
        selectedGroupRunning={false}
        onControlGroup={onControlGroup}
      />,
    ),
  );
  const stopPill = host.querySelector<HTMLButtonElement>('[data-group-state-pill="stop"]')!;
  expect(stopPill).not.toBeNull();
  await act(async () => stopPill.click());
  expect(onControlGroup).toHaveBeenLastCalledWith("g", "launch");
});
