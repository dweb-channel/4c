// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import * as switchState from "../../features/runtimeSwitch/runtimeSwitchState";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import i18n, { i18nReady } from "../../i18n";
import type { Actor } from "../../types";
import { suggestActorId } from "./actorCreateModel";
import { useAppModalActorActions } from "./useAppModalActorActions";

it("suggests ordinary names and skips this member's already assigned IDs", () => {
  const ids = ["bob-antigravity-1", "antigravity-2"];
  expect(suggestActorId("antigravity", [], "bob")).toBe("antigravity-1");
  expect(suggestActorId("antigravity", ids, "bob")).toBe("antigravity-3");
  expect(suggestActorId("antigravity", ids)).toBe("antigravity-1");
});

describe("useAppModalActorActions confirmation", () => {
  it("preserves the result and confirmation state of each save path", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("confirm", () => true);
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    const root = createRoot(document.createElement("div"));
    const translate = i18n.getFixedT("en", ["actors", "chat", "modals"]);
    try {
      vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
        ok: true,
        result: {
          help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
          preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
        },
      });
      for (const waitingAt of [
        "update",
        "restart",
        "save_only",
        "rollback_failure",
        "ordinary_success",
        "ordinary_failure",
      ] as const) {
        vi.clearAllMocks();
        const waiting = !waitingAt.startsWith("ordinary");
        const failed = waitingAt.startsWith("rollback") || waitingAt === "ordinary_failure";
        const actor: Actor = {
          id: "claude",
          title: "Claude",
          runtime: "claude",
          command: ["claude"],
          running: true,
          runtime_confirmation_required: waitingAt === "update" || waitingAt === "save_only",
        };
        useGroupStore.setState({
          selectedGroupId: "g",
          actors: [actor],
          groups: [{ group_id: "g" }],
        });
        useUIStore.setState({
          terminalReveal: null,
          terminalRevealNonce: 0,
          chatSessions: {},
          busy: "",
          notice: null,
        });
        useModalStore.getState().setEditingActor(actor);
        vi.spyOn(api, "listActorProfiles").mockResolvedValue({
          ok: true,
          result: { profiles: [] },
        });
        vi.spyOn(api, "fetchActors").mockResolvedValue({
          ok: true,
          result: {
            actors: [{ ...actor, title: "Updated Claude", runtime_confirmation_required: waiting }],
          },
        });
        const update = vi
          .spyOn(api, "updateActor")
          .mockResolvedValue(
            failed
              ? {
                  ok: false,
                  error: { code: "rollback_failed", message: "Fixture persistence failure" },
                }
              : {
                  ok: true,
                  result: {
                    runtime_confirmation_required:
                      waitingAt === "update" || waitingAt === "save_only",
                  },
                },
          );
        const restart = vi
          .spyOn(api, "restartActor")
          .mockResolvedValue({ ok: true, result: { runtime_confirmation_required: waiting } });
        const setEditingActor = vi.fn(useModalStore.getState().setEditingActor);
        const args: Parameters<typeof useAppModalActorActions>[0] = {
          selectedGroupId: "g",
          actors: [actor],
          runtimes: [],
          runtimeDetectionStatus: "ready",
          busy: "",
          setBusy: useUIStore.getState().setBusy,
          showError: vi.fn(),
          showNotice: vi.fn(),
          addActorModalOpen: false,
          editingActor: actor,
          setEditingActor,
          closeModal: vi.fn(),
          refreshActors: useGroupStore.getState().refreshActors,
          editActorRuntime: "claude",
          editActorCommand: "claude --new-setting",
          editActorTitle: "Updated Claude",
          editActorNotes: "",
          editActorCapabilityAutoloadText: "",
          setEditActorNotes: vi.fn(),
          newActorId: "",
          newActorRole: "peer",
          newActorRuntime: "claude",
          newActorCommand: "claude",
          newActorUseDefaultCommand: true,
          newActorSecretsSetText: "",
          newActorCapabilityAutoloadText: "",
          newActorNotes: "",
          newActorUseProfile: false,
          newActorProfileId: "",
          setAddActorError: vi.fn(),
          resetAddActorForm: vi.fn(),
          t: translate,
        };
        let actions: ReturnType<typeof useAppModalActorActions>;
        function Probe() {
          actions = useAppModalActorActions(args);
          return null;
        }
        await act(async () => root.render(<Probe />));
        let failure: unknown;
        await act(async () => {
          try {
            const save =
              waitingAt === "save_only"
                ? actions.handleSaveEditActorOnly
                : actions.handleSaveEditActorAndRestart;
            await save({
              mode: "custom",
              setVars: {},
              unsetKeys: [],
              clear: false,
              capabilityAutoload: [],
            });
          } catch (error) {
            failure = error;
          }
        });
        expect(update, waitingAt).toHaveBeenCalledOnce();
        if (failed || waitingAt === "save_only") expect(restart).not.toHaveBeenCalled();
        else expect(restart).toHaveBeenCalledExactlyOnceWith("g", "claude");
        if (failed) {
          expect(failure).toEqual(new Error("rollback_failed: Fixture persistence failure"));
          expect(setEditingActor).not.toHaveBeenCalled();
          expect(useUIStore.getState().terminalReveal).toBeNull();
          expect(useUIStore.getState().notice).toBeNull();
        } else {
          expect(failure).toBeUndefined();
          expect(setEditingActor).toHaveBeenLastCalledWith(null);
          const ui = useUIStore.getState();
          expect(ui.terminalReveal?.actorId ?? null).toBe(waiting ? actor.id : null);
          if (waiting) expect(ui.chatSessions.g.workView).toBe("terminals");
          if (waitingAt === "save_only")
            expect(useUIStore.getState().notice?.message).toContain("Saved for the next start");
          else expect(useUIStore.getState().notice).toBeNull();
        }
        expect(args.showError).not.toHaveBeenCalled();
        expect(useUIStore.getState().busy).toBe("");
        await act(async () => root.render(null));
        useUIStore.getState().dismissNotice();
      }
    } finally {
      await act(async () => root.unmount());
      useUIStore.getState().dismissNotice();
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });
});

describe("useAppModalActorActions runtimeSwitch", () => {
  it("switches a managed provider without first mutating or restarting the old configuration", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    const actor: Actor = {
      id: "worker",
      generation: "generation-1",
      updated_at: "2026-01-01T00:00:00Z",
      title: "Worker",
      runtime: "codex",
      command: ["codex"],
      enabled: true,
    };
    useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
    useUIStore.setState({ activeTab: "chat", busy: "", notice: null });
    useModalStore.getState().setEditingActor(actor);
    vi.spyOn(api, "listActorProfiles").mockResolvedValue({ ok: true, result: { profiles: [] } });
    vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
      ok: true,
      result: {
        help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
        preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
      },
    });
    const update = vi.spyOn(api, "updateActor");
    const restart = vi.spyOn(api, "restartActor");
    vi.spyOn(switchState, "refreshRuntimeSwitchGroup").mockResolvedValue(undefined);
    const switchRuntime = vi
      .spyOn(api, "switchActorRuntime")
      .mockResolvedValue({
        ok: true,
        result: {
          group_id: "g",
          actor_id: "worker",
          op_id: "op-1",
          switched: true,
          from: { kind: "managed", runtime: "codex" },
          to: { kind: "managed", runtime: "claude" },
          completion: "done",
          start: "started",
        },
      });
    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g",
      actors: [actor],
      runtimes: [],
      runtimeDetectionStatus: "ready",
      busy: "",
      setBusy: useUIStore.getState().setBusy,
      showError: vi.fn(),
      showNotice: vi.fn(),
      addActorModalOpen: false,
      editingActor: actor,
      setEditingActor: vi.fn(),
      closeModal: vi.fn(),
      refreshActors: vi.fn().mockResolvedValue(undefined),
      editActorRuntime: "claude",
      editActorCommand: "claude",
      editActorTitle: "Worker",
      editActorNotes: "",
      editActorCapabilityAutoloadText: "",
      setEditActorNotes: vi.fn(),
      newActorId: "",
      newActorRole: "peer",
      newActorRuntime: "codex",
      newActorCommand: "codex",
      newActorUseDefaultCommand: true,
      newActorSecretsSetText: "",
      newActorCapabilityAutoloadText: "",
      newActorNotes: "",
      newActorUseProfile: false,
      newActorProfileId: "",
      setAddActorError: vi.fn(),
      resetAddActorForm: vi.fn(),
      t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    };
    let actions: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }
    const root = createRoot(document.createElement("div"));
    const switchPayload = {
      mode: "custom" as const,
      setVars: {},
      unsetKeys: [],
      clear: false,
      capabilityAutoload: [],
      runtimeSwitch: { start: true },
    };
    try {
      await act(async () => root.render(<Probe />));
      await act(async () => actions.handleSaveEditActorAndRestart(switchPayload));
      expect(switchRuntime).toHaveBeenCalledOnce();
      expect(switchRuntime).toHaveBeenCalledWith(
        "g",
        "worker",
        expect.objectContaining({
          expected_actor_generation: "generation-1",
          expected_actor_updated_at: "2026-01-01T00:00:00Z",
          target: expect.objectContaining({
            kind: "managed",
            patch: expect.objectContaining({ runtime: "claude" }),
          }),
        }),
      );
      expect(update).not.toHaveBeenCalled();
      expect(restart).not.toHaveBeenCalled();

      args.editActorRuntime = "vibe";
      for (const [command, expected] of [
        ["vibe --auto-approve", ""],
        ["/opt/vibe --auto-approve", "/opt/vibe --auto-approve"],
      ]) {
        args.editActorCommand = command;
        await act(async () => root.render(<Probe />));
        await act(async () =>
          actions.handleSaveEditActorAndRestart({ ...switchPayload, runtimeMode: "default" }),
        );
        expect(switchRuntime.mock.lastCall?.[2].target).toMatchObject({
          kind: "managed",
          patch: { runtime: "vibe", runtime_mode: "default", command: expected },
        });
      }

      args.editActorRuntime = "grok_web_model";
      await act(async () => root.render(<Probe />));
      const grokResult = {
        group_id: "g",
        actor_id: "worker",
        op_id: "op-grok",
        switched: true as const,
        from: { kind: "managed" as const, runtime: "codex" },
        to: { kind: "managed" as const, runtime: "grok_web_model" },
        completion: "done" as const,
        start: "started" as const,
      };
      const bind = vi
        .spyOn(api, "bindGrokBot")
        .mockResolvedValue({ ok: true, result: {} } as never);
      const botUrl = "https://grok.com/bot/1373170d-9cf2-408c-b597-e243e5884f4a";
      const grokPayload = {
        mode: "custom" as const,
        setVars: {},
        unsetKeys: [],
        clear: false,
        capabilityAutoload: [],
        grokBotUrl: `${botUrl}?fixture=discard#fragment`,
        runtimeSwitch: { start: true },
      };
      switchRuntime.mockResolvedValueOnce({ ok: true, result: grokResult });
      await act(async () => actions.handleSaveEditActorAndRestart(grokPayload));
      expect(bind).toHaveBeenCalledExactlyOnceWith("g", "worker", botUrl);
      expect(switchRuntime.mock.invocationCallOrder.at(-1)).toBeLessThan(
        bind.mock.invocationCallOrder[0],
      );

      bind.mockResolvedValueOnce({ ok: false, error: { code: "network_error", message: "lost" } });
      switchRuntime.mockResolvedValueOnce({ ok: true, result: grokResult });
      await act(async () => actions.handleSaveEditActorAndRestart(grokPayload));
      expect(args.showNotice).toHaveBeenLastCalledWith(
        expect.objectContaining({
          message: expect.stringContaining(`The Bot address is not confirmed: ${botUrl}`),
          actionLabel: "Set up connection",
        }),
      );
      expect(vi.mocked(args.showNotice).mock.lastCall![0].message).not.toContain("fixture=discard");

      bind.mockClear();
      const pendingResult = {
        ...grokResult,
        completion: "pending" as const,
        start: "held" as const,
      };
      switchRuntime.mockResolvedValueOnce({ ok: true, result: pendingResult });
      await act(async () => actions.handleSaveEditActorAndRestart(grokPayload));
      expect(bind).not.toHaveBeenCalled();
      expect(args.showNotice).toHaveBeenLastCalledWith(
        expect.objectContaining({
          message: expect.stringContaining(botUrl),
          actionLabel: "Set up connection",
        }),
      );

      const stop = vi.spyOn(api, "stopActor");
      update.mockResolvedValueOnce({
        ok: true,
        result: { actor: { ...actor, runtime: "grok_web_model" } },
      } as never);
      bind.mockResolvedValueOnce({ ok: true, result: {} } as never);
      await act(async () =>
        actions.handleSaveEditActorOnly({ ...grokPayload, runtimeSwitch: undefined }),
      );
      expect(stop).not.toHaveBeenCalled();
      expect(update).toHaveBeenCalledOnce();
      expect(bind).toHaveBeenCalledExactlyOnceWith("g", "worker", grokPayload.grokBotUrl);

      update.mockResolvedValueOnce({
        ok: false,
        error: { code: "delivery_unresolved", message: "unfinished" },
      });
      await act(async () => {
        await expect(
          actions.handleSaveEditActorOnly({ ...grokPayload, runtimeSwitch: undefined }),
        ).rejects.toThrow("Wait for it to finish, or choose Save and restart");
      });
    } finally {
      await act(async () => root.unmount());
      useUIStore.getState().dismissNotice();
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });
});

describe("useAppModalActorActions deepseek", () => {
  it("creates a DeepSeek agent and its Profile with the connection only in private values", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal(
      "prompt",
      vi.fn(() => "DeepSeek fixture"),
    );
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    useGroupStore.setState({ selectedGroupId: "g", actors: [], groups: [{ group_id: "g" }] });
    useUIStore.setState({ activeTab: "chat", busy: "", notice: null });
    const addActor = vi
      .spyOn(api, "addActor")
      .mockResolvedValue({
        ok: true,
        result: { actor: { id: "deepseek-1", runtime: "deepseek" } },
      } as never);
    const upsertProfile = vi
      .spyOn(api, "upsertActorProfile")
      .mockResolvedValue({
        ok: true,
        result: { profile: { id: "profile-1", name: "DeepSeek fixture", runtime: "deepseek" } },
      } as never);
    vi.spyOn(api, "listActorProfiles").mockResolvedValue({
      ok: true,
      result: { profiles: [] },
    } as never);
    const profileEnv = vi
      .spyOn(api, "updateActorProfilePrivateEnv")
      .mockResolvedValue({ ok: true, result: { keys: [] } } as never);
    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g",
      actors: [],
      runtimes: [],
      runtimeDetectionStatus: "ready",
      busy: "",
      setBusy: useUIStore.getState().setBusy,
      showError: vi.fn(),
      showNotice: vi.fn(),
      addActorModalOpen: true,
      editingActor: null,
      setEditingActor: vi.fn(),
      closeModal: vi.fn(),
      refreshActors: vi.fn().mockResolvedValue(undefined),
      editActorRuntime: "codex",
      editActorCommand: "",
      editActorTitle: "",
      editActorNotes: "",
      editActorCapabilityAutoloadText: "",
      setEditActorNotes: vi.fn(),
      newActorId: "deepseek-1",
      newActorRole: "peer",
      newActorRuntime: "deepseek",
      newActorCommand: "",
      newActorUseDefaultCommand: true,
      newActorSecretsSetText: "DEEPSEEK_MODEL=typed-model\nOTHER_FIXTURE=1",
      newActorCapabilityAutoloadText: "",
      newActorNotes: "",
      newActorUseProfile: false,
      newActorProfileId: "",
      setAddActorError: vi.fn(),
      resetAddActorForm: vi.fn(),
      t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    };
    const connection = {
      setVars: { DEEPSEEK_API_KEY: "sk-fixture", DEEPSEEK_BASE_URL: "https://gateway.example/v1" },
      unsetKeys: ["DEEPSEEK_MODEL"],
      clear: false,
    };
    const expected = {
      OTHER_FIXTURE: "1",
      DEEPSEEK_API_KEY: "sk-fixture",
      DEEPSEEK_BASE_URL: "https://gateway.example/v1",
    };
    let actions: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }
    const root = createRoot(document.createElement("div"));
    try {
      await act(async () => root.render(<Probe />));
      await act(async () => {
        await actions.handleAddActor(null, "default", "", connection);
      });
      expect(addActor).toHaveBeenCalledOnce();
      const [, , , runtime, command, envPrivate] = addActor.mock.calls[0];
      expect(runtime).toBe("deepseek");
      expect(command).toBe("");
      expect(envPrivate).toEqual(expected);

      await act(async () => {
        await actions.handleSaveNewActorAsProfile(connection, "default");
      });
      expect(upsertProfile).toHaveBeenCalledOnce();
      expect(JSON.stringify(upsertProfile.mock.calls[0])).not.toContain("sk-fixture");
      expect(profileEnv).toHaveBeenCalledWith("profile-1", expected, [], false);
    } finally {
      await act(async () => root.unmount());
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });
});

describe("useAppModalActorActions fallback profiles", () => {
  it("loads profiles quietly for unlinked actors, exposes inline retry error, and ignores editingActor reference churn", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    const actor: Actor = {
      id: "claude-1",
      title: "Claude",
      runtime: "claude",
      command: ["claude"],
      running: true,
    };
    useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
    useUIStore.setState({ activeTab: "chat", busy: "", notice: null });
    useModalStore.getState().setEditingActor(actor);
    vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
      ok: true,
      result: {
        help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
        preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
      },
    });
    const listProfiles = vi
      .spyOn(api, "listActorProfiles")
      .mockResolvedValueOnce({
        ok: false,
        error: { code: "network_error", message: "profiles unavailable" },
      })
      .mockResolvedValueOnce({
        ok: true,
        result: {
          profiles: [
            {
              id: "p-agy",
              name: "AGY Backup",
              scope: "global",
              owner_id: "",
              runtime: "antigravity",
              runner: "pty",
              command: ["agy"],
              submit: "enter",
              env: {},
              revision: 1,
              created_at: "2026-12-24T00:00:00Z",
              updated_at: "2026-12-24T00:00:00Z",
            },
          ],
        },
      });
    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g",
      actors: [actor],
      runtimes: [],
      runtimeDetectionStatus: "ready",
      busy: "",
      setBusy: useUIStore.getState().setBusy,
      showError: vi.fn(),
      showNotice: vi.fn(),
      addActorModalOpen: false,
      editingActor: actor,
      setEditingActor: vi.fn(),
      closeModal: vi.fn(),
      refreshActors: vi.fn().mockResolvedValue(undefined),
      editActorRuntime: "claude",
      editActorCommand: "claude",
      editActorTitle: "Claude",
      editActorNotes: "",
      editActorCapabilityAutoloadText: "",
      setEditActorNotes: vi.fn(),
      newActorId: "",
      newActorRole: "peer",
      newActorRuntime: "claude",
      newActorCommand: "claude",
      newActorUseDefaultCommand: true,
      newActorSecretsSetText: "",
      newActorCapabilityAutoloadText: "",
      newActorNotes: "",
      newActorUseProfile: false,
      newActorProfileId: "",
      setAddActorError: vi.fn(),
      resetAddActorForm: vi.fn(),
      t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    };
    let actions!: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }
    const root = createRoot(document.createElement("div"));
    try {
      await act(async () => root.render(<Probe />));
      expect(listProfiles).toHaveBeenCalledTimes(1);
      expect(args.showError).not.toHaveBeenCalled();
      expect(actions.actorProfilesError).toBe("profiles unavailable");

      // 对象引用变化但用到的字段不变，不应重复请求 Profile 列表。
      const clonedActor = { ...actor, title: "Claude Renamed Locally" };
      args.editingActor = clonedActor;
      args.actors = [clonedActor];
      await act(async () => root.render(<Probe />));
      expect(listProfiles).toHaveBeenCalledTimes(1);

      // 点击「重试」后成功恢复并清空错误。
      await act(async () => {
        await actions.loadActorProfiles();
      });
      expect(listProfiles).toHaveBeenCalledTimes(2);
      expect(actions.actorProfilesError).toBe("");
      expect(actions.actorProfiles.map((p) => p.id)).toEqual(["p-agy"]);
    } finally {
      await act(async () => root.unmount());
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });

  it("refuses to save when the selected fallback Profile is missing instead of clearing fallback", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    const actor: Actor = {
      id: "claude-1",
      title: "Claude",
      runtime: "claude",
      command: ["claude"],
      running: true,
    };
    useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
    useUIStore.setState({ activeTab: "chat", busy: "", notice: null });
    useModalStore.getState().setEditingActor(actor);
    vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
      ok: true,
      result: {
        help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
        preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
      },
    });
    vi.spyOn(api, "listActorProfiles").mockResolvedValue({ ok: true, result: { profiles: [] } });
    const update = vi.spyOn(api, "updateActor");
    const restart = vi.spyOn(api, "restartActor");
    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g",
      actors: [actor],
      runtimes: [],
      runtimeDetectionStatus: "ready",
      busy: "",
      setBusy: useUIStore.getState().setBusy,
      showError: vi.fn(),
      showNotice: vi.fn(),
      addActorModalOpen: false,
      editingActor: actor,
      setEditingActor: vi.fn(),
      closeModal: vi.fn(),
      refreshActors: vi.fn().mockResolvedValue(undefined),
      editActorRuntime: "claude",
      editActorCommand: "claude",
      editActorTitle: "Claude",
      editActorNotes: "",
      editActorCapabilityAutoloadText: "",
      setEditActorNotes: vi.fn(),
      newActorId: "",
      newActorRole: "peer",
      newActorRuntime: "claude",
      newActorCommand: "claude",
      newActorUseDefaultCommand: true,
      newActorSecretsSetText: "",
      newActorCapabilityAutoloadText: "",
      newActorNotes: "",
      newActorUseProfile: false,
      newActorProfileId: "",
      setAddActorError: vi.fn(),
      resetAddActorForm: vi.fn(),
      t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    };
    let actions!: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }
    const root = createRoot(document.createElement("div"));
    try {
      await act(async () => root.render(<Probe />));
      await act(async () => {
        await expect(
          actions.handleSaveEditActorOnly({
            mode: "custom",
            setVars: {},
            unsetKeys: [],
            clear: false,
            capabilityAutoload: [],
            fallbackProfileKey: "global::deleted-fallback",
          }),
        ).rejects.toThrow("The selected fallback Runtime Profile no longer exists");
      });
      expect(update).not.toHaveBeenCalled();
      expect(restart).not.toHaveBeenCalled();
      expect(args.setEditingActor).not.toHaveBeenCalled();
    } finally {
      await act(async () => root.unmount());
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });

  it("creates a default fallback profile only on save and reuses it without recreating when retrying a failed actor update", async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    await i18nReady;
    const originalGroup = useGroupStore.getState();
    const originalUI = useUIStore.getState();
    const originalModal = useModalStore.getState();
    const actor: Actor = {
      id: "claude-1",
      title: "Claude",
      runtime: "claude",
      command: ["claude"],
      running: true,
    };
    useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
    useUIStore.setState({ activeTab: "chat", busy: "", notice: null, isWebAdmin: true });
    useModalStore.getState().setEditingActor(actor);
    vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
      ok: true,
      result: {
        help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
        preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
      },
    });
    vi.spyOn(api, "listActorProfiles").mockResolvedValue({ ok: true, result: { profiles: [] } });
    const saveProfile = vi
      .spyOn(api, "saveProfile")
      .mockResolvedValue({
        ok: true,
        result: {
          profile: {
            id: "fallback-default-antigravity",
            name: "Antigravity CLI",
            scope: "global",
            owner_id: "",
            runtime: "antigravity",
            runner: "pty",
            command: [],
            submit: "enter",
            env: {},
            revision: 1,
            created_at: "2026-12-24T00:00:00Z",
            updated_at: "2026-12-24T00:00:00Z",
          },
        },
      });
    const update = vi
      .spyOn(api, "updateActor")
      .mockResolvedValueOnce({
        ok: false,
        error: { code: "transient_error", message: "try again" },
      })
      .mockResolvedValueOnce({ ok: true, result: {} });
    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g",
      actors: [actor],
      runtimes: [
        { name: "claude", display_name: "Claude Code", available: true },
        { name: "antigravity", display_name: "Antigravity CLI", available: true },
      ],
      runtimeDetectionStatus: "ready",
      busy: "",
      setBusy: useUIStore.getState().setBusy,
      showError: vi.fn(),
      showNotice: vi.fn(),
      addActorModalOpen: false,
      editingActor: actor,
      setEditingActor: vi.fn(),
      closeModal: vi.fn(),
      refreshActors: vi.fn().mockResolvedValue(undefined),
      editActorRuntime: "claude",
      editActorCommand: "claude",
      editActorTitle: "Claude",
      editActorNotes: "",
      editActorCapabilityAutoloadText: "",
      setEditActorNotes: vi.fn(),
      newActorId: "",
      newActorRole: "peer",
      newActorRuntime: "claude",
      newActorCommand: "claude",
      newActorUseDefaultCommand: true,
      newActorSecretsSetText: "",
      newActorCapabilityAutoloadText: "",
      newActorNotes: "",
      newActorUseProfile: false,
      newActorProfileId: "",
      setAddActorError: vi.fn(),
      resetAddActorForm: vi.fn(),
      t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    };
    let actions!: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }
    const root = createRoot(document.createElement("div"));
    try {
      await act(async () => root.render(<Probe />));
      // 尚未点保存前不创建任何 Profile
      expect(saveProfile).not.toHaveBeenCalled();

      // 第一次保存：创建默认 Profile 成功，但 updateActor 失败
      await act(async () => {
        await expect(
          actions.handleSaveEditActorOnly({
            mode: "custom",
            setVars: {},
            unsetKeys: [],
            clear: false,
            capabilityAutoload: [],
            fallbackProfileKey: "runtime:antigravity",
          }),
        ).rejects.toThrow("try again");
      });
      expect(saveProfile).toHaveBeenCalledTimes(1);
      expect(update).toHaveBeenCalledTimes(1);

      // 重试保存：直接复用刚才创建的默认 Profile，不再调用 saveProfile！
      await act(async () => {
        await actions.handleSaveEditActorOnly({
          mode: "custom",
          setVars: {},
          unsetKeys: [],
          clear: false,
          capabilityAutoload: [],
          fallbackProfileKey: "runtime:antigravity",
        });
      });
      expect(saveProfile).toHaveBeenCalledTimes(1);
      expect(update).toHaveBeenCalledTimes(2);
      expect(update.mock.lastCall?.[5]).toMatchObject({
        fallbackProfileId: "fallback-default-antigravity",
        fallbackProfileScope: "global",
        fallbackProfileOwner: "",
      });
    } finally {
      await act(async () => root.unmount());
      useGroupStore.setState(originalGroup, true);
      useUIStore.setState(originalUI, true);
      useModalStore.setState(originalModal, true);
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
    }
  });
});
