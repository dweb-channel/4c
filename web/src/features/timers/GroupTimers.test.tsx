// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { GroupTimers } from "./GroupTimers";
import { useGroupTimers } from "./useGroupTimers";

const api = vi.hoisted(() => ({ fetchAutomation: vi.fn(), manageAutomation: vi.fn() }));
vi.mock("../../services/api/context", () => api);
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));

const rule = (id: string, enabled = true) => ({
  id,
  enabled,
  trigger: { kind: "interval", every_seconds: 900 },
  action: { kind: "notify", title: id, message: "" },
});

function Harness() {
  const timers = useGroupTimers(["g1"]);
  return <GroupTimers groups={[{ id: "g1" }]} timers={timers} emptyText="none" onOpen={() => {}} />;
}

let root: Root;
let container: HTMLDivElement;

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  // The Host's clock is an hour ahead of this page's.
  const host = Date.now() + 3_600_000;
  const at = (minutes: number) => new Date(host + minutes * 60_000).toISOString();
  api.fetchAutomation.mockResolvedValue({
    ok: true,
    result: {
      ruleset: {
        rules: [rule("off", false), rule("later"), rule("done"), rule("unheard"), rule("soon")],
        snippets: {},
      },
      status: {
        later: { next_fire_at: at(50) },
        soon: { next_fire_at: at(10) },
        done: { completed: true },
        unheard: { next_fire_at: "", suppressed_reason: "no_recipient" },
      },
      version: 1,
      server_now: new Date(host).toISOString(),
    },
  });
  container = document.body.appendChild(document.createElement("div"));
  root = createRoot(container);
  await act(async () => root.render(<Harness />));
});

afterEach(() => {
  act(() => root.unmount());
  container.remove();
  vi.clearAllMocks();
});

const names = () =>
  [...container.querySelectorAll("[data-timer]")].map((row) => row.getAttribute("data-timer"));
const toggle = (name: string) =>
  container.querySelector<HTMLInputElement>(`[data-timer="${name}"] input`)!;

it("lists the next timer first, by the Host's clock, folds those off and leaves finished ones out", async () => {
  expect(names()).toEqual(["soon", "later", "unheard"]);
  expect(container.querySelector('[data-timer="unheard"]')?.textContent).toContain(
    "chat:timers.noRecipient",
  );
  expect(container.querySelector('[data-timer="soon"]')?.textContent).toContain("in 10 minutes");
  await act(async () => container.querySelector<HTMLButtonElement>("[data-timers-off]")!.click());
  expect(names()).toEqual(["soon", "later", "unheard", "off"]);
});

it("puts the switch back and says so when the change was not saved", async () => {
  api.manageAutomation.mockResolvedValue({ ok: false, error: { code: "x", message: "x" } });
  await act(async () => toggle("soon").click());
  expect(api.manageAutomation).toHaveBeenCalledWith("g1", [
    { type: "set_rule_enabled", rule_id: "soon", enabled: false },
  ]);
  expect(toggle("soon").checked).toBe(true);
  expect(container.querySelector('[role="alert"]')).not.toBeNull();
});
