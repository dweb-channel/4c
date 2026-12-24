// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor, ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import {
  ActorFallbackActionButton,
  ActorFallbackBadge,
  ActorFallbackErrorBanner,
  ActorFallbackStatusPill,
  ActorFallbackTransitionPanel,
} from "./ActorFallbackControls";
import { getRuntimeRingTone } from "../../utils/runtimeRingTone";
import { FallbackActiveEditNotice, FallbackProfileField } from "./FallbackProfileField";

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

const profiles: ActorProfile[] = [
  {
    ...baseProfile,
    id: "p-claude",
    name: "Claude",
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
];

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
});

describe("ActorFallbackControls & FallbackProfileField", () => {
  it("renders fallback badge and restore action with interrupt hint while working", () => {
    const onSwitch = vi.fn();
    const actor: Actor = {
      id: "claude-1",
      runtime: "antigravity",
      fallback_profile_id: "p-agy",
      fallback_active: true,
      primary_runtime: "claude",
      effective_working_state: "working",
    };

    act(() => {
      root.render(
        <div>
          <ActorFallbackBadge actor={actor} />
          <ActorFallbackActionButton actor={actor} busy={false} onSwitch={onSwitch} />
        </div>,
      );
    });

    const badge = host.querySelector("[data-actor-fallback-badge]");
    expect(badge).not.toBeNull();
    expect(badge?.getAttribute("title")).toContain("Claude");

    const trigger = host.querySelector<HTMLButtonElement>(
      '[data-actor-fallback-trigger="restore"]',
    );
    expect(trigger).not.toBeNull();
    expect(host.querySelector("[data-fallback-interrupt-hint]")?.textContent).toBe(
      "fallback.interruptsCurrentTurn",
    );

    act(() => trigger!.click());
    expect(onSwitch).toHaveBeenCalledWith(false);
  });

  it("shows activate button when usage limit is reached and hides when no fallback is configured", () => {
    const onSwitch = vi.fn();
    const reachedActor: Actor = {
      id: "claude-1",
      runtime: "claude",
      fallback_profile_id: "p-agy",
      usage_limits: {
        source: "claude_statusline",
        updated_at: "2026-12-24T10:00:00Z",
        windows: [{ id: "five_hour", label_key: "five_hour", used_percent: 100, reached: true }],
      },
    };

    act(() => {
      root.render(
        <ActorFallbackActionButton
          actor={reachedActor}
          fallbackProfileName="AGY 备用"
          busy={false}
          onSwitch={onSwitch}
        />,
      );
    });

    const trigger = host.querySelector<HTMLButtonElement>(
      '[data-actor-fallback-trigger="activate"]',
    );
    expect(trigger).not.toBeNull();
    act(() => trigger!.click());
    expect(onSwitch).toHaveBeenCalledWith(true);

    act(() => {
      root.render(
        <ActorFallbackActionButton
          actor={{ ...reachedActor, fallback_profile_id: "" }}
          busy={false}
          onSwitch={onSwitch}
        />,
      );
    });
    expect(host.querySelector("[data-actor-fallback-action]")).toBeNull();
  });

  it("warns on same-runtime conflict, shows inline load error with retry in FallbackProfileField, and exposes restore action in FallbackActiveEditNotice", () => {
    const onRestore = vi.fn();
    const onRetry = vi.fn();
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value={actorProfileIdentityKey(profiles[0])}
            primaryRuntime="claude"
            profiles={profiles}
            busy={false}
            error="加载 runtime profile 失败。"
            onRetry={onRetry}
            onChange={vi.fn()}
          />
          <FallbackActiveEditNotice
            actor={{
              id: "claude-1",
              runtime: "antigravity",
              fallback_active: true,
              primary_runtime: "claude",
              effective_working_state: "working",
            }}
            switching={false}
            onRestorePrimary={onRestore}
          />
        </div>,
      );
    });

    expect(host.querySelector("[data-fallback-same-runtime-warning]")).not.toBeNull();
    const inlineError = host.querySelector("[data-fallback-profiles-error]");
    expect(inlineError?.textContent).toContain("加载 runtime profile 失败。");
    act(() => host.querySelector<HTMLButtonElement>("[data-fallback-profiles-retry]")!.click());
    expect(onRetry).toHaveBeenCalledTimes(1);
    const restoreBtn = host.querySelector<HTMLButtonElement>("[data-fallback-restore-primary]")!;
    expect(restoreBtn).not.toBeNull();
    expect(host.querySelector("[data-fallback-interrupt-hint]")).not.toBeNull();

    act(() => restoreBtn.click());
    expect(onRestore).toHaveBeenCalledTimes(1);
  });

  it("renders compact limit-reached button, switching state, error banner recovery action, and modal rechoose escape hatch", () => {
    const onDismiss = vi.fn();
    const onBannerAction = vi.fn();
    const onRechoose = vi.fn();
    const reachedActor: Actor = {
      id: "claude-1",
      runtime: "claude",
      fallback_profile_id: "p-agy",
      usage_limits: {
        source: "claude_statusline",
        updated_at: "2026-12-24T10:00:00Z",
        windows: [{ id: "five_hour", label_key: "five_hour", used_percent: 100, reached: true }],
      },
    };

    act(() => {
      root.render(
        <div>
          <ActorFallbackActionButton actor={reachedActor} busy={true} compact onSwitch={vi.fn()} />
          <ActorFallbackErrorBanner
            error="已切到备用配置（坏命令备用），但没能启动。"
            detail="runtime_error: executable does not exist"
            tone="warning"
            actionLabel="重试"
            onAction={onBannerAction}
            onDismiss={onDismiss}
          />
          <FallbackActiveEditNotice
            actor={{
              id: "claude-1",
              runtime: "antigravity",
              fallback_active: true,
              primary_runtime: "claude",
            }}
            switching={false}
            primaryUnavailable={true}
            onRestorePrimary={vi.fn()}
            onChooseNewRuntime={onRechoose}
          />
        </div>,
      );
    });

    const compactBtn = host.querySelector<HTMLButtonElement>(
      '[data-actor-fallback-trigger="activate"]',
    )!;
    expect(compactBtn).not.toBeNull();
    expect(compactBtn.disabled).toBe(true);
    expect(compactBtn.textContent).toContain("fallback.switching");

    const errorBanner = host.querySelector("[data-actor-fallback-error]")!;
    expect(errorBanner.getAttribute("role")).toBeNull();
    expect(errorBanner.querySelectorAll('[role="alert"]').length).toBe(1);
    expect(errorBanner.textContent).toContain("已切到备用配置（坏命令备用），但没能启动。");
    expect(errorBanner.querySelector("[data-actor-fallback-error-detail]")).toBeNull();

    const detailsToggle = errorBanner.querySelector<HTMLButtonElement>(
      "[data-actor-fallback-error-details-toggle]",
    )!;
    expect(detailsToggle).not.toBeNull();
    act(() => detailsToggle.click());
    expect(errorBanner.querySelector("[data-actor-fallback-error-detail]")?.textContent).toContain(
      "runtime_error: executable does not exist",
    );

    act(() =>
      errorBanner.querySelector<HTMLButtonElement>("[data-actor-fallback-error-action]")!.click(),
    );
    expect(onBannerAction).toHaveBeenCalledTimes(1);
    act(() =>
      errorBanner.querySelector<HTMLButtonElement>('button[aria-label="common:close"]')!.click(),
    );
    expect(onDismiss).toHaveBeenCalledTimes(1);

    const rechooseBtn = host.querySelector<HTMLButtonElement>("[data-fallback-rechoose-runtime]")!;
    expect(rechooseBtn).not.toBeNull();
    act(() => rechooseBtn.click());
    expect(onRechoose).toHaveBeenCalledTimes(1);
  });

  it("shows empty guidance with settings link when no runtime or profile is available, and AGY untrusted notice with action", () => {
    const onOpenSettings = vi.fn();
    const onConfirmTrust = vi.fn();
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value=""
            primaryRuntime="claude"
            profiles={[]}
            runtimes={[{ name: "claude", display_name: "Claude Code", available: true }]}
            busy={false}
            onOpenProfilesSettings={onOpenSettings}
            onChange={vi.fn()}
          />
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="claude"
            profiles={[]}
            runtimes={[
              { name: "claude", display_name: "Claude Code", available: true },
              { name: "antigravity", display_name: "Antigravity CLI", available: true },
            ]}
            busy={false}
            workspaceTrust="untrusted"
            onOpenTrustConfirmation={onConfirmTrust}
            onChange={vi.fn()}
          />
        </div>,
      );
    });

    const emptyGuidance = host.querySelector("[data-fallback-empty-guidance]")!;
    expect(emptyGuidance.textContent).toContain("fallback.noEligibleProfiles");
    act(() => host.querySelector<HTMLButtonElement>("[data-fallback-open-profiles]")!.click());
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    const untrusted = host.querySelector("[data-fallback-agy-untrusted]")!;
    expect(untrusted.textContent).toContain("fallback.agyUntrustedHint");
    expect(untrusted.textContent).not.toContain("agyUntrustedSaveFirstHint");
    act(() => host.querySelector<HTMLButtonElement>("[data-fallback-agy-trust-action]")!.click());
    expect(onConfirmTrust).toHaveBeenCalledTimes(1);

    // 未保存态（无 onOpenTrustConfirmation）同样只显示简短结果，不拼多余说明；trusted/unknown 不显示未信任提醒
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="claude"
            profiles={[]}
            runtimes={[
              { name: "claude", display_name: "Claude Code", available: true },
              { name: "antigravity", display_name: "Antigravity CLI", available: true },
            ]}
            busy={false}
            workspaceTrust="untrusted"
            onChange={vi.fn()}
          />
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="claude"
            profiles={[]}
            runtimes={[
              { name: "claude", display_name: "Claude Code", available: true },
              { name: "antigravity", display_name: "Antigravity CLI", available: true },
            ]}
            busy={false}
            workspaceTrust="unknown"
            onChange={vi.fn()}
          />
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="claude"
            profiles={[]}
            runtimes={[
              { name: "claude", display_name: "Claude Code", available: true },
              { name: "antigravity", display_name: "Antigravity CLI", available: true },
            ]}
            busy={false}
            workspaceTrust="trusted"
            onChange={vi.fn()}
          />
        </div>,
      );
    });
    const notices = host.querySelectorAll("[data-fallback-agy-untrusted]");
    expect(notices.length).toBe(1);
    expect(notices[0]?.textContent).toBe("fallback.agyUntrustedHint");
  });

  it("renders auto-switch status pill, recovered compact restore button, and named switching progress", () => {
    const onSwitch = vi.fn();
    const recoveredActor: Actor = {
      id: "claude-1",
      runtime: "antigravity",
      fallback_profile_id: "fallback-default-antigravity",
      fallback_active: true,
      primary_runtime: "claude",
      fallback_trigger: "auto",
      fallback_reason: "usage_limit",
      fallback_primary_recovered: true,
    };

    act(() => {
      root.render(
        <div>
          <ActorFallbackStatusPill actor={recoveredActor} />
          <ActorFallbackActionButton
            actor={recoveredActor}
            busy={false}
            compact
            onSwitch={onSwitch}
          />
          <ActorFallbackActionButton
            actor={{
              id: "claude-2",
              runtime: "claude",
              fallback_profile_id: "fallback-default-antigravity",
              fallback_switching: true,
            }}
            fallbackProfileName="AGY"
            busy={false}
            switchingLabel="正在换成 AGY…"
            alwaysShowWhenConfigured
            onSwitch={vi.fn()}
          />
        </div>,
      );
    });

    const pill = host.querySelector('[data-actor-fallback-status="recovered"]');
    expect(pill).not.toBeNull();
    expect(pill?.textContent).toContain("fallback.primaryRecovered");

    const compactRestore = host.querySelector<HTMLButtonElement>(
      '[data-actor-fallback-trigger="restore"]',
    )!;
    expect(compactRestore).not.toBeNull();
    expect(compactRestore.textContent).toContain("fallback.restoreShort");
    act(() => compactRestore.click());
    expect(onSwitch).toHaveBeenCalledWith(false);

    const switchingBtn = host.querySelector<HTMLButtonElement>(
      '[data-actor-fallback-trigger="activate"]',
    )!;
    expect(switchingBtn.disabled).toBe(true);
    expect(switchingBtn.textContent).toContain("正在换成 AGY…");
  });

  it("explains manual-only switching only after a fallback is chosen, based on backend supports_auto_fallback", () => {
    const runtimes = [
      {
        name: "claude",
        display_name: "Claude Code",
        available: true,
        supports_auto_fallback: true,
      },
      {
        name: "antigravity",
        display_name: "Antigravity",
        available: true,
        supports_auto_fallback: false,
      },
      { name: "custom", display_name: "Custom", available: true, supports_auto_fallback: false },
    ];

    // 选「不切换」时不显示手动切换提示
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value=""
            primaryRuntime="custom"
            profiles={[]}
            runtimes={runtimes}
            busy={false}
            onChange={vi.fn()}
          />
        </div>,
      );
    });
    expect(host.querySelector("[data-fallback-manual-only-hint]")).toBeNull();

    // 选了备用且主配置不支持自动切换时才显示提示
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="custom"
            profiles={[]}
            runtimes={runtimes}
            busy={false}
            onChange={vi.fn()}
          />
        </div>,
      );
    });
    const manualHint = host.querySelector("[data-fallback-manual-only-hint]");
    expect(manualHint?.textContent).toContain("fallback.manualOnlyHint");
    expect(manualHint?.textContent).toContain("Custom");

    // 主配置支持自动切换（如 claude）不显示手动提示
    act(() => {
      root.render(
        <div>
          <FallbackProfileField
            value="runtime:antigravity"
            primaryRuntime="claude"
            profiles={[]}
            runtimes={runtimes}
            busy={false}
            onChange={vi.fn()}
          />
        </div>,
      );
    });
    expect(host.querySelector("[data-fallback-manual-only-hint]")).toBeNull();
  });

  it("renders transition panel instead of stopped state and keeps dock/sidebar ring active while fallback_switching is true", () => {
    act(() => {
      root.render(<ActorFallbackTransitionPanel label="正在换成 Antigravity…" />);
    });
    const panel = host.querySelector("[data-actor-fallback-transition-panel]");
    expect(panel?.getAttribute("role")).toBe("status");
    expect(panel?.textContent).toContain("正在换成 Antigravity…");

    // 后端自动切换途中成员进程会短暂停止，状态环与侧栏状态条保持 active 不闪成 stopped
    expect(
      getRuntimeRingTone(
        { actor: { id: "claude-1", runtime: "claude", running: false, fallback_switching: true } },
        false,
        "stopped",
      ),
    ).toBe("active");
  });
});
