// @vitest-environment happy-dom
import { createInstance } from "i18next";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";
import enModals from "../../i18n/locales/en/modals.json";
import * as sharedGroups from "../../features/sharedGroups/sharedGroupApi";
import { useGroupStore, useUIStore } from "../../stores";
import { CreateGroupModal, type CreateGroupModalProps } from "./CreateGroupModal";

const i18n = createInstance();
let host: HTMLDivElement;
let root: Root;

beforeAll(async () => {
  await i18n
    .use(initReactI18next)
    .init({
      lng: "en",
      resources: { en: { modals: enModals } },
      defaultNS: "modals",
      interpolation: { escapeValue: false },
    });
});

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  useUIStore.setState(useUIStore.getInitialState(), true);
});

function Harness(props: Partial<CreateGroupModalProps>) {
  const [path, setPath] = useState("");
  const [name, setName] = useState("");
  return (
    <CreateGroupModal
      isOpen
      isDark={false}
      busy=""
      dirSuggestions={[]}
      dirItems={[]}
      currentDir=""
      parentDir={null}
      showDirBrowser={false}
      createGroupPath={path}
      setCreateGroupPath={setPath}
      createGroupName={name}
      setCreateGroupName={setName}
      creatingDirectory={false}
      onFetchDirContents={vi.fn()}
      onCreateDirectory={async () => false}
      onCreateGroup={vi.fn()}
      onClose={vi.fn()}
      onCancelAndReset={vi.fn()}
      {...props}
    />
  );
}

function inputs(): { path: HTMLInputElement; name: HTMLInputElement } {
  const path = document.querySelector<HTMLInputElement>(
    `input[placeholder="${enModals.createGroup.pathPlaceholder}"]`,
  );
  const name = document.querySelector<HTMLInputElement>(
    `input[placeholder="${enModals.createGroup.groupNamePlaceholder}"]`,
  );
  if (!path || !name) throw new Error("create group inputs not found");
  return { path, name };
}

async function typeInto(input: HTMLInputElement, text: string) {
  const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  for (const char of text) {
    await act(async () => {
      setValue?.call(input, input.value + char);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
  }
}

async function replaceValue(input: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const setValue = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), "value")?.set;
  await act(async () => {
    setValue?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

async function mount(props: Partial<CreateGroupModalProps> = {}) {
  await act(async () =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <Harness {...props} />
      </I18nextProvider>,
    ),
  );
}

function button(label: string) {
  const target = Array.from(document.querySelectorAll("button")).find(
    (item) => item.textContent === label && !item.closest("[hidden]"),
  );
  if (!target) throw new Error(`Missing button: ${label}`);
  return target;
}

it("selects Join by click and keyboard and only shows the create footer on the blank tab", async () => {
  useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  await mount({ onSelectGroup: vi.fn() });
  const blank = button(enModals.createGroup.blankStart);
  const join = button(enModals.joinShared.tab);
  const create = button(enModals.createGroup.createGroup);
  await act(async () => join.click());
  expect(join.getAttribute("aria-selected")).toBe("true");
  expect(document.getElementById(join.getAttribute("aria-controls")!)?.hidden).toBe(false);
  expect(button(enModals.joinShared.join).disabled).toBe(true);
  expect(document.body.textContent).not.toContain(enModals.createGroup.subtitle);
  expect(create.isConnected).toBe(false);
  await act(async () => blank.click());
  expect(blank.getAttribute("aria-selected")).toBe("true");
  expect(button(enModals.createGroup.createGroup)).toBeDefined();
  await act(async () => {
    blank.focus();
    blank.dispatchEvent(new KeyboardEvent("keydown", { key: "End", bubbles: true }));
  });
  expect(join.getAttribute("aria-selected")).toBe("true");
  await act(async () => useUIStore.setState({ webReadOnly: true }));
  expect(blank.getAttribute("aria-selected")).toBe("true");
  expect(join.getAttribute("aria-disabled")).toBe("true");
  expect(document.querySelector("textarea")).toBeNull();
});

it("refreshes the sidebar when a shared Group joins", async () => {
  useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  const refresh = vi.spyOn(useGroupStore.getState(), "refreshGroups").mockResolvedValue();
  const onSelectGroup = vi.fn();
  const group_id = "g_joined";
  vi.spyOn(sharedGroups, "sharedAction").mockResolvedValue({ ok: true, result: { group_id } });
  vi.spyOn(sharedGroups, "readSharedStatus").mockResolvedValue({
    ok: true,
    result: { groups: [{ group_id, shared: true }], joining: [], addresses: [] },
  });
  await mount({ onSelectGroup });
  await act(async () => button(enModals.joinShared.tab).click());
  await replaceValue(document.querySelector("textarea")!, "cccc-group:test");
  await act(async () => button(enModals.joinShared.join).click());
  expect(onSelectGroup).toHaveBeenCalledWith(group_id);
  expect(refresh).toHaveBeenCalledTimes(1);
});

it.each([
  { isWebAdmin: false },
  { isWebAdmin: true, webReadOnly: true },
  { isWebAdmin: true, busy: "create" },
  { isWebAdmin: true, creatingDirectory: true },
  { isWebAdmin: true, onSelectGroup: undefined },
])(
  "blocks Join without permission, a selection handler, or while creating: %o",
  async ({ isWebAdmin, webReadOnly = false, ...props }) => {
    useUIStore.setState({ isWebAdmin, webReadOnly });
    await mount({ onSelectGroup: vi.fn(), ...props });
    const join = button(enModals.joinShared.tab);
    expect(join.getAttribute("aria-disabled")).toBe("true");
    await act(async () => join.click());
    expect(button(enModals.createGroup.blankStart).getAttribute("aria-selected")).toBe("true");
    expect(document.querySelector("textarea")).toBeNull();
  },
);

it("keeps a group name the user typed when the path changes", async () => {
  await mount();
  await typeInto(inputs().path, "/tmp/demo");
  await replaceValue(inputs().name, "My team");
  await typeInto(inputs().path, "_two");
  expect(inputs().path.value).toBe("/tmp/demo_two");
  expect(inputs().name.value).toBe("My team");
});
