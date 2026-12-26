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

it("disables delete while checking and allows cancel", () => {
  const onCancel = vi.fn();
  const onPlain = vi.fn();
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <DeleteGroupConfirmModal
          isOpen
          isDark={false}
          busy={false}
          phase="checking"
          groupTitle="ts-im"
          preview={null}
          onConfirmPlain={onPlain}
          onConfirmAuto={vi.fn()}
          onConfirmDeleteFolder={vi.fn()}
          onConfirmKeepFolder={vi.fn()}
          onCancel={onCancel}
        />
      </I18nextProvider>,
    ),
  );
  expect(host.textContent).toContain("正在检查");
  const buttons = [...host.querySelectorAll("button")];
  const deleteBtn = buttons.find((b) => b.textContent === modals.groupDelete.delete)!;
  const cancelBtn = buttons.find((b) => b.textContent === common.cancel)!;
  expect(deleteBtn.disabled).toBe(true);
  act(() => cancelBtn.click());
  expect(onCancel).toHaveBeenCalledOnce();
  expect(onPlain).not.toHaveBeenCalled();
});

it("explains that the folder will be kept when preview fails", () => {
  const onKeep = vi.fn();
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <DeleteGroupConfirmModal
          isOpen
          isDark={false}
          busy={false}
          phase="preview_failed"
          groupTitle="ts-im"
          preview={null}
          onConfirmPlain={vi.fn()}
          onConfirmAuto={vi.fn()}
          onConfirmDeleteFolder={vi.fn()}
          onConfirmKeepFolder={onKeep}
          onCancel={vi.fn()}
        />
      </I18nextProvider>,
    ),
  );
  expect(host.textContent).toContain("没能检查文件夹，会先保留");
  const buttons = [...host.querySelectorAll("button")];
  const deleteBtn = buttons.find((b) => b.textContent === modals.groupDelete.delete)!;
  expect(deleteBtn.disabled).toBe(false);
  act(() => deleteBtn.click());
  expect(onKeep).toHaveBeenCalledOnce();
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
      { path: ".git/", kind: "dir", reason: "ignored" },
      { path: "node_modules/", kind: "dir", reason: "ignored" },
      { path: ".env", kind: "file", reason: "ignored" },
      {
        path: "packages/very-long-workspace-name/src/components/nested/deeply/ComponentA.tsx",
        kind: "file",
        reason: "unsaved",
      },
      { path: "src/b.ts", kind: "file", reason: "unsaved" },
      { path: "src/c.ts", kind: "file", reason: "unsaved" },
      { path: "src/d.ts", kind: "file", reason: "unsaved" },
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
          phase="ready"
          groupTitle="ts-im"
          preview={preview}
          onConfirmPlain={vi.fn()}
          onConfirmAuto={vi.fn()}
          onConfirmDeleteFolder={onDeleteFolder}
          onConfirmKeepFolder={onKeepFolder}
          onCancel={vi.fn()}
        />
      </I18nextProvider>,
    ),
  );
  expect(host.textContent).toContain(".git/");
  expect(host.textContent).toContain("node_modules/");
  expect(host.textContent).toContain(".env");
  expect(host.textContent).not.toContain("src/d.ts");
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
          phase="ready"
          groupTitle="ts-im"
          preview={preview}
          onConfirmPlain={vi.fn()}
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

it("says what a plain delete removes and frees, with or without a reported size", () => {
  const render = (reclaimable_bytes?: number) =>
    act(() =>
      root.render(
        <I18nextProvider i18n={i18n}>
          <DeleteGroupConfirmModal
            isOpen
            isDark={false}
            busy={false}
            phase="ready"
            groupTitle="ts-im"
            preview={{
              group_id: "g_plain",
              shared_member: false,
              is_owner: false,
              has_managed_workspace: false,
              safe_to_delete_workspace: false,
              owner_reachable: false,
              unsynced_total: 0,
              reclaimable_bytes,
            }}
            onConfirmPlain={vi.fn()}
            onConfirmAuto={vi.fn()}
            onConfirmDeleteFolder={vi.fn()}
            onConfirmKeepFolder={vi.fn()}
            onCancel={vi.fn()}
          />
        </I18nextProvider>,
      ),
    );
  render(1.5 * 1024 ** 3);
  expect(host.textContent).toContain("释放约 1.5\u00a0GiB");
  expect(host.textContent).toContain(modals.groupDelete.projectKept);
  render();
  expect(host.textContent).toContain(modals.groupDelete.dataBody);
  expect(host.textContent).not.toContain("释放约");
});
