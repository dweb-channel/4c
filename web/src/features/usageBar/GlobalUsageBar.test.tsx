// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { GlobalUsageBar } from "./GlobalUsageBar";
import { resetGlobalUsageLimitsForTests } from "./useGlobalUsageLimits";

const fetchGlobalUsageLimitsMock = vi.fn();

vi.mock("../../services/api/usageLimits", () => ({
  fetchGlobalUsageLimits: (...args: unknown[]) => fetchGlobalUsageLimitsMock(...args),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      typeof opts?.defaultValue === "string" ? opts.defaultValue : key,
    i18n: { language: "en", resolvedLanguage: "en" },
  }),
}));

async function flushMicrotasks() {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await Promise.resolve();
    });
  }
}

describe("GlobalUsageBar", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    resetGlobalUsageLimitsForTests();
    fetchGlobalUsageLimitsMock.mockReset();
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    resetGlobalUsageLimitsForTests();
    host.remove();
  });

  it("渲染 Claude / Antigravity / Codex 最高有效窗口额度并支持手动刷新", async () => {
    const future = new Date(Date.now() + 3_600_000).toISOString();
    fetchGlobalUsageLimitsMock.mockResolvedValueOnce({
      ok: true,
      result: {
        refreshing: false,
        providers: [
          {
            runtime: "claude",
            display_name: "Claude Code",
            refreshable: false,
            usage: {
              source: "claude_statusline",
              updated_at: new Date().toISOString(),
              windows: [
                {
                  id: "five_hour",
                  label_key: "five_hour",
                  used_percent: 2,
                  resets_at: future,
                  reached: false,
                },
                {
                  id: "seven_day",
                  label_key: "seven_day",
                  used_percent: 79,
                  resets_at: future,
                  reached: false,
                },
              ],
            },
            error: null,
          },
          {
            runtime: "antigravity",
            display_name: "Antigravity",
            refreshable: true,
            usage: {
              source: "antigravity_cli",
              updated_at: new Date().toISOString(),
              windows: [
                {
                  id: "gemini_weekly",
                  label_key: "seven_day",
                  display_label: "Gemini · 7d",
                  used_percent: 55.6,
                  resets_at: future,
                  reached: false,
                },
              ],
            },
            error: null,
          },
          {
            runtime: "codex",
            display_name: "Codex",
            refreshable: false,
            usage: {
              source: "codex_app_server",
              updated_at: new Date().toISOString(),
              windows: [
                {
                  id: "seven_day",
                  label_key: "seven_day",
                  used_percent: 0,
                  resets_at: future,
                  reached: false,
                },
              ],
            },
            error: null,
          },
        ],
      },
    });

    await act(async () => {
      root.render(<GlobalUsageBar enabled variant="statusbar" />);
    });
    await flushMicrotasks();

    const bar = host.querySelector('[data-global-usage-bar="statusbar"]');
    expect(bar).not.toBeNull();
    const claudePill = bar?.querySelector('[data-usage-provider="claude"]') as HTMLButtonElement;
    const agyPill = bar?.querySelector('[data-usage-provider="antigravity"]') as HTMLButtonElement;
    expect(claudePill?.textContent).toContain("79%");
    expect(agyPill?.textContent).toContain("56%");
    expect(bar?.querySelector('[data-usage-provider="codex"]')?.textContent).toContain("0%");

    // Claude 为被动读取：弹窗内展示 passive 标识，不渲染刷新按钮。
    await act(async () => {
      claudePill.click();
    });
    const claudeDetails = document.querySelector('[data-usage-provider-details="claude"]');
    expect(claudeDetails?.querySelector("[data-usage-provider-passive]")?.textContent).toBe(
      "usageBar.passive",
    );
    expect(claudeDetails?.querySelector("[data-usage-provider-refresh]")).toBeNull();

    // 状态栏平时不渲染常驻刷新图标，保持克制无感；点开 Antigravity 详情浮层可按需手动刷新。
    expect(bar?.querySelector("[data-global-usage-refresh]")).toBeNull();

    // Antigravity 支持主动刷新：弹窗内保留低调刷新按钮。
    await act(async () => {
      agyPill.click();
    });
    const agyDetails = document.querySelector('[data-usage-provider-details="antigravity"]');
    const providerRefreshBtn = agyDetails?.querySelector(
      "[data-usage-provider-refresh]",
    ) as HTMLButtonElement;
    expect(providerRefreshBtn).not.toBeNull();
    expect(agyDetails?.querySelector("[data-usage-provider-passive]")).toBeNull();

    // 点击详情内刷新触发 refresh=true。
    fetchGlobalUsageLimitsMock.mockResolvedValueOnce({
      ok: true,
      result: {
        refreshing: false,
        providers: [
          {
            runtime: "claude",
            display_name: "Claude Code",
            refreshable: false,
            usage: {
              source: "claude_statusline",
              updated_at: new Date().toISOString(),
              windows: [
                {
                  id: "seven_day",
                  label_key: "seven_day",
                  used_percent: 79,
                  resets_at: future,
                  reached: false,
                },
              ],
            },
            error: null,
          },
        ],
      },
    });
    await act(async () => {
      providerRefreshBtn.click();
    });
    await flushMicrotasks();
    expect(fetchGlobalUsageLimitsMock).toHaveBeenCalledWith(true, expect.any(Object));
    expect(bar?.querySelector("[data-global-usage-refresh]")).toBeNull();
  });

  it("未授权或关闭时不渲染且不发请求", async () => {
    await act(async () => {
      root.render(<GlobalUsageBar enabled={false} variant="statusbar" />);
    });
    await flushMicrotasks();
    expect(fetchGlobalUsageLimitsMock).not.toHaveBeenCalled();
    expect(host.querySelector("[data-global-usage-bar]")).toBeNull();
  });
});
