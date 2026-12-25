// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import zhActors from "../../i18n/locales/zh/actors.json";
import type { Actor, ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import {
  actorFallbackProfileKey,
  actorHasFallbackProfile,
  actorSupportsFallback,
  describeFallbackHeaderStatus,
  executeActorFallbackSwitch,
  fallbackProfileCandidates,
  fallbackSwitchErrorMessage,
  formatFallbackResetLocalTime,
  hasReachedUsageLimit,
  inferFallbackProfileLabel,
  isActorCurrentlyWorking,
} from "./fallbackSwitch";
import * as switchState from "./runtimeSwitchState";

const t = (key: string, params?: Record<string, unknown>) =>
  params ? `${key}:${JSON.stringify(params)}` : key;

const baseProfile = {
  runner: "pty" as const,
  command: [] as string[],
  submit: "enter" as const,
  env: {} as Record<string, string>,
  revision: 1,
  created_at: "2026-12-24T00:00:00Z",
  updated_at: "2026-12-24T00:00:00Z",
};

const profiles: ActorProfile[] = [
  {
    ...baseProfile,
    id: "p-claude",
    name: "Claude 主力",
    scope: "global",
    owner_id: "",
    runtime: "claude",
  },
  {
    ...baseProfile,
    id: "p-agy",
    name: "AGY 备用",
    scope: "global",
    owner_id: "",
    runtime: "antigravity",
  },
  { ...baseProfile, id: "p-codex", name: "Codex", scope: "user", owner_id: "u1", runtime: "codex" },
  {
    ...baseProfile,
    id: "p-web",
    name: "ChatGPT Web",
    scope: "global",
    owner_id: "",
    runtime: "web_model",
  },
  {
    ...baseProfile,
    id: "p-retired",
    name: "Old",
    scope: "global",
    owner_id: "",
    runtime: "cursor",
  },
];

describe("fallbackSwitch helpers", () => {
  it("filters fallback candidates to managed active runtimes different from primary", () => {
    const forClaude = fallbackProfileCandidates(profiles, "claude");
    expect(forClaude.map((p) => p.id)).toEqual(["p-agy", "p-codex"]);

    const forAgy = fallbackProfileCandidates(profiles, "antigravity");
    expect(forAgy.map((p) => p.id)).toEqual(["p-claude", "p-codex"]);
  });

  it("evaluates actor support, binding key, working state, and usage limit reached", () => {
    expect(actorSupportsFallback({ runtime: "claude" })).toBe(true);
    expect(actorSupportsFallback({ runtime: "web_model" })).toBe(false);
    expect(actorSupportsFallback({ runtime: "claude", external_session_id: "sess-1" })).toBe(false);
    expect(actorSupportsFallback({ runtime: "antigravity", fallback_active: true })).toBe(true);

    expect(actorHasFallbackProfile({ fallback_profile_id: "p-agy" })).toBe(true);
    expect(actorHasFallbackProfile({ fallback_profile_id: "" })).toBe(false);
    expect(
      actorFallbackProfileKey({
        fallback_profile_id: "p-agy",
        fallback_profile_scope: "global",
        fallback_profile_owner: "",
      }),
    ).toBe(actorProfileIdentityKey(profiles[1]));

    expect(isActorCurrentlyWorking({ effective_working_state: "working" })).toBe(true);
    expect(
      isActorCurrentlyWorking({
        running: true,
        effective_working_state: "waiting",
        effective_working_reason: "pty_running_state_unknown",
        terminal_program_status: { state: "working" },
      }),
    ).toBe(true);
    expect(
      isActorCurrentlyWorking({
        running: false,
        effective_working_state: "waiting",
        effective_working_reason: "pty_running_state_unknown",
        terminal_program_status: { state: "working" },
      }),
    ).toBe(false);
    expect(isActorCurrentlyWorking({ effective_working_state: "idle" })).toBe(false);

    expect(
      hasReachedUsageLimit({
        usage_limits: {
          source: "claude_statusline",
          updated_at: "2026-12-24T10:00:00Z",
          windows: [{ id: "five_hour", label_key: "five_hour", used_percent: 100, reached: true }],
        },
      }),
    ).toBe(true);
    expect(
      hasReachedUsageLimit({
        usage_limits: {
          source: "claude_statusline",
          updated_at: "2026-12-24T10:00:00Z",
          windows: [{ id: "five_hour", label_key: "five_hour", used_percent: 65, reached: false }],
        },
      }),
    ).toBe(false);
  });

  it("maps backend fallback error codes to dedicated messages", () => {
    expect(fallbackSwitchErrorMessage({ code: "fallback_not_configured" }, t)).toBe(
      "fallback.errors.notConfigured",
    );
    expect(fallbackSwitchErrorMessage({ code: "fallback_same_runtime" }, t)).toBe(
      "fallback.errors.sameRuntime",
    );
    expect(fallbackSwitchErrorMessage({ code: "fallback_active" }, t)).toBe(
      "fallback.errors.activeReadOnly",
    );
    expect(fallbackSwitchErrorMessage({ code: "fallback_primary_unavailable" }, t)).toBe(
      "fallback.errors.primaryUnavailable",
    );
  });

  it("calls switchActorFallback, refreshes group state, resolves profile name, and formats start errors concisely", async () => {
    const switchSpy = vi
      .spyOn(api, "switchActorFallback")
      .mockResolvedValue({
        ok: true,
        result: { switched: true, fallback_active: true, completion: "done", started: true },
      });
    const getProfileSpy = vi
      .spyOn(api, "getProfile")
      .mockResolvedValue({ ok: true, result: { profile: profiles[1], usage: [] } });
    const refreshSpy = vi
      .spyOn(switchState, "refreshRuntimeSwitchGroup")
      .mockResolvedValue(undefined);

    const actor: Actor = {
      id: "claude-1",
      runtime: "claude",
      fallback_profile_id: "p-agy",
      fallback_profile_scope: "global",
      fallback_profile_owner: "",
    };
    const activated = await executeActorFallbackSwitch({ groupId: "g1", actor, active: true, t });
    expect(switchSpy).toHaveBeenCalledWith("g1", "claude-1", { active: true });
    expect(getProfileSpy).toHaveBeenCalledWith("p-agy", { scope: "global", ownerId: "" });
    expect(refreshSpy).toHaveBeenCalledWith("g1");
    expect(activated).toEqual({
      ok: true,
      notice: 'fallback.switchedToFallbackNamed:{"name":"AGY 备用"}',
    });

    // 若拉取 Profile 名称失败，使用无名文案而不露出内部 ID。
    getProfileSpy.mockResolvedValueOnce({
      ok: false,
      error: { code: "not_found", message: "missing" },
    });
    switchSpy.mockResolvedValueOnce({
      ok: true,
      result: {
        switched: true,
        fallback_active: true,
        completion: "done",
        start: "error",
        started: false,
        start_error: { code: "io_error", message: "binary not found" },
      },
    });
    const startFailed = await executeActorFallbackSwitch({ groupId: "g1", actor, active: true, t });
    expect(startFailed).toEqual({
      ok: true,
      notice: "fallback.switchedStartFailed",
      startError: { summary: "fallback.switchedStartFailed", detail: "binary not found" },
    });

    switchSpy.mockResolvedValueOnce({
      ok: false,
      error: { code: "fallback_primary_unavailable", message: "missing" },
    });
    const failed = await executeActorFallbackSwitch({
      groupId: "g1",
      actor: { ...actor, runtime: "antigravity", fallback_active: true, primary_runtime: "claude" },
      active: false,
      t,
    });
    expect(failed).toEqual({
      ok: false,
      code: "fallback_primary_unavailable",
      error: "fallback.errors.primaryUnavailable",
    });

    switchSpy.mockRestore();
    getProfileSpy.mockRestore();
    refreshSpy.mockRestore();
  });

  it("describes fallback header status strictly from backend fields without guessing manual switches or billing reset times", () => {
    // 手动切换：不显示额度原因
    expect(
      describeFallbackHeaderStatus(
        { fallback_active: true, primary_runtime: "claude", fallback_trigger: "manual" },
        t,
      ),
    ).toBeNull();

    // 自动切换（usage_limit + resets_at）：显示主配置名 + 本地时区恢复时间
    const resetDate = new Date();
    resetDate.setHours(10, 40, 0, 0);
    const autoQuota = describeFallbackHeaderStatus(
      {
        fallback_active: true,
        primary_runtime: "claude",
        fallback_trigger: "auto",
        fallback_reason: "usage_limit",
        fallback_resets_at: resetDate.toISOString(),
        fallback_primary_recovered: false,
      },
      t,
    );
    expect(autoQuota).toMatchObject({ tone: "sky", recovered: false });
    expect(autoQuota?.text).toContain("Claude Code");
    expect(autoQuota?.text).toContain("10:40");
    expect(autoQuota?.compactText).toContain("10:40");

    // 自动切换（billing_error）：绝不显示恢复时间，也不显示已恢复
    const billing = describeFallbackHeaderStatus(
      {
        fallback_active: true,
        primary_runtime: "claude",
        fallback_trigger: "auto",
        fallback_reason: "billing_error",
        fallback_primary_recovered: false,
      },
      t,
    );
    expect(billing).toEqual({
      tone: "amber",
      text: 'fallback.autoBillingError:{"primary":"Claude Code"}',
      compactText: "fallback.autoBillingCompact",
      recovered: false,
    });

    // 主配置额度恢复：同一位置切换为可切回提醒
    const recovered = describeFallbackHeaderStatus(
      {
        fallback_active: true,
        primary_runtime: "claude",
        fallback_trigger: "auto",
        fallback_reason: "usage_limit",
        fallback_primary_recovered: true,
      },
      t,
    );
    expect(recovered).toEqual({
      tone: "emerald",
      text: 'fallback.primaryRecovered:{"primary":"Claude Code"}',
      compactText: "fallback.primaryRecoveredCompact",
      recovered: true,
    });
  });

  it("formats reset times with date when not today and infers readable default fallback labels", () => {
    const now = new Date(2026, 11, 24, 10, 0, 0);
    const sameDay = new Date(2026, 11, 24, 15, 40, 0).toISOString();
    const laterWeek = new Date(2026, 11, 26, 20, 0, 0).toISOString();
    const nextYear = new Date(2027, 0, 2, 8, 5, 0).toISOString();

    expect(formatFallbackResetLocalTime(sameDay, { now, locale: "zh" })).toBe("15:40");
    expect(formatFallbackResetLocalTime(laterWeek, { now, locale: "zh" })).toBe("12月26日 20:00");
    expect(formatFallbackResetLocalTime(nextYear, { now, locale: "zh" })).toBe(
      "2027年1月2日 08:05",
    );
    expect(formatFallbackResetLocalTime(laterWeek, { now, locale: "en-US" })).toContain("20:00");
    expect(formatFallbackResetLocalTime(laterWeek, { now, locale: "en-US" })).toContain("26");

    expect(inferFallbackProfileLabel("fallback-default-antigravity")).toBe("Antigravity");
    expect(inferFallbackProfileLabel("fallback-default-claude-2")).toBe("Claude Code");
    expect(inferFallbackProfileLabel("custom-internal-id")).toBe("");
  });

  it("uses concise Chinese copy for recovered header status and AGY untrusted workspace hint", () => {
    expect(zhActors.fallback.primaryRecovered).toBe("额度已恢复");
    expect(zhActors.fallback.agyUntrustedHint).toBe(
      "AGY 还没信任这个目录，首次切换会停下等你确认。",
    );
  });
});
