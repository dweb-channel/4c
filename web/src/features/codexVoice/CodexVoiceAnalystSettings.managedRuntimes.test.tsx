// @vitest-environment happy-dom
// Covers every non-Codex Runtime admitted to the shared Analyst settings path.

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { CodexVoiceAnalystSettings } from "./CodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

const api = vi.hoisted(() => ({
  fetchSettings: vi.fn(),
  listProfiles: vi.fn(),
  updateSettings: vi.fn(),
  upsertProfile: vi.fn(),
  copyVoiceSecrets: vi.fn(),
  updateProfileEnv: vi.fn(),
}));

vi.mock("react-i18next", () => {
  const t = (key: string) => key;
  return { useTranslation: () => ({ t }) };
});
vi.mock("../../services/api", () => ({
  fetchCodexVoiceAnalystSettings: api.fetchSettings,
  listActorProfiles: api.listProfiles,
  updateCodexVoiceAnalystSettings: api.updateSettings,
  upsertActorProfile: api.upsertProfile,
  copyVoiceAnalystPrivateEnvToProfile: api.copyVoiceSecrets,
  updateProfilePrivateEnv: api.updateProfileEnv,
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

afterEach(() => {
  Object.values(api).forEach((mock) => mock.mockReset());
  vi.restoreAllMocks();
  Reflect.deleteProperty(window, "confirm");
  document.body.innerHTML = "";
});

it("offers every admitted Runtime Profile and independently persists each identity", async () => {
  const settings = {
    runtime: "codex",
    command: [],
    profile_id: "",
    profile_scope: "global" as const,
    profile_owner: "",
  };

  api.fetchSettings.mockResolvedValue({ ok: true, result: { settings, environment_keys: [] } });

  api.updateSettings.mockResolvedValue({
    ok: true,
    result: { analyst: null, restarted: false, started_new_session: true },
  });

  const host = document.createElement("div");

  document.body.appendChild(host);

  const root = createRoot(host);

  const controller = {
    isEngaged: false,
    analyst: null,
    readiness: {
      analyst_runtime: "codex",
      analyst_runtime_available: true,
      supported_modes: ["assistant", "persona"],
      realtime_credentials_available: true,
    },
    refresh: vi.fn(async () => undefined),
  } as unknown as CodexVoiceSessionController;

  const confirm = vi.fn(() => true);

  Object.defineProperty(window, "confirm", { configurable: true, value: confirm });
  try {
    for (const candidate of [
      {
        runtime: "claude",
        id: "voice-claude",
        name: "Voice Claude",
        label: "Claude Code",
        command: "claude --model opus",
      },
      {
        runtime: "opencode",
        id: "voice-opencode",
        name: "Voice OpenCode",
        label: "OpenCode",
        command: "opencode --model openai/gpt-5",
      },
      {
        runtime: "antigravity",
        runtime_mode: "acp",
        id: "voice-antigravity",
        name: "Voice Antigravity",
        label: "Antigravity",
        command: "agy --dangerously-skip-permissions",
      },
      {
        runtime: "kimi",
        runtime_mode: "acp",
        id: "voice-kimi",
        name: "Voice Kimi",
        label: "Kimi Code",
        command: "kimi --yolo",
      },
    ] as const) {
      api.updateSettings.mockClear();
      confirm.mockClear();
      controller.analyst = null;

      api.listProfiles.mockResolvedValue({
        ok: true,
        result: {
          profiles: [
            {
              id: candidate.id,
              name: candidate.name,
              scope: "global",
              owner_id: "",
              runtime: candidate.runtime,
              ...("runtime_mode" in candidate ? { runtime_mode: candidate.runtime_mode } : {}),
              runner: "pty",
              command: candidate.command,
              submit: "enter",
              env: {},
              created_at: "2026-09-02T00:00:00Z",
              updated_at: "2026-09-02T00:00:00Z",
              revision: 1,
            },
          ],
        },
      });

      await act(async () =>
        root.render(
          <CodexVoiceAnalystSettings key={candidate.runtime} active controller={controller} />,
        ),
      );

      await act(async () => undefined);

      const buttons = [...host.querySelectorAll("button")];

      await act(async () =>
        buttons.find((button) => button.textContent === "fromActorProfile")?.click(),
      );

      expect(host.textContent).toContain(candidate.name);

      expect(host.textContent).toContain(candidate.label);

      if (candidate.runtime === "opencode") {
        expect(host.textContent).toContain("opencodeManagedModelHint");
      } else {
        expect(host.textContent).not.toContain("opencodeManagedModelHint");
      }

      controller.analyst =
        candidate.runtime === "kimi"
          ? ({ tui_ready: false, structured: true } as never)
          : ({ tui_ready: true } as never);

      await act(async () =>
        buttons.find((button) => button.textContent === "codexVoiceAnalystSettingsSave")?.click(),
      );

      expect(confirm).toHaveBeenCalledWith("codexVoiceAnalystIdentityChangeConfirm");

      expect(api.updateSettings).toHaveBeenCalledWith({
        settings: { ...settings, command: "", profile_id: candidate.id },
        environmentSet: {},
        environmentUnset: [],
        environmentClear: false,
        discardCurrentWork: false,
      });
    }
  } finally {
    await act(async () => root.unmount());
  }
});
