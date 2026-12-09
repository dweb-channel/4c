// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import type { Actor } from "../../types";
import * as api from "../../services/api";

const mocks = vi.hoisted(() => ({ env: vi.fn() }));
vi.mock("react-i18next", async (importOriginal) => {
  const actual = await importOriginal<typeof import("react-i18next")>();
  return { ...actual, useTranslation: () => ({ t: (key: string) => key }) };
});
vi.mock("../CapabilityPicker", () => ({ CapabilityPicker: () => <div>capability-picker</div> }));
vi.mock("../RolePresetPicker", () => ({ RolePresetPicker: () => <div>actor-preset</div> }));
vi.mock("./ModalFrame", () => ({
  ModalFrame: ({ children, footerActions }: { children: ReactNode; footerActions: ReactNode }) => (
    <div>
      {children}
      {footerActions}
    </div>
  ),
}));
vi.mock("./ActorSecretManager", () => ({ ActorSecretManager: () => null }));

import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";
import { useAppModalActorActions } from "./useAppModalActorActions";

describe("Claude background session (--bg) toggle", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  const baseProps = (overrides: Partial<EditActorConfigProps> = {}): EditActorConfigProps => ({
    mode: "edit",
    isOpen: true,
    isDark: false,
    busy: "",
    groupId: "g_fixture",
    actorId: "claude-1",
    isRunning: true,
    savedRuntime: "claude",
    savedActor: {
      id: "claude-1",
      runtime: "claude",
      command: ["claude"],
      title: "Claude",
      background_session: false,
    },
    runtimes: [],
    runtime: "claude",
    onChangeRuntime: vi.fn(),
    command: "claude",
    onChangeCommand: vi.fn(),
    title: "Claude",
    onChangeTitle: vi.fn(),
    actorNotes: "",
    onChangeActorNotes: vi.fn(),
    capabilityAutoloadText: "",
    onChangeCapabilityAutoloadText: vi.fn(),
    actorProfiles: [],
    actorProfilesBusy: false,
    onSaveAsProfile: vi.fn(),
    onSave: vi.fn().mockResolvedValue(undefined),
    onSaveAndRestart: vi.fn().mockResolvedValue(undefined),
    onCancel: vi.fn(),
    ...overrides,
  });

  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.restoreAllMocks();
    mocks.env.mockResolvedValue({ ok: true, result: { keys: [] } });
    vi.spyOn(api, "fetchActorPrivateEnvKeys").mockImplementation((...a) => mocks.env(...a));
    vi.spyOn(api, "fetchActorProfilePrivateEnvKeys").mockImplementation((...a) => mocks.env(...a));
    vi.spyOn(api, "fetchRuntimes").mockResolvedValue({
      ok: true,
      result: { runtimes: [], available: [] },
    });
    vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
      ok: true,
      result: {
        help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
        preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
      },
    });
    useModalStore.getState().closeModal("settings");
    useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  const button = (label: string) =>
    [...host.querySelectorAll("button")].filter((b) => b.textContent === label).at(-1);

  it("shows the toggle only for managed Claude members and sends backgroundSession on save", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    const props = baseProps({ onSave });
    await act(async () => root.render(<ActorConfigModal {...props} />));

    const toggle = host.querySelector<HTMLButtonElement>(
      '[data-claude-background-session] [role="switch"]',
    );
    expect(toggle).not.toBeNull();
    expect(toggle?.getAttribute("aria-checked")).toBe("false");

    await act(async () => toggle!.click());
    expect(toggle?.getAttribute("aria-checked")).toBe("true");

    await act(async () => button("common:save")?.click());
    expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ backgroundSession: true }));
  });

  it("hides the toggle for non-Claude runtimes", async () => {
    const props = baseProps({
      savedRuntime: "codex",
      runtime: "codex",
      command: "codex",
      savedActor: { id: "codex-1", runtime: "codex", command: ["codex"], title: "Codex" },
    });
    await act(async () => root.render(<ActorConfigModal {...props} />));

    expect(host.querySelector("[data-claude-background-session]")).toBeNull();
  });

  it("hides the toggle for external_session Claude members", async () => {
    const props = baseProps({
      savedActor: {
        id: "claude-native",
        runtime: "claude",
        runner: "external_session",
        command: ["claude"],
        title: "Claude Native",
      },
    });
    await act(async () => root.render(<ActorConfigModal {...props} />));

    expect(host.querySelector("[data-claude-background-session]")).toBeNull();
  });

  it("forwards backgroundSession to api.updateActor even when no other field changed", async () => {
    const actor: Actor = {
      id: "claude-1",
      title: "Claude",
      runtime: "claude",
      command: ["claude"],
      running: true,
      background_session: false,
    };
    useGroupStore.setState({
      selectedGroupId: "g_fixture",
      actors: [actor],
      groups: [{ group_id: "g_fixture" }],
    });
    useModalStore.getState().setEditingActor(actor);
    const update = vi
      .spyOn(api, "updateActor")
      .mockResolvedValue({ ok: true, result: { actor: { ...actor, background_session: true } } });
    vi.spyOn(api, "fetchActors").mockResolvedValue({
      ok: true,
      result: { actors: [{ ...actor, background_session: true }] },
    });

    const args: Parameters<typeof useAppModalActorActions>[0] = {
      selectedGroupId: "g_fixture",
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
      refreshActors: useGroupStore.getState().refreshActors,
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
      t: ((key: string) => key) as Parameters<typeof useAppModalActorActions>[0]["t"],
    };

    let actions!: ReturnType<typeof useAppModalActorActions>;
    function Probe() {
      actions = useAppModalActorActions(args);
      return null;
    }

    await act(async () => root.render(<Probe />));
    await act(async () => {
      await actions.handleSaveEditActorOnly({
        mode: "custom",
        runtimeMode: "default",
        setVars: {},
        unsetKeys: [],
        clear: false,
        capabilityAutoload: [],
        defaultScopeKey: "",
        backgroundSession: true,
      });
    });

    expect(update).toHaveBeenCalledWith(
      "g_fixture",
      "claude-1",
      undefined,
      undefined,
      "Claude",
      expect.objectContaining({ backgroundSession: true }),
    );
  });
});
