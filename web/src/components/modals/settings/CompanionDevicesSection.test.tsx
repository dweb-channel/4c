// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { CompanionDevicesSection } from "./CompanionDevicesSection";
import { RelaySettingsSection } from "./RelaySettingsSection";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  createPairing: vi.fn(),
  revoke: vi.fn(),
  fetchRelay: vi.fn(),
  updateRelay: vi.fn(),
}));

vi.mock("../../../services/api/companion", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/api/companion")>()),
  fetchCompanionDevices: mocks.list,
  createCompanionPairing: mocks.createPairing,
  revokeCompanionDevice: mocks.revoke,
  fetchRelaySettings: mocks.fetchRelay,
  updateRelaySettings: mocks.updateRelay,
}));

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.list.mockReset();
  mocks.createPairing.mockReset();
  mocks.revoke.mockReset();
  mocks.fetchRelay.mockReset();
  mocks.updateRelay.mockReset();
});

afterEach(() => vi.useRealTimers());

it("renders QR SVG on pairing, clears credential when closed, and revokes paired devices", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  mocks.list.mockResolvedValueOnce({
    ok: true,
    result: {
      devices: [
        {
          device_id: "dev_1",
          device_name: "iPhone 16",
          public_key: "pk_1",
          scopes: ["read", "reply", "approve"],
          allowed_groups: [],
          paired_at: "2026-12-25T09:00:00Z",
        },
      ],
    },
  });
  mocks.createPairing.mockResolvedValueOnce({
    ok: true,
    result: {
      pairing_id: "pair_0",
      pairing_code: "code_0",
      host_id: "host_1",
      host_public_key: "hpk_1",
      label: "",
      scopes: ["read", "reply", "approve"],
      allowed_groups: [],
      expires_at: new Date(Date.now() + 180_000).toISOString(),
      base_url: "http://127.0.0.1:8848",
      lan_reachable: false,
      qr_payload: "cccc://pair?v=1&id=pair_0&code=code_0",
    },
  });
  mocks.createPairing.mockResolvedValueOnce({
    ok: true,
    result: {
      pairing_id: "pair_1",
      pairing_code: "secret_code",
      host_id: "host_1",
      host_public_key: "hpk_1",
      label: "Pocket",
      scopes: ["read", "reply", "approve"],
      allowed_groups: [],
      expires_at: new Date(Date.now() + 180_000).toISOString(),
      base_url: "https://cccc.example.com",
      lan_reachable: true,
      qr_payload: "cccc://pair?v=1&id=pair_1&code=secret_code",
    },
  });
  mocks.list.mockResolvedValueOnce({
    ok: true,
    result: {
      devices: [
        {
          device_id: "dev_1",
          device_name: "iPhone 16",
          public_key: "pk_1",
          scopes: ["read", "reply", "approve"],
          allowed_groups: [],
          paired_at: "2026-12-25T09:00:00Z",
        },
      ],
    },
  });
  mocks.revoke.mockResolvedValueOnce({
    ok: true,
    result: {
      revoked: true,
      device: {
        device_id: "dev_1",
        device_name: "iPhone 16",
        public_key: "pk_1",
        scopes: ["read", "reply", "approve"],
        allowed_groups: [],
        paired_at: "2026-12-25T09:00:00Z",
        revoked_at: "2026-12-25T10:00:00Z",
      },
      purged_push_devices: 1,
    },
  });
  mocks.list.mockResolvedValueOnce({
    ok: true,
    result: {
      devices: [
        {
          device_id: "dev_1",
          device_name: "iPhone 16",
          public_key: "pk_1",
          scopes: ["read", "reply", "approve"],
          allowed_groups: [],
          paired_at: "2026-12-25T09:00:00Z",
          revoked_at: "2026-12-25T10:00:00Z",
        },
      ],
    },
  });

  try {
    await act(async () =>
      root.render(<CompanionDevicesSection isDark={false} active adminAllowed />),
    );
    expect(host.querySelector('[data-companion-device-row="dev_1"]')?.textContent).toContain(
      "iPhone 16",
    );

    // 打开配对弹窗并生成 QR SVG（默认全选 read/reply/approve）。
    const pairBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.pairNew",
    )!;
    await act(async () => pairBtn.click());
    const dialog = document.body.querySelector("[data-companion-pairing-dialog]")!;
    const generateBtn = [...dialog.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.generateQr",
    )!;
    await act(async () => generateBtn.click());

    expect(mocks.createPairing).toHaveBeenCalledWith({
      label: "",
      scopes: ["read", "reply", "approve"],
      ttl_seconds: 300,
    });
    // lan_reachable=false 时不展示扫不通的二维码，改提示输入外部地址。
    expect(document.body.querySelector("[data-companion-lan-unreachable]")).not.toBeNull();
    expect(document.body.querySelector("[data-companion-qr-svg]")).toBeNull();

    const urlInput = document.body.querySelector<HTMLInputElement>("#companion-external-base-url")!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(urlInput, "https://cccc.example.com");
      urlInput.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const genWithUrlBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.generateWithUrl",
    )!;
    await act(async () => genWithUrlBtn.click());

    expect(mocks.createPairing).toHaveBeenLastCalledWith({
      label: "",
      scopes: ["read", "reply", "approve"],
      ttl_seconds: 300,
      base_url: "https://cccc.example.com",
    });
    expect(document.body.querySelector("[data-companion-qr-svg]")).not.toBeNull();
    expect(document.body.querySelector("[data-companion-qr-base-url]")?.textContent).toContain(
      "https://cccc.example.com",
    );

    // 关闭弹窗后立即清除内存中的 QR 会话，再打开回到初始配置表。
    const doneBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.done",
    )!;
    await act(async () => doneBtn.click());
    expect(document.body.querySelector("[data-companion-pairing-dialog]")).toBeNull();

    await act(async () => pairBtn.click());
    expect(document.body.querySelector("[data-companion-qr-svg]")).toBeNull();
    const cancelBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "common:cancel",
    )!;
    await act(async () => cancelBtn.click());

    // 撤销已有设备（二次确认）。
    const revokeBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.revoke",
    )!;
    await act(async () => revokeBtn.click());
    const confirmBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.confirmRevoke",
    )!;
    await act(async () => confirmBtn.click());
    expect(mocks.revoke).toHaveBeenCalledWith("dev_1");
    expect(host.textContent).toContain("webAccess.companion.statusRevoked");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("drops a late pairing response after closing the dialog so it never leaks on reopen", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  mocks.list.mockResolvedValue({ ok: true, result: { devices: [] } });
  let resolvePairing!: (value: unknown) => void;
  mocks.createPairing.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolvePairing = resolve;
      }),
  );

  try {
    await act(async () =>
      root.render(<CompanionDevicesSection isDark={true} active={true} adminAllowed={true} />),
    );
    const pairBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.pairNew",
    )!;
    await act(async () => pairBtn.click());
    const generateBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.generateQr",
    )!;
    await act(async () => generateBtn.click());

    // 生成请求仍在途时关闭弹窗。
    const cancelBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "common:cancel",
    )!;
    await act(async () => cancelBtn.click());
    expect(document.body.querySelector("[data-companion-pairing-dialog]")).toBeNull();

    // 迟到的配对响应返回后必须被丢弃，重开弹窗仍回到初始表单而非泄露旧二维码。
    await act(async () => {
      resolvePairing({
        ok: true,
        result: {
          pairing_id: "pair_late",
          pairing_code: "LATE99",
          host_id: "host_1",
          host_public_key: "pk_host",
          label: "",
          scopes: ["read", "reply", "approve"],
          allowed_groups: [],
          expires_at: "2099-01-01T00:05:00Z",
          base_url: "https://cccc.example.com",
          lan_reachable: true,
          qr_payload: "cccc://pair?code=LATE99",
        },
      });
    });

    await act(async () => pairBtn.click());
    expect(document.body.querySelector("[data-companion-qr-svg]")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("renders QR code directly for relay-only pairing when lan_reachable is false", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  mocks.list.mockResolvedValue({ ok: true, result: { devices: [] } });
  mocks.createPairing.mockResolvedValueOnce({
    ok: true,
    result: {
      pairing_id: "pair_relay",
      pairing_code: "RLY888",
      host_id: "host_1",
      host_public_key: "pk_host",
      label: "",
      scopes: ["read", "reply", "approve"],
      allowed_groups: [],
      expires_at: "2099-01-01T00:05:00Z",
      base_url: "http://127.0.0.1:8848",
      lan_reachable: false,
      relay_url: "https://relay.example.com",
      host_e2ee_public_key: "x25519_pk",
      relay_reachable: true,
      qr_payload: "cccc://pair?code=RLY888&relay=https%3A%2F%2Frelay.example.com",
    },
  });

  try {
    await act(async () =>
      root.render(<CompanionDevicesSection isDark={true} active={true} adminAllowed={true} />),
    );
    const pairBtn = [...host.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.pairNew",
    )!;
    await act(async () => pairBtn.click());
    const generateBtn = [...document.body.querySelectorAll("button")].find(
      (btn) => btn.textContent === "webAccess.companion.generateQr",
    )!;
    await act(async () => generateBtn.click());

    // lan_reachable=false 但 relay_reachable=true 时直接出码，不拦 localhost。
    expect(document.body.querySelector("[data-companion-lan-unreachable]")).toBeNull();
    expect(document.body.querySelector("[data-companion-qr-svg]")).not.toBeNull();
    const routeEl = document.body.querySelector('[data-companion-qr-route="relay-only"]');
    expect(routeEl?.textContent).toContain("webAccess.companion.relayOnlyRoute");
    expect(routeEl?.textContent).toContain("https://relay.example.com");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("saves remote relay settings without echoing auth_token and supports clearing token", async () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  mocks.fetchRelay.mockResolvedValueOnce({
    ok: true,
    result: {
      enabled: false,
      relay_url: "",
      e2ee_enabled: true,
      host_e2ee_public_key: "x25519_pub",
      e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
      auth_token_configured: false,
      connected: false,
    },
  });
  mocks.updateRelay
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: true,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: true,
        connected: true,
      },
    })
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: true,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: false,
        connected: true,
      },
    });

  const setInput = (input: HTMLInputElement, value: string) => {
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };

  try {
    await act(async () =>
      root.render(<RelaySettingsSection isDark={true} active={true} adminAllowed={true} />),
    );
    expect(host.querySelector("[data-relay-fingerprint]")?.textContent).toBe("A1B2-C3D4-E5F6-7890");
    expect(host.querySelector('[data-relay-status="off"]')).not.toBeNull();

    const toggle = host.querySelector<HTMLInputElement>("[data-relay-enable-switch]")!;
    await act(async () => toggle.click());

    const urlInput = host.querySelector<HTMLInputElement>("#relay-server-url")!;
    const tokenInput = host.querySelector<HTMLInputElement>("#relay-auth-token")!;
    await act(async () => {
      setInput(urlInput, "https://relay.example.com");
      setInput(tokenInput, "demo-relay-secret");
    });

    const saveBtn = host.querySelector<HTMLButtonElement>("[data-relay-save]")!;
    await act(async () => saveBtn.click());
    expect(mocks.updateRelay).toHaveBeenNthCalledWith(1, {
      enabled: true,
      relay_url: "https://relay.example.com",
      e2ee_enabled: true,
      auth_token: "demo-relay-secret",
    });
    // 保存后口令输入框立即清空，不回显明文。
    expect(host.querySelector<HTMLInputElement>("#relay-auth-token")?.value).toBe("");
    expect(host.querySelector('[data-relay-status="connected"]')).not.toBeNull();

    // 点击清除口令并保存，传 clear_auth_token: true。
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-relay-clear-token]")!.click(),
    );
    await act(async () => host.querySelector<HTMLButtonElement>("[data-relay-save]")!.click());
    expect(mocks.updateRelay).toHaveBeenNthCalledWith(2, {
      enabled: true,
      relay_url: "https://relay.example.com",
      e2ee_enabled: true,
      clear_auth_token: true,
    });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("polls relay status until connected without overwriting edits and collapses when disabled", async () => {
  vi.useFakeTimers();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  mocks.fetchRelay
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: false,
        relay_url: "",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: false,
        connected: false,
      },
    })
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: true,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: false,
        connected: true,
      },
    });
  mocks.updateRelay
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: true,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: false,
        connected: false,
      },
    })
    .mockResolvedValueOnce({
      ok: true,
      result: {
        enabled: false,
        relay_url: "https://relay.example.com",
        e2ee_enabled: true,
        host_e2ee_public_key: "x25519_pub",
        e2ee_fingerprint: "A1B2-C3D4-E5F6-7890",
        auth_token_configured: false,
        connected: false,
      },
    });

  const setInput = (input: HTMLInputElement, value: string) => {
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };

  try {
    await act(async () =>
      root.render(<RelaySettingsSection isDark={true} active={true} adminAllowed={true} />),
    );
    await act(async () =>
      host.querySelector<HTMLInputElement>("[data-relay-enable-switch]")!.click(),
    );
    await act(async () =>
      setInput(
        host.querySelector<HTMLInputElement>("#relay-server-url")!,
        "https://relay.example.com",
      ),
    );
    await act(async () => host.querySelector<HTMLButtonElement>("[data-relay-save]")!.click());
    expect(host.querySelector('[data-relay-status="disconnected"]')).not.toBeNull();

    // 用户继续在输入框键入草稿时，轮询变为 connected=true 绝不覆盖输入。
    await act(async () =>
      setInput(host.querySelector<HTMLInputElement>("#relay-auth-token")!, "in-progress-token"),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(500);
    });
    expect(host.querySelector('[data-relay-status="connected"]')).not.toBeNull();
    expect(host.querySelector<HTMLInputElement>("#relay-auth-token")?.value).toBe(
      "in-progress-token",
    );

    // 关闭开关并保存后，即使留有旧 relay_url 也平滑折叠回 off 态。
    await act(async () =>
      host.querySelector<HTMLInputElement>("[data-relay-enable-switch]")!.click(),
    );
    await act(async () => host.querySelector<HTMLButtonElement>("[data-relay-save]")!.click());
    expect(host.querySelector('[data-relay-status="off"]')).not.toBeNull();
    expect(host.querySelector("#relay-server-url")?.closest("[inert]")).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
