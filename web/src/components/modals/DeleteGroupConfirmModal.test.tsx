// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { createInstance } from "i18next";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";
import common from "../../i18n/locales/zh/common.json";
import modals from "../../i18n/locales/zh/modals.json";
import { DeleteGroupConfirmModal } from "./DeleteGroupConfirmModal";
import type { GroupDeletePreview } from "../../services/api/groups";

const i18n = createInstance();
let host: HTMLDivElement;
let root: Root;

beforeAll(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  await i18n.init({
    lng: "zh",
    resources: { zh: { modals, common } },
    interpolation: { escapeValue: false },
  });
});

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

it("lists unsynced files and collapsed directories with delete-together and keep-folder choices", () => {
  const onDeleteFolder = vi.fn();
  const onKeepFolder = vi.fn();
  const preview: GroupDeletePreview = {
    group_id: "g_shared",
    shared_member: true,
    is_owner: false,
    has_managed_workspace: true,
    safe_to_delete_workspace: false,
    owner_reachable: true,
    unsynced_total: 8,
    unsynced_items: [
      { path: "node_modules/", kind: "dir", reason: "ignored" },
      { path: ".env", kind: "file", reason: "ignored" },
      { path: "src/a.ts", kind: "file", reason: "unsaved" },
      { path: "src/b.ts", kind: "file", reason: "unsaved" },
      { path: "src/c.ts", kind: "file", reason: "unsaved" },
      { path: "src/d.ts", kind: "file", reason: "unsaved" },
      { path: "src/e.ts", kind: "file", reason: "unsaved" },
    ],
    workspace_fingerprint: "fp123",
  };
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <DeleteGroupConfirmModal
          isOpen
          isDark={false}
          busy={false}
          groupTitle="ts-im"
          preview={preview}
          onConfirmAuto={vi.fn()}
          onConfirmDeleteFolder={onDeleteFolder}
          onConfirmKeepFolder={onKeepFolder}
          onCancel={vi.fn()}
        />
      </I18nextProvider>,
    ),
  );
  expect(host.textContent).toContain("node_modules/");
  expect(host.textContent).toContain(".env");
  expect(host.textContent).not.toContain("src/e.ts");
  expect(host.textContent).toContain("2");

  const buttons = [...host.querySelectorAll("button")];
  const keepBtn = buttons.find((b) => b.textContent?.includes(modals.groupDelete.keepFolder));
  const deleteBtn = buttons.find((b) => b.textContent?.includes(modals.groupDelete.deleteTogether));
  act(() => keepBtn!.click());
  act(() => deleteBtn!.click());
  expect(onKeepFolder).toHaveBeenCalledOnce();
  expect(onDeleteFolder).toHaveBeenCalledOnce();
});

it("shows compact auto-delete confirmation when everything is synced", () => {
  const onAuto = vi.fn();
  const preview: GroupDeletePreview = {
    group_id: "g_clean",
    shared_member: true,
    is_owner: false,
    has_managed_workspace: true,
    safe_to_delete_workspace: true,
    owner_reachable: true,
    unsynced_total: 0,
    unsynced_items: [],
    workspace_fingerprint: "fp456",
  };
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <DeleteGroupConfirmModal
          isOpen
          isDark={false}
          busy={false}
          groupTitle="ts-im"
          preview={preview}
          onConfirmAuto={onAuto}
          onConfirmDeleteFolder={vi.fn()}
          onConfirmKeepFolder={vi.fn()}
          onCancel={vi.fn()}
        />
      </I18nextProvider>,
    ),
  );
  const buttons = [...host.querySelectorAll("button")];
  const deleteBtn = buttons.find((b) => b.textContent === modals.groupDelete.delete);
  act(() => deleteBtn!.click());
  expect(onAuto).toHaveBeenCalledOnce();
});
