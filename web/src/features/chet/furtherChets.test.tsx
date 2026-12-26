// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { FurtherChet } from "../../services/api/chets";

const api = vi.hoisted(() => ({
  fetchChets: vi.fn(),
  createChet: vi.fn(),
  renameChet: vi.fn(),
  deleteChet: vi.fn(),
}));
vi.mock("../../services/api/chets", async (original) => ({
  ...(await original<typeof import("../../services/api/chets")>()),
  ...api,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

import { chetRoute } from "../../services/api/chets";
import { useChetsStore } from "../../stores/useChetsStore";
import { ChetCreateDialog } from "./ChetCreateDialog";
import { ChetDeleteSettings } from "./ChetIdentitySettings";
import { loadChetDraft, loadChetPending, chetStorageKeys, saveChetDraft } from "./chetDraft";
import { saveChetPending } from "./chetDraft";

const ops: FurtherChet = {
  id: "ops",
  name: "Ops",
  folder: "/home/chets/ops",
  runtime: "codex",
  created_at: "2026-01-01T00:00:00Z",
};
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  localStorage.clear();
  useChetsStore.setState({ chets: [ops], summaries: {} });
  Object.values(api).forEach((mock) => mock.mockReset());
  api.fetchChets.mockResolvedValue({ ok: true, result: { chets: [ops] } });
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

it("reaches the first Chet on its own routes and another through its ID", () => {
  expect(chetRoute("/chet/status")).toBe("/api/v1/chet/status");
  expect(chetRoute("/chet/status", "ops")).toBe("/api/v1/chets/ops/chet/status");
});

it("keeps each Chet's draft and unsettled sends apart", () => {
  const own = chetStorageKeys("ops");
  saveChetDraft("first");
  saveChetDraft("second", own);
  saveChetPending(
    { id: "a", request: { text: "x", context: null }, state: "unknown", createdAt: "1" },
    own,
  );
  expect(loadChetDraft()).toBe("first");
  expect(loadChetDraft(own)).toBe("second");
  expect(loadChetPending()).toEqual([]);
  expect(loadChetPending(own).map((entry) => entry.id)).toEqual(["a"]);
});

const type = async (input: HTMLInputElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

it("creates a Chet from a name and a Runtime, and keeps the form when the name is taken", async () => {
  const onCreated = vi.fn();
  await act(async () =>
    root.render(
      <ChetCreateDialog
        isDark={false}
        defaultRuntime="antigravity"
        onClose={vi.fn()}
        onCreated={onCreated}
      />,
    ),
  );
  expect(document.querySelectorAll("#chet-create-title")).toHaveLength(1);
  const input = document.querySelector<HTMLInputElement>("form input")!;
  const submit = () =>
    act(async () => document.querySelector<HTMLButtonElement>('[type="submit"]')!.click());
  await type(input, " Ops ");
  api.createChet.mockResolvedValueOnce({
    ok: false,
    error: { code: "chet_name_taken", message: "" },
  });
  await submit();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("chet.manage.nameTaken");
  expect(onCreated).not.toHaveBeenCalled();
  api.createChet.mockResolvedValueOnce({ ok: true, result: { chet: ops } });
  await submit();
  expect(api.createChet).toHaveBeenLastCalledWith(
    "Ops",
    expect.objectContaining({ runtime: "antigravity", runtime_mode: "acp" }),
  );
  expect(onCreated).toHaveBeenCalledWith("ops");
});

it("deletes only after the user agrees", async () => {
  const onDeleted = vi.fn();
  await act(async () =>
    root.render(<ChetDeleteSettings onBusyChange={vi.fn()} chet={ops} onDeleted={onDeleted} />),
  );
  const remove = host.querySelector<HTMLButtonElement>("[data-chet-delete]")!;
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  window.confirm = confirm;
  await act(async () => remove.click());
  expect(api.deleteChet).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  api.deleteChet.mockResolvedValue({ ok: true, result: { id: "ops", folder: ops.folder } });
  await act(async () => remove.click());
  expect(api.deleteChet).toHaveBeenCalledWith("ops");
  expect(onDeleted).toHaveBeenCalledOnce();
  vi.unstubAllGlobals();
});
