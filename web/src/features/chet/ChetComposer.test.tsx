// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { ComposerGroupMentionToken } from "../../hooks/composerGroupMentions";
import { useComposerStore, useGroupStore } from "../../stores";
import type { GroupMeta } from "../../types";

import { ChetComposer } from "./ChetComposer";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const GROUPS: GroupMeta[] = [
  { group_id: "g_alpha", title: "Alpha", state: "active", running: true } as GroupMeta,
  { group_id: "g_beta", title: "Beta", state: "active", running: false } as GroupMeta,
  { group_id: "g_gamma", title: "Gamma", state: "active", running: false } as GroupMeta,
];

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  useGroupStore.setState({
    groups: GROUPS,
    groupOrder: ["g_alpha", "g_beta", "g_gamma"],
    selectedGroupId: "g_beta",
  });
  useComposerStore.setState({
    composerText: "work group draft",
    composerGroupMentionTokens: [],
    composerAgentMentionTokens: [],
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const renderControlled = (options: {
  initialDraft?: string;
  initialTokens?: ComposerGroupMentionToken[];
  files?: File[];
  uploading?: { completed: number; total: number; currentName: string } | null;
  onSend?: () => void;
  onAppendFiles?: (files: readonly File[]) => void;
}) => {
  const state = {
    draft: options.initialDraft ?? "",
    tokens: options.initialTokens ?? ([] as ComposerGroupMentionToken[]),
  };
  function Wrapper() {
    const [draft, setDraft] = useState(state.draft);
    const [tokens, setTokens] = useState(state.tokens);
    state.draft = draft;
    state.tokens = tokens;
    return (
      <ChetComposer
        draft={draft}
        groupTokens={tokens}
        files={options.files ?? []}
        uploading={options.uploading ?? null}
        storageAvailable={true}
        problem={null}
        duplicateRisk={false}
        onText={setDraft}
        onGroupTokens={setTokens}
        onAppendFiles={options.onAppendFiles}
        onSend={options.onSend ?? (() => undefined)}
        onDismissProblem={() => undefined}
        onReviewRecovery={() => undefined}
      />
    );
  }
  return { state, mount: () => act(async () => root.render(<Wrapper />)) };
};

const press = (init: KeyboardEventInit) =>
  act(async () => {
    host
      .querySelector("textarea")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
  });

const typeText = async (value: string, caret = value.length) => {
  const input = host.querySelector("textarea")!;
  await act(async () => {
    input.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      input,
      value,
    );
    input.setSelectionRange(caret, caret);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

it("sends on bare Enter and Ctrl/Cmd+Enter, while Shift+Enter and Alt+Enter keep a new line", async () => {
  const onSend = vi.fn();
  await renderControlled({ initialDraft: "Draft", onSend }).mount();
  await press({ shiftKey: true });
  await press({ altKey: true });
  expect(onSend).not.toHaveBeenCalled();
  await press({});
  await press({ ctrlKey: true });
  await press({ metaKey: true });
  expect(onSend).toHaveBeenCalledTimes(3);
});

it("does not render any auto-attached group tag and keeps group composer store isolated", async () => {
  const harness = renderControlled({});
  await harness.mount();
  expect(host.querySelector("[data-chet-context-tag]")).toBeNull();
  expect(host.querySelector("textarea")!.title).toBe("chat:sendKeyEnter");
  expect(useComposerStore.getState().composerText).toBe("work group draft");
});

it("lists local Groups on @ with current Group first, inserts highlighted @name, and removes link on delete", async () => {
  const harness = renderControlled({});
  await harness.mount();

  // Typing "#" must not open Chet's mention menu.
  await typeText("#");
  expect(document.querySelectorAll('[role="option"]')).toHaveLength(0);

  // Typing "@" lists local Groups: selected Group (Beta) first, then sidebar order (Alpha, Gamma).
  await typeText("@");
  const options = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'));
  expect(options.map((el) => el.textContent)).toEqual([
    expect.stringContaining("Beta"),
    expect.stringContaining("Alpha"),
    expect.stringContaining("Gamma"),
  ]);
  expect(options[0].textContent).toContain("@");

  // Search narrows suggestions.
  await typeText("@gam");
  const filtered = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'));
  expect(filtered).toHaveLength(1);
  expect(filtered[0].textContent).toContain("Gamma");

  // Selecting inserts "@Gamma " and highlights it in the overlay without touching Group composer store.
  await act(async () => filtered[0].click());
  expect(harness.state.draft).toBe("@Gamma ");
  expect(harness.state.tokens).toMatchObject([{ groupId: "g_gamma", token: "@Gamma" }]);
  expect(host.querySelector('[data-composer-mention="group"]')?.textContent).toBe("@Gamma");
  expect(useComposerStore.getState().composerText).toBe("work group draft");

  // Editing away part of "@Gamma" unlinks the group token.
  await typeText("@Gamm");
  expect(harness.state.tokens).toEqual([]);
  expect(host.querySelector('[data-composer-mention="group"]')).toBeNull();
});

it("allows attachment-only sends, handles clipboard paste, and shows upload progress", async () => {
  const onSend = vi.fn();
  const onAppendFiles = vi.fn();
  const img = new File(["png"], "shot.png", { type: "image/png" });

  await renderControlled({ initialDraft: "", files: [img], onSend, onAppendFiles }).mount();

  const submit = host.querySelector<HTMLButtonElement>('button[type="submit"]')!;
  expect(submit.disabled).toBe(false);
  expect(host.querySelector("[data-composer-file-tray]")).not.toBeNull();
  await act(async () => submit.click());
  expect(onSend).toHaveBeenCalledOnce();

  // Paste screenshot into textarea forwards to onAppendFiles.
  const pasteEvent = new Event("paste", { bubbles: true, cancelable: true }) as ClipboardEvent;
  Object.defineProperty(pasteEvent, "clipboardData", {
    value: { items: [{ kind: "file", getAsFile: () => img }], files: [img] },
  });
  await act(async () => {
    host.querySelector("textarea")!.dispatchEvent(pasteEvent);
  });
  expect(onAppendFiles).toHaveBeenCalled();

  // Uploading disables submit, makes textarea read-only, suppresses @ menu, offers cancel, and restores focus on end.
  const onCancelUpload = vi.fn();
  function UploadToggleHarness({
    uploading,
  }: {
    uploading: { completed: number; total: number; currentName: string } | null;
  }) {
    const [draft, setDraft] = useState("keep me");
    return (
      <ChetComposer
        draft={draft}
        files={[img]}
        uploading={uploading}
        onCancelUpload={onCancelUpload}
        storageAvailable={true}
        problem={null}
        duplicateRisk={false}
        onText={setDraft}
        onSend={onSend}
        onDismissProblem={() => undefined}
        onReviewRecovery={() => undefined}
      />
    );
  }

  await act(async () =>
    root.render(
      <UploadToggleHarness uploading={{ completed: 0, total: 1, currentName: "shot.png" }} />,
    ),
  );
  const textarea = host.querySelector("textarea")!;
  expect(textarea.readOnly).toBe(true);
  expect(host.querySelector<HTMLButtonElement>('button[type="submit"]')!.disabled).toBe(true);
  expect(host.querySelector("[data-chet-upload-progress]")).not.toBeNull();
  await typeText("keep me @");
  expect(document.querySelectorAll('[role="option"]')).toHaveLength(0);

  const cancelBtn = host.querySelector<HTMLButtonElement>("[data-chet-upload-cancel]")!;
  expect(cancelBtn).not.toBeNull();
  await act(async () => cancelBtn.click());
  expect(onCancelUpload).toHaveBeenCalledOnce();

  await act(async () => root.render(<UploadToggleHarness uploading={null} />));
  expect(textarea.readOnly).toBe(false);
  expect(document.activeElement).toBe(textarea);
});

it("shows a limit notice via the hook callback when adding an 11th unique @group", async () => {
  const elevenGroups: GroupMeta[] = Array.from({ length: 11 }, (_, idx) => ({
    group_id: `g_${idx + 1}`,
    title: `Group${idx + 1}`,
    state: "active",
    running: false,
  })) as GroupMeta[];
  useGroupStore.setState({
    groups: elevenGroups,
    groupOrder: elevenGroups.map((group) => group.group_id),
    selectedGroupId: "g_1",
  });
  let draft = "";
  const tokens: ComposerGroupMentionToken[] = [];
  for (let i = 0; i < 10; i += 1) {
    const label = `@Group${i + 1}`;
    const start = draft.length;
    draft += `${label} `;
    tokens.push({ groupId: `g_${i + 1}`, token: label, start, end: start + label.length });
  }
  const harness = renderControlled({ initialDraft: draft, initialTokens: tokens });
  await harness.mount();

  await typeText(`${draft}@Group11`);
  const option = document.querySelector<HTMLElement>('[role="option"]')!;
  expect(option.textContent).toContain("Group11");
  await act(async () => option.click());

  expect(host.querySelector('[role="alert"]')?.textContent).toContain(
    "modals:chet.composer.maxGroups",
  );
  expect(harness.state.tokens).toHaveLength(10);
});

it("re-highlights the filtered match after narrowing @group suggestions so Enter selects multiple groups", async () => {
  const harness = renderControlled({});
  await harness.mount();

  // First select the default top group (Beta).
  await typeText("@");
  await act(async () => {
    host
      .querySelector("textarea")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }),
      );
  });
  expect(harness.state.tokens.map((token) => token.groupId)).toEqual(["g_beta"]);

  // Narrow a second @ mention to a non-first group (Alpha) and verify highlight settles on Alpha.
  await typeText(`${harness.state.draft}@`);
  await typeText(`${harness.state.draft}Alpha`);
  await act(async () => {
    await Promise.resolve();
  });
  const option = document.querySelector<HTMLElement>('[role="option"]')!;
  expect(option.textContent).toContain("Alpha");
  expect(option.getAttribute("aria-selected")).toBe("true");

  await act(async () => {
    host
      .querySelector("textarea")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }),
      );
  });
  expect(harness.state.tokens.map((token) => token.groupId)).toEqual(["g_beta", "g_alpha"]);
});
