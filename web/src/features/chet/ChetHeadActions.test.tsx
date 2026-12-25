// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { chetConversationStub } from "./chetTestSupport";
import { ChetHeadActions, ChetUnattendedSwitch } from "./ChetHeadActions";
import type { ChetConversation } from "./useChetConversation";
import type { ChetStatus } from "../../services/api/chet";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  vi.unstubAllGlobals();
});

function controller(overrides: Partial<CodexVoiceSessionController> = {}) {
  return {
    analyst: { generation: "g1", tui_ready: true, phase: "ready", last_result: "", warning: "" },
    analystWorking: false,
    isEngaged: false,
    cancelInvestigation: vi.fn(async () => true),
    startNewAnalyst: vi.fn(async () => true),
    ...overrides,
  } as unknown as CodexVoiceSessionController;
}

const runningStatus = (restartRequired = false): ChetStatus => ({
  generation: "g1",
  preparing: [],
  queued: [],
  working: [],
  history_write_failed: false,
  start_problem: null,
  owner_busy: false,
  manually_stopped: false,
  restart_required: restartRequired,
});

async function openMenu(
  voice: CodexVoiceSessionController,
  chet: ChetConversation,
  onEdit?: () => void,
) {
  await act(async () =>
    root.render(<ChetHeadActions controller={voice} chet={chet} onEdit={onEdit} />),
  );
  const trigger = host.querySelector<HTMLButtonElement>("button[data-group-run-controls]");
  if (!trigger) throw new Error("header status menu trigger missing");
  await act(async () => {
    trigger.click();
  });
  const item = (name: string) =>
    document.querySelector<HTMLButtonElement>(`[data-menu-action="${name}"]`);
  return { item, trigger };
}

it("restarts the running Chet after the user agrees, and asks again before dropping its work", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const confirm = vi.fn((_text?: string) => true);
  vi.stubGlobal("confirm", confirm);
  const { item } = await openMenu(
    controller({
      analystWorking: true,
      analyst: {
        generation: "g1",
        tui_ready: true,
        phase: "working",
        last_result: "",
        warning: "",
      },
    } as never),
    chet,
  );
  await act(async () => item("restart")!.click());
  expect(confirm.mock.calls.map(([text]) => text)).toEqual([
    "chet.restartConfirm",
    "codexVoiceAnalystSettingsDiscardConfirm",
  ]);
  expect(chet.restartChet).toHaveBeenCalledWith(true, expect.any(Function));
});

it("does not restart when the user declines", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  vi.stubGlobal(
    "confirm",
    vi.fn(() => false),
  );
  const { item } = await openMenu(controller(), chet);
  await act(async () => item("restart")!.click());
  expect(chet.restartChet).not.toHaveBeenCalled();
});

it("offers no new session while saved settings wait for a restart, and says why", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus(true) });
  const { item } = await openMenu(controller(), chet);
  expect(item("new-session")?.disabled).toBe(true);
  expect(item("new-session")?.title).toBe("modals:chet.edit.restartRequired");
  expect(item("restart")?.disabled).toBe(false);
});

it("leaves restart and new session to the call while one holds Chet", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item } = await openMenu(controller({ isEngaged: true }), chet);
  for (const name of ["new-session", "restart"]) {
    expect(item(name)?.disabled).toBe(true);
    expect(item(name)?.title).toBe("modals:chet.callHoldsChet");
  }
});

it("reuses the Group status pill and menu, stopping Chet without cancelling a single task", async () => {
  const voice = controller({ analystWorking: true });
  const running = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item, trigger } = await openMenu(voice, running);
  expect(trigger.getAttribute("data-group-run-control")).toBe("chet:default");
  expect(trigger.querySelector('.lcd-group-symbol[data-lcd-shape="run"]')).not.toBeNull();
  expect(
    [...document.querySelectorAll("[data-menu-action]")].map((el) =>
      el.getAttribute("data-menu-action"),
    ),
  ).toEqual(["new-session", "restart", "stop"]);
  expect(item("stop")?.textContent).toBe("modals:chet.lifecycle.stop");
  await act(async () => item("stop")!.click());
  expect(running.stopChet).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
  expect(running.restartChet).not.toHaveBeenCalled();
});

it("offers launch inside the status pill menu when stopped without adding a separate Launch button", async () => {
  const stopped = chetConversationStub({ lifecycle: "stopped" });
  const { item, trigger } = await openMenu(controller({ analyst: null }), stopped);
  expect(host.querySelector("[data-chet-start]")).toBeNull();
  expect(trigger.querySelector('.lcd-group-symbol[data-lcd-shape="stop"]')).not.toBeNull();
  expect(item("start")?.textContent).toBe("actors:launch");
  await act(async () => item("start")!.click());
  expect(stopped.startChet).toHaveBeenCalledOnce();
});

it("disables the status pill with immediate transition feedback while a lifecycle action is in flight", async () => {
  for (const [action, expectedLabel] of [
    ["start", "actors:launching"],
    ["stop", "modals:codexVoicePhase.stopping"],
    ["restart", "modals:chet.restarting"],
  ] as const) {
    const chet = chetConversationStub({
      lifecycle: "running",
      settledLifecycle: "running",
      lifecycleAction: action,
      status: runningStatus(),
    });
    await act(async () => root.render(<ChetHeadActions controller={controller()} chet={chet} />));
    const trigger = host.querySelector<HTMLButtonElement>("button[data-group-run-controls]")!;
    expect(trigger.disabled).toBe(true);
    expect(trigger.getAttribute("aria-busy")).toBe("true");
    expect(trigger.textContent).toContain(expectedLabel);
    await act(async () => trigger.click());
    expect(document.querySelector("[data-group-menu]")).toBeNull();
  }

  const running = chetConversationStub({
    lifecycle: "running",
    settledLifecycle: "running",
    status: runningStatus(),
  });
  await act(async () =>
    root.render(
      <ChetHeadActions controller={controller({ startingNewAnalyst: true })} chet={running} />,
    ),
  );
  const newSessionTrigger = host.querySelector<HTMLButtonElement>(
    "button[data-group-run-controls]",
  )!;
  expect(newSessionTrigger.disabled).toBe(true);
  expect(newSessionTrigger.getAttribute("aria-busy")).toBe("true");
  expect(newSessionTrigger.textContent).toContain("modals:chet.startingNewSession");
  expect(newSessionTrigger.className).toContain("focus-visible:outline-offset-1");
  expect(newSessionTrigger.parentElement?.className).toContain("ml-1");
  await act(async () => newSessionTrigger.click());
  expect(document.querySelector("[data-group-menu]")).toBeNull();
});

it("disables the status pill while status is uncertain and retries an unconfirmed stop from the menu", async () => {
  const voice = controller({ analystWorking: true });
  const held = chetConversationStub({ lifecycle: "busy", settledLifecycle: "running" });
  await act(async () => root.render(<ChetHeadActions controller={voice} chet={held} />));
  const heldTrigger = host.querySelector<HTMLButtonElement>("button[data-group-run-controls]")!;
  expect(heldTrigger.disabled).toBe(true);

  const pending = chetConversationStub({ lifecycle: "stop_pending" });
  const { item, trigger } = await openMenu(voice, pending);
  expect(trigger.querySelector('.lcd-group-symbol[data-lcd-shape="paused"]')).not.toBeNull();
  expect(item("stop")?.textContent).toBe("modals:chet.lifecycle.retryStop");
  await act(async () => item("stop")!.click());
  expect(pending.stopChet).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
});

it("offers no new session while Chet works, which the session would refuse", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item } = await openMenu(controller({ analystWorking: true }), chet);
  expect(item("new-session")?.disabled).toBe(true);
  expect(item("new-session")?.title).toBe("modals:chet.newSessionWorking");
});

it("includes Edit before destructive Stop in the status menu when provided for compact headers", async () => {
  const onEdit = vi.fn();
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item } = await openMenu(controller(), chet, onEdit);
  expect(
    [...document.querySelectorAll("[data-menu-action]")].map((el) =>
      el.getAttribute("data-menu-action"),
    ),
  ).toEqual(["edit", "new-session", "restart", "stop"]);
  expect(item("edit")?.textContent).toBe("modals:chet.edit.menu");
  await act(async () => item("edit")!.click());
  expect(onEdit).toHaveBeenCalledOnce();
});

it("keeps clear spacing between the unattended label and the switch focus ring on narrow headers", async () => {
  await act(async () => root.render(<ChetUnattendedSwitch />));
  const label = host.querySelector<HTMLLabelElement>("label[data-unattended]");
  expect(label?.className).toContain("gap-1.5");
  expect(label?.className).toContain("sm:gap-2");
});
