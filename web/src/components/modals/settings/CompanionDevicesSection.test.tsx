// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { CompanionDevicesSection } from "./CompanionDevicesSection";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));

const mocks = vi.hoisted(() => ({ list: vi.fn(), createPairing: vi.fn(), revoke: vi.fn() }));

vi.mock("../../../services/api/companion", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../services/api/companion")>()),
  fetchCompanionDevices: mocks.list,
  createCompanionPairing: mocks.createPairing,
  revokeCompanionDevice: mocks.revoke,
}));

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.list.mockReset();
  mocks.createPairing.mockReset();
  mocks.revoke.mockReset();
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
