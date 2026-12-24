// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { ConnectLanTransport, type ConnectLanStatus } from "./ConnectLanTransport";

const mocks = vi.hoisted(() => ({ request: vi.fn() }));
vi.mock("../../../services/api/base", () => ({ apiJson: mocks.request }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: Record<string, unknown>) =>
      values ? `${key} ${JSON.stringify(values)}` : key,
  }),
}));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const status = (overrides: Partial<ConnectLanStatus> = {}) => ({
  ok: true,
  result: {
    enabled: false,
    port: null,
    port_fixed: false,
    available: true,
    listening: false,
    addresses: [],
    error: null,
    routes: {},
    ...overrides,
  },
});

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  mocks.request.mockReset();
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

async function render() {
  await act(async () => {
    root.render(<ConnectLanTransport />);
  });
}

it("shows a saved off setting and turning it on saves only the enabled flag", async () => {
  mocks.request.mockResolvedValue(status());
  await render();
  const toggle = host.querySelector<HTMLInputElement>("input[type=checkbox], [role=switch]");
  expect(toggle).not.toBeNull();
  expect(host.textContent).toContain("account.connect.lan.title");
  expect(host.querySelector("[role=status]")).toBeNull();

  mocks.request.mockReset();
  mocks.request
    .mockResolvedValueOnce({ ok: true, result: { configured: true } })
    .mockResolvedValue(
      status({
        enabled: true,
        listening: true,
        port: 4100,
        routes: { b: { route: "lan", observed_at: null } },
      }),
    );
  vi.useFakeTimers();
  await act(async () => {
    toggle!.click();
  });
  expect(mocks.request.mock.calls[0][0]).toBe("/api/v1/connect/lan");
  expect(JSON.parse(mocks.request.mock.calls[0][1].body)).toEqual({ enabled: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(3000);
  });
  vi.useRealTimers();
  expect(host.querySelector("[role=status]")?.textContent).toContain('"port":4100,"count":1');
});

it("stays hidden when this process has no LAN endpoint", async () => {
  mocks.request.mockResolvedValue(status({ available: false }));
  await render();
  expect(host.querySelector("[data-testid=connect-lan-transport]")).toBeNull();
});

it("shows a listener failure", async () => {
  mocks.request.mockResolvedValue(status({ enabled: true, error: "address in use" }));
  await render();
  expect(host.querySelector("[role=status]")?.textContent).toContain("address in use");
});
