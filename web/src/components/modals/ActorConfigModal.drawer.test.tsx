// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor, RuntimeInfo } from "../../types";
import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

vi.mock("../../services/api", () => ({
  fetchActorPrivateEnvKeys: vi
    .fn()
    .mockResolvedValue({ ok: true, result: { keys: [], masked: {} } }),
  fetchAcpPlugins: vi.fn().mockResolvedValue({ ok: true, result: { plugins: [] } }),
  fetchGroupScopes: vi.fn().mockResolvedValue({ ok: true, result: { scopes: [] } }),
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

const baseRuntimes: RuntimeInfo[] = [
  { name: "antigravity", display_name: "Antigravity", available: true },
];

const baseActor: Actor = {
  id: "claude-1",
  title: "claude-1",
  role: "foreman",
  runtime: "antigravity",
  running: true,
  enabled: true,
  command: ["agy"],
} as Actor;

describe("EditActorConfigModal right slide-over drawer", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  async function renderEdit(overrides: Partial<EditActorConfigProps> = {}) {
    const props: EditActorConfigProps = {
      mode: "edit",
      confirmSave: vi.fn().mockResolvedValue(true),
      isOpen: true,
      isDark: true,
      busy: "",
      groupId: "g1",
      actorId: "claude-1",
      groupRole: "foreman",
      isRunning: true,
      savedRuntime: "antigravity",
      savedActor: baseActor,
      savedActorNotes: "",
      runtimes: baseRuntimes,
      runtime: "antigravity",
      onChangeRuntime: vi.fn(),
      command: "agy",
      onChangeCommand: vi.fn(),
      title: "claude-1",
      onChangeTitle: vi.fn(),
      actorNotes: "",
      onChangeActorNotes: vi.fn(),
      capabilityAutoloadText: "",
      onChangeCapabilityAutoloadText: vi.fn(),
      actorProfiles: [],
      actorProfilesBusy: false,
      onSave: vi.fn().mockResolvedValue(undefined),
      onSaveAndRestart: vi.fn().mockResolvedValue(undefined),
      onSaveAsProfile: vi.fn(),
      onCancel: vi.fn(),
      ...overrides,
    };
    await act(async () => {
      root.render(<ActorConfigModal {...props} />);
    });
    return props;
  }

  it("renders as a right-edge slide-over drawer and wires existing lifecycle actions", async () => {
    const onToggleEnabled = vi.fn();
    const onRelaunch = vi.fn();
    const onRemove = vi.fn();
    const onCancel = vi.fn();

    await renderEdit({ onToggleEnabled, onRelaunch, onRemove, onCancel });

    const dialog = host.querySelector<HTMLDivElement>('[role="dialog"]')!;
    expect(dialog).not.toBeNull();
    expect(dialog.dataset.modalPlacement).toBe("right");

    const stopBtn = host.querySelector<HTMLButtonElement>('[data-actor-drawer-action="stop"]')!;
    const relaunchBtn = host.querySelector<HTMLButtonElement>(
      '[data-actor-drawer-action="relaunch"]',
    )!;
    const removeBtn = host.querySelector<HTMLButtonElement>('[data-actor-drawer-action="remove"]')!;

    expect(stopBtn).not.toBeNull();
    expect(relaunchBtn).not.toBeNull();
    expect(removeBtn).not.toBeNull();

    await act(async () => stopBtn.click());
    expect(onToggleEnabled).toHaveBeenCalledTimes(1);

    await act(async () => relaunchBtn.click());
    expect(onRelaunch).toHaveBeenCalledTimes(1);

    await act(async () => removeBtn.click());
    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(onRemove).toHaveBeenCalledTimes(1);
  });

  it("shows launch instead of stop/relaunch when stopped, and hides bar when no lifecycle actions are passed", async () => {
    await renderEdit({ isRunning: false, onToggleEnabled: vi.fn() });
    expect(host.querySelector('[data-actor-drawer-action="launch"]')).not.toBeNull();
    expect(host.querySelector('[data-actor-drawer-action="stop"]')).toBeNull();
    expect(host.querySelector('[data-actor-drawer-action="relaunch"]')).toBeNull();

    await renderEdit();
    expect(host.querySelector("[data-actor-drawer-quick-actions]")).toBeNull();
  });
});
