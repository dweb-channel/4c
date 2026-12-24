// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vite-plus/test";
import type { ActorProfile, RuntimeInfo } from "../../types";
import {
  encodeFallbackRuntimeValue,
  fallbackDefaultProfileId,
  fallbackEligibleRuntimes,
  findReusableDefaultFallbackProfile,
  parseFallbackRuntimeValue,
  resolveFallbackSelectionRuntime,
  resolveOrCreateDefaultFallbackProfile,
} from "./fallbackDefaultProfile";

const baseProfile = {
  runner: "pty" as const,
  command: [] as string[],
  submit: "enter" as const,
  env: {} as Record<string, string>,
  revision: 1,
  created_at: "2026-12-24T00:00:00Z",
  updated_at: "2026-12-24T00:00:00Z",
};

const runtimes: RuntimeInfo[] = [
  { name: "claude", display_name: "Claude Code", available: true },
  { name: "antigravity", display_name: "Antigravity CLI", available: true },
  { name: "codex", display_name: "Codex CLI", available: false },
  { name: "custom", display_name: "Custom", available: true },
  { name: "web_model", display_name: "ChatGPT Web", available: true },
];

describe("fallbackDefaultProfile", () => {
  it("lists only available managed runtimes different from primary", () => {
    const eligible = fallbackEligibleRuntimes(runtimes, "claude");
    expect(eligible.map((r) => r.name)).toEqual(["antigravity"]);

    expect(parseFallbackRuntimeValue(encodeFallbackRuntimeValue("antigravity"))).toBe(
      "antigravity",
    );
    expect(resolveFallbackSelectionRuntime("runtime:antigravity", [])).toBe("antigravity");
  });

  it("creates a stable-ID default profile on first save, reuses it on retry and for second member without overwriting", async () => {
    const cache = new Map<string, ActorProfile>();
    const saveProfile = vi
      .fn()
      .mockResolvedValue({
        ok: true,
        result: {
          profile: {
            ...baseProfile,
            id: fallbackDefaultProfileId("antigravity"),
            name: "Antigravity CLI",
            scope: "global",
            owner_id: "",
            runtime: "antigravity",
          },
        },
      });
    const fetchSession = vi.fn();

    // 第一次保存：自动创建 fallback-default-antigravity
    const first = await resolveOrCreateDefaultFallbackProfile({
      runtime: "antigravity",
      runtimes,
      profiles: [],
      ensuredCache: cache,
      isWebAdmin: true,
      fetchWebAccessSession: fetchSession,
      saveProfile,
      myProfilesLoginRequiredMessage: "login required",
      createFailedMessage: "create failed",
    });
    expect(first.created).toBe(true);
    expect(first.profile.id).toBe("fallback-default-antigravity");
    expect(saveProfile).toHaveBeenCalledTimes(1);
    expect(saveProfile).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "fallback-default-antigravity",
        name: "Antigravity CLI",
        scope: "global",
        owner_id: "",
        runtime: "antigravity",
      }),
    );

    // 成员保存失败后重试（此时外部 profiles 仍为空，但 cache 命中）：绝不重复创建！
    const retry = await resolveOrCreateDefaultFallbackProfile({
      runtime: "antigravity",
      runtimes,
      profiles: [],
      ensuredCache: cache,
      isWebAdmin: true,
      fetchWebAccessSession: fetchSession,
      saveProfile,
      myProfilesLoginRequiredMessage: "login required",
      createFailedMessage: "create failed",
    });
    expect(retry.created).toBe(false);
    expect(retry.profile.id).toBe("fallback-default-antigravity");
    expect(saveProfile).toHaveBeenCalledTimes(1);

    // 第二个成员（已有用户改过名和命令的 fallback-default-antigravity）：直接复用，绝不覆盖！
    const userModified: ActorProfile = {
      ...baseProfile,
      id: "fallback-default-antigravity",
      name: "我的定制 AGY",
      scope: "global",
      owner_id: "",
      runtime: "antigravity",
      command: ["agy", "--custom-flag"],
      revision: 3,
    };
    const secondMember = await resolveOrCreateDefaultFallbackProfile({
      runtime: "antigravity",
      runtimes,
      profiles: [userModified],
      isWebAdmin: true,
      fetchWebAccessSession: fetchSession,
      saveProfile,
      myProfilesLoginRequiredMessage: "login required",
      createFailedMessage: "create failed",
    });
    expect(secondMember.created).toBe(false);
    expect(secondMember.profile).toEqual(userModified);
    expect(saveProfile).toHaveBeenCalledTimes(1);
  });

  it("never overwrites a default-ID profile whose runtime the user changed, using a suffixed ID instead", async () => {
    const repurposed: ActorProfile = {
      ...baseProfile,
      id: "fallback-default-antigravity",
      name: "Moved to Codex",
      scope: "global",
      owner_id: "",
      runtime: "codex",
    };
    expect(findReusableDefaultFallbackProfile([repurposed], "antigravity")).toBeNull();

    const saveProfile = vi
      .fn()
      .mockResolvedValue({
        ok: true,
        result: {
          profile: {
            ...baseProfile,
            id: "fallback-default-antigravity-2",
            name: "Antigravity CLI",
            scope: "global",
            owner_id: "",
            runtime: "antigravity",
          },
        },
      });
    const res = await resolveOrCreateDefaultFallbackProfile({
      runtime: "antigravity",
      runtimes,
      profiles: [repurposed],
      isWebAdmin: true,
      fetchWebAccessSession: vi.fn(),
      saveProfile,
      myProfilesLoginRequiredMessage: "login required",
      createFailedMessage: "create failed",
    });
    expect(res.created).toBe(true);
    expect(saveProfile).toHaveBeenCalledWith(
      expect.objectContaining({ id: "fallback-default-antigravity-2", runtime: "antigravity" }),
    );
  });

  it("creates in user scope when caller lacks global admin permission", async () => {
    const saveProfile = vi
      .fn()
      .mockResolvedValue({
        ok: true,
        result: {
          profile: {
            ...baseProfile,
            id: "fallback-default-antigravity",
            name: "Antigravity CLI",
            scope: "user",
            owner_id: "alice",
            runtime: "antigravity",
          },
        },
      });
    const fetchSession = vi
      .fn()
      .mockResolvedValue({
        ok: true,
        result: { web_access_session: { user_id: "alice", current_browser_signed_in: true } },
      });

    const res = await resolveOrCreateDefaultFallbackProfile({
      runtime: "antigravity",
      runtimes,
      profiles: [],
      isWebAdmin: false,
      fetchWebAccessSession: fetchSession,
      saveProfile,
      myProfilesLoginRequiredMessage: "login required",
      createFailedMessage: "create failed",
    });
    expect(res.created).toBe(true);
    expect(saveProfile).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "fallback-default-antigravity",
        scope: "user",
        owner_id: "alice",
        runtime: "antigravity",
      }),
    );
  });
});
