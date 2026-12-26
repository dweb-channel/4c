// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { createInstance } from "i18next";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";
import common from "../../i18n/locales/zh/common.json";
import modals from "../../i18n/locales/zh/modals.json";
import { ClearGroupDataDialog } from "./ClearGroupDataDialog";

const previewDeleteGroup = vi.hoisted(() => vi.fn());
vi.mock("../../services/api/groups", () => ({ previewDeleteGroup }));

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

async function open(response: unknown) {
  previewDeleteGroup.mockResolvedValue(response);
  const onConfirm = vi.fn();
  await act(async () =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <ClearGroupDataDialog
          groupId="g_one"
          groupTitle="ts-im"
          isDark={false}
          busy={false}
          onConfirm={onConfirm}
          onCancel={vi.fn()}
        />
      </I18nextProvider>,
    ),
  );
  const button = [...host.querySelectorAll("button")].find(
    (item) => item.textContent === modals.groupClear.clear,
  )!;
  return { button, onConfirm };
}

it("says what is cleared and kept before it can be confirmed", async () => {
  const { button, onConfirm } = await open({
    ok: true,
    result: { shared_member: false, is_owner: false, reclaimable_bytes: 2 * 1024 ** 3 },
  });
  expect(host.textContent).toContain("2.0\u00a0GiB");
  expect(host.textContent).toContain(modals.groupClear.kept);
  expect(host.textContent).toContain(modals.groupClear.redo);
  act(() => button.click());
  expect(onConfirm).toHaveBeenCalledOnce();
});

it.each([
  [{ ok: true, result: { shared_member: true, is_owner: false } }, modals.groupClear.sharedBody],
  [{ ok: true, result: { shared_member: false, is_owner: true } }, modals.groupClear.sharedBody],
  [{ ok: false, error: { code: "x", message: "x" } }, modals.groupClear.failedBody],
])("cannot clear a shared or unchecked Group", async (response, text) => {
  const { button } = await open(response);
  expect(host.textContent).toContain(text);
  expect(button.disabled).toBe(true);
});
