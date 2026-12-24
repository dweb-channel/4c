// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import type { Actor, ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { FallbackProfileField } from "./FallbackProfileField";
import { useFallbackWorkspaceTrust } from "./useFallbackWorkspaceTrust";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, params?: Record<string, unknown>) =>
      params ? `${key}:${JSON.stringify(params)}` : key,
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const baseProfile = {
  runner: "pty" as const,
  command: [] as string[],
  submit: "enter" as const,
  env: {} as Record<string, string>,
  revision: 1,
  created_at: "2026-12-24T00:00:00Z",
  updated_at: "2026-12-24T00:00:00Z",
};

const agyProfile: ActorProfile = {
  ...baseProfile,
  id: "p-agy",
  name: "AGY Profile",
  scope: "user",
  owner_id: "u1",
  runtime: "antigravity",
};

function Harness({
  enabled = true,
  groupId = "g1",
  fallbackValue,
  profiles = [agyProfile],
  scopeKey,
  initialTrust,
}: {
  enabled?: boolean;
  groupId?: string;
  fallbackValue: string;
  profiles?: ActorProfile[];
  scopeKey: string;
  initialTrust?: Actor["fallback_workspace_trust"];
}) {
  const trust = useFallbackWorkspaceTrust({
    enabled,
    groupId,
    fallbackValue,
    profiles,
    scopeKey,
    initialTrust,
  });
  return (
    <FallbackProfileField
      value={fallbackValue}
      primaryRuntime="claude"
      profiles={profiles}
      runtimes={[
        { name: "claude", display_name: "Claude Code", available: true },
        { name: "antigravity", display_name: "Antigravity", available: true },
        { name: "codex", display_name: "Codex", available: true },
      ]}
      busy={false}
      workspaceTrust={trust}
      onChange={vi.fn()}
    />
  );
}

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

describe("useFallbackWorkspaceTrust", () => {
  it("shows untrusted notice immediately upon selecting AGY before saving, and updates when directory changes", async () => {
    const trustSpy = vi
      .spyOn(api, "fetchFallbackWorkspaceTrust")
      .mockImplementation(async (_groupId, params) => ({
        ok: true,
        result: {
          group_id: "g1",
          runtime: "antigravity",
          trust:
            params.scopeKey === "scope-trusted"
              ? "trusted"
              : params.scopeKey === "scope-unknown"
                ? "unknown"
                : "untrusted",
        },
      }));

    // 1. 选 AGY（未保存，直接选 runtime:antigravity）-> 立即按当前目录查询并显示提醒
    await act(async () => {
      root.render(<Harness fallbackValue="runtime:antigravity" scopeKey="scope-untrusted" />);
    });
    expect(trustSpy).toHaveBeenCalledWith(
      "g1",
      { runtime: "antigravity", scopeKey: "scope-untrusted" },
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );
    expect(host.querySelector("[data-fallback-agy-untrusted]")?.textContent).toBe(
      "fallback.agyUntrustedHint",
    );

    // 2. 弹窗里切换目录到已信任目录 -> 立即重查并隐藏提醒
    await act(async () => {
      root.render(<Harness fallbackValue="runtime:antigravity" scopeKey="scope-trusted" />);
    });
    expect(trustSpy).toHaveBeenLastCalledWith(
      "g1",
      { runtime: "antigravity", scopeKey: "scope-trusted" },
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );
    expect(host.querySelector("[data-fallback-agy-untrusted]")).toBeNull();

    // 3. 切到 unknown 目录 -> 绝不说成未信任（不显示）
    await act(async () => {
      root.render(<Harness fallbackValue="runtime:antigravity" scopeKey="scope-unknown" />);
    });
    expect(host.querySelector("[data-fallback-agy-untrusted]")).toBeNull();

    // 4. 选已有 AGY Profile -> 附带 profile_id / scope / owner
    await act(async () => {
      root.render(
        <Harness fallbackValue={actorProfileIdentityKey(agyProfile)} scopeKey="scope-untrusted" />,
      );
    });
    expect(trustSpy).toHaveBeenLastCalledWith(
      "g1",
      {
        runtime: "antigravity",
        scopeKey: "scope-untrusted",
        profileId: "p-agy",
        profileScope: "user",
        profileOwner: "u1",
      },
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );
    expect(host.querySelector("[data-fallback-agy-untrusted]")).not.toBeNull();

    // 5. 切回 Codex -> 不再请求且隐藏提醒
    const callsBeforeCodex = trustSpy.mock.calls.length;
    await act(async () => {
      root.render(<Harness fallbackValue="runtime:codex" scopeKey="scope-untrusted" />);
    });
    expect(trustSpy.mock.calls.length).toBe(callsBeforeCodex);
    expect(host.querySelector("[data-fallback-agy-untrusted]")).toBeNull();
  });

  it("ignores stale responses when the user switches directories quickly", async () => {
    let resolveSlow!: (value: api.ApiResponse<api.FallbackWorkspaceTrustResult>) => void;
    const slowPromise = new Promise<api.ApiResponse<api.FallbackWorkspaceTrustResult>>(
      (resolve) => {
        resolveSlow = resolve;
      },
    );
    vi.spyOn(api, "fetchFallbackWorkspaceTrust")
      .mockImplementationOnce(() => slowPromise)
      .mockResolvedValueOnce({
        ok: true,
        result: { group_id: "g1", runtime: "antigravity", trust: "trusted" },
      });

    await act(async () => {
      root.render(<Harness fallbackValue="runtime:antigravity" scopeKey="scope-slow" />);
    });
    await act(async () => {
      root.render(<Harness fallbackValue="runtime:antigravity" scopeKey="scope-fast-trusted" />);
    });
    expect(host.querySelector("[data-fallback-agy-untrusted]")).toBeNull();

    // Slow response for the old directory resolves late -> must not overwrite current trusted state.
    await act(async () => {
      resolveSlow({
        ok: true,
        result: { group_id: "g1", runtime: "antigravity", trust: "untrusted" },
      });
      await slowPromise;
    });
    expect(host.querySelector("[data-fallback-agy-untrusted]")).toBeNull();
  });
});
