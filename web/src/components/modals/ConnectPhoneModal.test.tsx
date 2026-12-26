// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { ConnectPhoneModal } from "./ConnectPhoneModal";
import { buildPairingDeepLink, isValidPhoneReachableUrl } from "./settings/qrMatrixUtils";
import * as companionApi from "../../services/api/companion";
import * as webAccessApi from "../../services/api/webAccess";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "zh" } }),
}));

vi.mock("../../services/api/companion", async () => {
  const actual = await vi.importActual<typeof import("../../services/api/companion")>(
    "../../services/api/companion",
  );
  return {
    ...actual,
    fetchRelaySettings: vi.fn(),
    updateRelaySettings: vi.fn(),
    fetchCompanionDevices: vi.fn(),
    createCompanionPairing: vi.fn(),
    revokeCompanionPairings: vi.fn(),
    revokeCompanionDevice: vi.fn(),
  };
});

vi.mock("../../services/api/webAccess", () => ({
  fetchRemoteAccessState: vi.fn(),
  fetchMembership: vi.fn(),
  updateRemoteAccessConfig: vi.fn(),
  applyRemoteAccess: vi.fn(),
  createAccessToken: vi.fn(),
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

function makePairingSession(
  overrides: Partial<companionApi.PairingSessionResponse> = {},
): companionApi.PairingSessionResponse {
  return {
    pairing_id: "pair-1",
    pairing_code: "123456",
    host_id: "host-1",
    host_public_key: "pk-1",
    label: "",
    scopes: ["read", "reply", "approve"],
    allowed_groups: [],
    expires_at: new Date(Date.now() + 600_000).toISOString(),
    base_url: "http://192.168.1.20:8848",
    lan_reachable: true,
    relay_reachable: false,
    qr_payload: "cccc://pair?code=123456&host=http%3A%2F%2F192.168.1.20%3A8848",
    ...overrides,
  };
}

async function flushMicrotasks() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

describe("ConnectPhoneModal", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
    vi.clearAllMocks();
    vi.mocked(companionApi.fetchCompanionDevices).mockResolvedValue({
      ok: true,
      result: { devices: [] },
    });
    vi.mocked(webAccessApi.fetchMembership).mockResolvedValue({
      ok: true,
      result: { membership: { logged_in: false } },
    });
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("jumps straight to QR scan step when LAN is already reachable and refreshes QR on scope preset change", async () => {
    vi.mocked(webAccessApi.fetchRemoteAccessState).mockResolvedValue({
      ok: true,
      result: {
        remote_access: {
          provider: "manual",
          mode: "lan",
          require_access_token: true,
          enabled: true,
          status: "running",
          endpoint: "http://192.168.1.20:8848",
          diagnostics: { exposure_class: "private", web_host: "0.0.0.0", web_port: 8848 },
        },
      },
    });
    vi.mocked(companionApi.fetchRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: false,
      },
    });
    vi.mocked(companionApi.createCompanionPairing).mockResolvedValue({
      ok: true,
      result: makePairingSession(),
    });

    await act(async () => {
      root.render(<ConnectPhoneModal open isDark={false} onClose={vi.fn()} />);
    });
    await flushMicrotasks();

    const dialog = document.querySelector<HTMLElement>("[data-connect-phone-modal]")!;
    expect(dialog.dataset.connectPhoneView).toBe("scan");
    expect(dialog.querySelector("[data-companion-qr-svg]")).not.toBeNull();
    expect(companionApi.createCompanionPairing).toHaveBeenCalledWith(
      expect.objectContaining({ scopes: ["read", "reply", "approve"], ttl_seconds: 600 }),
    );

    // 切换权限档位为「仅查看」，立即重新请求只读 scopes 二维码
    const readOnlyPreset = dialog.querySelector<HTMLButtonElement>(
      '[data-connect-scope-preset="read"]',
    )!;
    await act(async () => {
      readOnlyPreset.click();
    });
    await flushMicrotasks();
    expect(companionApi.createCompanionPairing).toHaveBeenLastCalledWith(
      expect.objectContaining({ scopes: ["read"] }),
    );
  });

  it("starts at step 1 when host is localhost-only and advances to QR once relay connects", async () => {
    vi.mocked(webAccessApi.fetchRemoteAccessState).mockResolvedValue({
      ok: true,
      result: {
        remote_access: {
          provider: "off",
          mode: "local",
          require_access_token: false,
          enabled: false,
          status: "stopped",
          diagnostics: { exposure_class: "local", web_host: "127.0.0.1", web_port: 8848 },
        },
      },
    });
    vi.mocked(companionApi.fetchRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: false,
      },
    });
    vi.mocked(companionApi.updateRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: true,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: true,
      },
    });
    vi.mocked(companionApi.createCompanionPairing).mockResolvedValue({
      ok: true,
      result: makePairingSession({
        lan_reachable: false,
        relay_reachable: true,
        base_url: null,
        relay_url: "https://relay.example.com",
      }),
    });

    await act(async () => {
      root.render(<ConnectPhoneModal open isDark onClose={vi.fn()} />);
    });
    await flushMicrotasks();

    const dialog = document.querySelector<HTMLElement>("[data-connect-phone-modal]")!;
    expect(dialog.dataset.connectPhoneView).toBe("connect");
    expect(dialog.querySelector("[data-connect-phone-stepper]")).not.toBeNull();
    expect(companionApi.createCompanionPairing).not.toHaveBeenCalled();

    // 切到加密中转、填入地址并点击连接 -> 自动跃迁至第 2 步直出二维码
    await act(async () => {
      dialog.querySelector<HTMLButtonElement>('[data-connect-method="relay"]')!.click();
    });
    const urlInput = dialog.querySelector<HTMLInputElement>(
      'input[aria-label="connectPhone.relayUrlLabel"]',
    )!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(urlInput, "https://relay.example.com");
      urlInput.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => {
      dialog.querySelector<HTMLButtonElement>("[data-connect-relay-submit]")!.click();
    });
    await flushMicrotasks();

    expect(companionApi.updateRelaySettings).toHaveBeenCalledWith({
      enabled: true,
      relay_url: "https://relay.example.com",
    });
    expect(dialog.dataset.connectPhoneView).toBe("scan");
    expect(dialog.querySelector("[data-companion-qr-svg]")).not.toBeNull();
  });

  it("converts JSON qr_payload into an iOS/Android compatible cccc://pair deep link and validates manual URLs", () => {
    const jsonSession = makePairingSession({
      lan_reachable: false,
      relay_reachable: true,
      base_url: "http://127.0.0.1:8848",
      relay_url: "https://relay.example.com",
      host_e2ee_public_key: "e2ee-pub-key",
      qr_payload: JSON.stringify({
        v: 1,
        host_id: "host-1",
        host_public_key: "pk-1",
        pairing_id: "pair-1",
        pairing_code: "123456",
        relay_url: "https://relay.example.com",
        host_e2ee_public_key: "e2ee-pub-key",
        scopes: ["read", "reply"],
        expires_at: "2099-01-01T00:00:00Z",
      }),
    });

    const deepLink = buildPairingDeepLink(jsonSession);
    expect(deepLink.startsWith("cccc://pair?")).toBe(true);
    const params = new URLSearchParams(deepLink.slice("cccc://pair?".length));
    expect(params.get("v")).toBe("1");
    expect(params.get("host_id")).toBe("host-1");
    expect(params.get("host_public_key")).toBe("pk-1");
    expect(params.get("pairing_id")).toBe("pair-1");
    expect(params.get("pairing_code")).toBe("123456");
    expect(params.get("base_url")).toBeNull();
    expect(params.get("relay_url")).toBe("https://relay.example.com");
    expect(params.get("host_e2ee_public_key")).toBe("e2ee-pub-key");
    expect(params.get("scopes")).toBe("read,reply");

    expect(isValidPhoneReachableUrl("http://192.168.1.24:8848")).toBe(true);
    expect(isValidPhoneReachableUrl("https://cccc.example.com")).toBe(true);
    expect(isValidPhoneReachableUrl("http://127.0.0.1:8848")).toBe(false);
    expect(isValidPhoneReachableUrl("http://localhost:8848")).toBe(false);
    expect(isValidPhoneReachableUrl("192.168.1.24:8848")).toBe(false);
  });

  it("auto-detects active Reach public URL and passes it as base_url straight to QR scan", async () => {
    vi.mocked(webAccessApi.fetchRemoteAccessState).mockResolvedValue({
      ok: true,
      result: {
        remote_access: {
          provider: "reach",
          mode: "tailnet_only",
          require_access_token: true,
          enabled: true,
          status: "running",
          endpoint: "https://my-host.reach.example.com",
          config: {
            web_host: "127.0.0.1",
            web_port: 8848,
            web_public_url: "https://my-host.reach.example.com/",
          },
        },
      },
    });
    vi.mocked(webAccessApi.fetchMembership).mockResolvedValue({
      ok: true,
      result: {
        membership: {
          logged_in: true,
          in_reach: true,
          reach_enabled: true,
          reach_status: "online",
          web_url: "https://my-host.reach.example.com",
        },
      },
    });
    vi.mocked(companionApi.fetchRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: false,
      },
    });
    vi.mocked(companionApi.createCompanionPairing).mockResolvedValue({
      ok: true,
      result: makePairingSession({
        base_url: "https://my-host.reach.example.com",
        lan_reachable: true,
      }),
    });

    await act(async () => {
      root.render(<ConnectPhoneModal open isDark onClose={vi.fn()} />);
    });
    await flushMicrotasks();

    const dialog = document.querySelector<HTMLElement>("[data-connect-phone-modal]")!;
    expect(dialog.dataset.connectPhoneView).toBe("scan");
    expect(companionApi.createCompanionPairing).toHaveBeenCalledWith(
      expect.objectContaining({
        base_url: "https://my-host.reach.example.com",
        scopes: ["read", "reply", "approve"],
      }),
    );

    // 切换权限档位时应持续复用自动获取到的 Reach 地址，不会退回 127.0.0.1
    await act(async () => {
      dialog.querySelector<HTMLButtonElement>('[data-connect-scope-preset="reply"]')!.click();
    });
    await flushMicrotasks();
    expect(companionApi.createCompanionPairing).toHaveBeenLastCalledWith(
      expect.objectContaining({
        base_url: "https://my-host.reach.example.com",
        scopes: ["read", "reply"],
      }),
    );
  });

  it("hides conflicting LAN enable button when Reach is active without a detected URL yet", async () => {
    vi.mocked(webAccessApi.fetchRemoteAccessState).mockResolvedValue({
      ok: true,
      result: {
        remote_access: {
          provider: "reach",
          mode: "tailnet_only",
          require_access_token: true,
          enabled: true,
          status: "error",
          endpoint: null,
          config: { web_host: "127.0.0.1", web_port: 8848, web_public_url: null },
        },
      },
    });
    vi.mocked(companionApi.fetchRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: false,
      },
    });

    await act(async () => {
      root.render(<ConnectPhoneModal open isDark onClose={vi.fn()} />);
    });
    await flushMicrotasks();

    const dialog = document.querySelector<HTMLElement>("[data-connect-phone-modal]")!;
    expect(dialog.dataset.connectPhoneView).toBe("connect");
    expect(dialog.querySelector("[data-connect-enable-lan]")).toBeNull();
    expect(dialog.querySelector("[data-connect-reach-active]")).not.toBeNull();
    expect(dialog.querySelector("[data-connect-retry-detect]")).not.toBeNull();
  });

  it("invalidates active pairing sessions on demand and allows refreshing a new QR", async () => {
    vi.mocked(webAccessApi.fetchRemoteAccessState).mockResolvedValue({
      ok: true,
      result: {
        remote_access: {
          provider: "manual",
          mode: "lan",
          require_access_token: true,
          enabled: true,
          status: "running",
          endpoint: "http://192.168.1.20:8848",
          diagnostics: { exposure_class: "private", web_host: "0.0.0.0", web_port: 8848 },
        },
      },
    });
    vi.mocked(companionApi.fetchRelaySettings).mockResolvedValue({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "e2ee-pk",
        e2ee_fingerprint: "ABCD-1234",
        auth_token_configured: false,
        connected: false,
      },
    });
    vi.mocked(companionApi.createCompanionPairing)
      .mockResolvedValueOnce({ ok: true, result: makePairingSession({ pairing_id: "pair-1" }) })
      .mockResolvedValueOnce({ ok: true, result: makePairingSession({ pairing_id: "pair-2" }) });
    vi.mocked(companionApi.revokeCompanionPairings).mockResolvedValue({
      ok: true,
      result: { revoked_count: 1 },
    });

    await act(async () => {
      root.render(<ConnectPhoneModal open isDark onClose={vi.fn()} />);
    });
    await flushMicrotasks();

    const dialog = document.querySelector<HTMLElement>("[data-connect-phone-modal]")!;
    const revokeBtn = dialog.querySelector<HTMLButtonElement>("[data-connect-revoke-qr]");
    expect(revokeBtn).not.toBeNull();

    await act(async () => {
      revokeBtn!.click();
    });
    await flushMicrotasks();

    expect(companionApi.revokeCompanionPairings).toHaveBeenCalledTimes(1);
    expect(dialog.textContent).toContain("connectPhone.qrRevoked");
    expect(dialog.querySelector<HTMLButtonElement>("[data-connect-copy-link]")?.disabled).toBe(
      true,
    );
    expect(dialog.querySelector("[data-connect-revoke-qr]")).toBeNull();

    await act(async () => {
      dialog.querySelector<HTMLButtonElement>("[data-connect-refresh-qr]")!.click();
    });
    await flushMicrotasks();

    expect(companionApi.createCompanionPairing).toHaveBeenCalledTimes(2);
    expect(dialog.querySelector("[data-connect-revoke-qr]")).not.toBeNull();
  });
});
