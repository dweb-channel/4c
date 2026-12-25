// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useComposerStore, useGroupStore, useUIStore } from "../../stores";
import { useAttachmentPreviewStore } from "../../stores/useAttachmentPreviewStore";
import type { GroupMeta } from "../../types";
import { useDragDrop } from "../../hooks/useDragDrop";
import { buildChetGroupMentionSuggestions } from "../../pages/chat/chatMentionSuggestions";
import { voiceController } from "../codexVoice/voiceControllerTestSupport";
import { ChetWorkspace } from "./ChetWorkspace";
import { chetConversationStub, chetPanelSettingsProps } from "./chetTestSupport";
import type { ChetRequestItem } from "./chetTimeline";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api/chet", async (original) => ({
  ...(await original<typeof import("../../services/api/chet")>()),
  fetchChetUnattended: vi.fn(async () => ({ ok: true, result: { enabled: false, since: null } })),
}));
vi.mock("../codexVoice/VoiceAnalystTerminal", () => ({ VoiceAnalystTerminal: () => null }));
vi.mock("../../components/LazyMarkdownRenderer", () => ({
  LazyMarkdownRenderer: ({ content }: { content: string }) => <div>{content}</div>,
}));

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
  useComposerStore.setState({ composerFiles: [] });
  useGroupStore.setState({
    groups: [{ group_id: "g_alpha", title: "Alpha", state: "active", running: true } as GroupMeta],
    selectedGroupId: "g_alpha",
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
  vi.restoreAllMocks();
});

function textItem(overrides: Partial<ChetRequestItem>): ChetRequestItem {
  return {
    kind: "request",
    id: "req-1",
    source: "text",
    createdAt: "2026-12-25T01:00:00Z",
    text: "",
    context: null,
    groups: [],
    attachments: [],
    state: "completed",
    outcome: null,
    resultAt: "",
    outcomeShownLater: false,
    notStartedReason: "",
    sourceMissing: false,
    group: null,
    ...overrides,
  };
}

it("renders sent image and file attachments, opens image lightbox, jumps to linked Groups, and keeps legacy context", async () => {
  const onOpenGroup = vi.fn();
  const items: ChetRequestItem[] = [
    textItem({
      id: "req-new",
      text: "@Alpha please inspect",
      groups: [
        { group_id: "g_alpha", group_title: "Alpha", scope_key: null },
        { group_id: "g_gone", group_title: "Deleted", scope_key: null },
      ],
      attachments: [
        {
          path: "attachments/abc-shot.png",
          title: "shot.png",
          mime_type: "image/png",
          bytes: 2048,
          sha256: "abc123",
        },
        {
          path: "attachments/def-report.pdf",
          title: "report.pdf",
          mime_type: "application/pdf",
          bytes: 4096,
          sha256: "def456",
        },
        {
          path: "attachments/svg-diagram.svg",
          title: "diagram.svg",
          mime_type: "image/svg+xml",
          bytes: 1024,
          sha256: "svg789",
        },
        {
          path: "attachments/heic-photo.heic",
          title: "photo.heic",
          mime_type: "image/heic",
          bytes: 3072,
          sha256: "heic111",
        },
        {
          path: "attachments/tiff-scan.tiff",
          title: "scan.tiff",
          mime_type: "image/tiff",
          bytes: 5120,
          sha256: "tiff222",
        },
      ],
    }),
    textItem({
      id: "req-legacy",
      text: "older message",
      context: { group_id: "g_alpha", group_title: "Alpha", scope_key: null },
    }),
    textItem({
      id: "req-attachment-only",
      text: "",
      attachments: [
        {
          path: "attachments/ghi-notes.txt",
          title: "notes.txt",
          mime_type: "text/plain",
          bytes: 120,
          sha256: "ghi789",
        },
      ],
    }),
  ];

  await act(async () =>
    root.render(
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController()}
        chet={chetConversationStub({ items, lifecycle: "running" })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
        onOpenGroup={onOpenGroup}
      />,
    ),
  );

  // Local group chip is clickable and jumps to the group; deleted group is static.
  const alphaChip = host.querySelector<HTMLButtonElement>('button[data-chet-group-chip="g_alpha"]');
  expect(alphaChip).not.toBeNull();
  await act(async () => alphaChip!.click());
  expect(onOpenGroup).toHaveBeenCalledWith("g_alpha");
  expect(host.querySelector('button[data-chet-group-chip="g_gone"]')).toBeNull();
  expect(host.querySelector('span[data-chet-group-chip="g_gone"]')?.textContent).toContain(
    "Deleted",
  );

  // Legacy context still renders on older records.
  expect(host.textContent).toContain("older message");

  // Non-inline attachments (PDF, SVG, HEIC, TIFF) render download links instead of thumbnails.
  const pdfLink = host.querySelector<HTMLAnchorElement>('a[data-chet-attachment-file="def456"]')!;
  expect(pdfLink.getAttribute("href")).toContain("/api/v1/chet/attachments/def456");
  expect(pdfLink.getAttribute("href")).toContain("download=true");
  for (const sha of ["svg789", "heic111", "tiff222", "ghi789"]) {
    expect(host.querySelector(`a[data-chet-attachment-file="${sha}"]`)).not.toBeNull();
    expect(host.querySelector(`button[data-chet-attachment-image="${sha}"]`)).toBeNull();
  }

  // Clicking an image attachment opens the shared AttachmentLightbox with direct Chet URL.
  const imgBtn = host.querySelector<HTMLButtonElement>(
    'button[data-chet-attachment-image="abc123"]',
  )!;
  await act(async () => imgBtn.click());
  expect(useAttachmentPreviewStore.getState().viewing).toMatchObject({
    panelGroupId: "__chet__:default",
    messageKey: "chet-request:req-new",
    index: 0,
  });

  // When a raster thumbnail fails to load (e.g. deleted file), it falls back to a file card.
  const imgEl = imgBtn.querySelector("img")!;
  await act(async () => {
    imgEl.dispatchEvent(new Event("error"));
  });
  expect(host.querySelector('button[data-chet-attachment-image="abc123"]')).toBeNull();
  const fallbackLink = host.querySelector<HTMLAnchorElement>(
    'a[data-chet-attachment-file="abc123"]',
  );
  expect(fallbackLink).not.toBeNull();
  expect(fallbackLink?.getAttribute("href")).toContain("download=true");
});

it("drops files into Chet without leaking into the hidden Group composer behind it", async () => {
  const appendFiles = vi.fn(async (_files: readonly File[]) => {});
  function ShellHarness() {
    // Mirrors the hidden Working Group's global drag-drop hook active behind Chet.
    useDragDrop({ selectedGroupId: "" });
    return (
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController()}
        chet={chetConversationStub({ lifecycle: "running", appendFiles })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />
    );
  }

  await act(async () => root.render(<ShellHarness />));
  const pane = host.querySelector("#codex-voice-conversation-pane")!;
  const file = new File(["hello"], "spec.md", { type: "text/markdown" });
  const dropEvent = new Event("drop", { bubbles: true, cancelable: true }) as DragEvent;
  Object.defineProperty(dropEvent, "dataTransfer", {
    value: { types: ["Files"], items: [{ kind: "file" }], files: [file] },
  });

  await act(async () => {
    pane.dispatchEvent(dropEvent);
  });

  expect(appendFiles).toHaveBeenCalledTimes(1);
  expect(appendFiles.mock.calls[0]![0]).toEqual([file]);
  expect(useComposerStore.getState().composerFiles).toEqual([]);
});

it("prevents browser navigation and sets dropEffect=none when dropping on stopped Chet, during upload, or on Chet header", async () => {
  const appendFiles = vi.fn(async (_files: readonly File[]) => {});
  const file = new File(["data"], "report.pdf", { type: "application/pdf" });
  const dispatchDrag = (target: Element, type: "dragover" | "drop") => {
    const dt = { types: ["Files"], items: [{ kind: "file" }], files: [file], dropEffect: "copy" };
    const event = new Event(type, { bubbles: true, cancelable: true }) as DragEvent;
    Object.defineProperty(event, "dataTransfer", { value: dt });
    act(() => {
      target.dispatchEvent(event);
    });
    return { defaultPrevented: event.defaultPrevented, dropEffect: dt.dropEffect };
  };

  // 1. Stopped Chet conversation pane.
  await act(async () =>
    root.render(
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController()}
        chet={chetConversationStub({
          lifecycle: "stopped",
          settledLifecycle: "stopped",
          appendFiles,
        })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />,
    ),
  );
  const stoppedPane = host.querySelector("#codex-voice-conversation-pane")!;
  expect(dispatchDrag(stoppedPane, "dragover")).toEqual({
    defaultPrevented: true,
    dropEffect: "none",
  });
  expect(dispatchDrag(stoppedPane, "drop").defaultPrevented).toBe(true);
  expect(appendFiles).not.toHaveBeenCalled();

  // 2. Uploading Chet conversation pane.
  await act(async () =>
    root.render(
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController()}
        chet={chetConversationStub({
          lifecycle: "running",
          uploading: { completed: 0, total: 1, currentName: "big.zip" },
          appendFiles,
        })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />,
    ),
  );
  const uploadingPane = host.querySelector("#codex-voice-conversation-pane")!;
  expect(dispatchDrag(uploadingPane, "dragover")).toEqual({
    defaultPrevented: true,
    dropEffect: "none",
  });
  expect(dispatchDrag(uploadingPane, "drop").defaultPrevented).toBe(true);
  expect(appendFiles).not.toHaveBeenCalled();

  // 3. Chet header outside the conversation pane while running.
  await act(async () =>
    root.render(
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController()}
        chet={chetConversationStub({ lifecycle: "running", appendFiles })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />,
    ),
  );
  const header = host.querySelector("[data-chet-workspace] header")!;
  expect(dispatchDrag(header, "dragover")).toEqual({ defaultPrevented: true, dropEffect: "none" });
  expect(dispatchDrag(header, "drop").defaultPrevented).toBe(true);
  expect(appendFiles).not.toHaveBeenCalled();
});

it("uses the shared floating attachment tray on desktop and reserves dynamic headroom above the composer", async () => {
  const txt = new File(["hello"], "note.txt", { type: "text/plain" });
  const img = new File([new Uint8Array([137, 80, 78, 71])], "shot.png", { type: "image/png" });
  let trayHeight = 76;
  const resizeCallbacks: ResizeObserverCallback[] = [];
  const origResizeObserver = globalThis.ResizeObserver;
  class MockResizeObserver {
    private cb: ResizeObserverCallback;
    constructor(cb: ResizeObserverCallback) {
      this.cb = cb;
      resizeCallbacks.push(cb);
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;
  const origGetComputedStyle = window.getComputedStyle.bind(window);
  vi.spyOn(window, "getComputedStyle").mockImplementation((el: Element) => {
    if (el.hasAttribute("data-composer-file-tray")) {
      return { position: "absolute" } as CSSStyleDeclaration;
    }
    return origGetComputedStyle(el);
  });
  const origOffsetHeight = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get() {
      return this.hasAttribute?.("data-composer-file-tray") ? trayHeight : 0;
    },
  });

  try {
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={chetConversationStub({ lifecycle: "running", files: [txt, img] })}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
        />,
      ),
    );
    const box = host.querySelector<HTMLElement>("[data-chet-composer-box]")!;
    const tray = box.querySelector("[data-composer-file-tray]");
    expect(tray).not.toBeNull();
    expect(box.hasAttribute("data-composer-surface")).toBe(true);
    expect(tray?.hasAttribute("data-composer-file-tray-inline")).toBe(false);
    expect(box.style.marginTop).toBe("70px");

    // Multi-row wrap expands headroom to follow the actual tray height.
    trayHeight = 142;
    await act(async () => {
      for (const cb of resizeCallbacks) cb([], {} as ResizeObserver);
    });
    expect(box.style.marginTop).toBe("136px");

    // Removing all files clears headroom back to zero.
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={chetConversationStub({ lifecycle: "running", files: [] })}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
        />,
      ),
    );
    expect(box.style.marginTop).toBe("");
  } finally {
    globalThis.ResizeObserver = origResizeObserver;
    if (origOffsetHeight) {
      Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetHeight);
    }
    vi.restoreAllMocks();
  }
});

it("keeps pinned timeline at the bottom when headroom grows, without pulling scrolled-up readers down", async () => {
  const resizeCallbacks: ResizeObserverCallback[] = [];
  const origResizeObserver = globalThis.ResizeObserver;
  class MockResizeObserver {
    constructor(cb: ResizeObserverCallback) {
      resizeCallbacks.push(cb);
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver = MockResizeObserver as unknown as typeof ResizeObserver;
  try {
    await act(async () =>
      root.render(
        <ChetWorkspace
          {...chetPanelSettingsProps()}
          isActive
          isDark={false}
          isSmallScreen={false}
          controller={voiceController()}
          chet={chetConversationStub({ lifecycle: "running" })}
          onOpenSidebar={vi.fn()}
          onLeave={vi.fn()}
        />,
      ),
    );
    const timeline = host.querySelector<HTMLDivElement>("[data-chet-timeline]")!;
    let scrollTop = 400;
    let clientHeight = 500;
    Object.defineProperty(timeline, "scrollHeight", { configurable: true, get: () => 900 });
    Object.defineProperty(timeline, "clientHeight", {
      configurable: true,
      get: () => clientHeight,
    });
    Object.defineProperty(timeline, "scrollTop", {
      configurable: true,
      get: () => scrollTop,
      set: (value: number) => {
        scrollTop = value;
      },
    });

    // Reader is pinned at the bottom (900 - 500 - 400 = 0 < 80); viewport shrinks for tray headroom.
    await act(async () => {
      timeline.dispatchEvent(new Event("scroll"));
      clientHeight = 420;
      for (const cb of resizeCallbacks) cb([], {} as ResizeObserver);
    });
    expect(scrollTop).toBe(900);

    // Reader scrolls up to inspect earlier history; another resize must not pull them down.
    scrollTop = 120;
    await act(async () => {
      timeline.dispatchEvent(new Event("scroll"));
      clientHeight = 360;
      for (const cb of resizeCallbacks) cb([], {} as ResizeObserver);
    });
    expect(scrollTop).toBe(120);
  } finally {
    globalThis.ResizeObserver = origResizeObserver;
  }
});

it("quietly ignores file drops on sidebar/chrome while on Chet without showing a select-group error", async () => {
  useUIStore.setState({ errorMsg: "" });
  function ShellHarness() {
    useDragDrop({ selectedGroupId: "", disabled: true });
    return (
      <div>
        <aside data-sidebar>Sidebar</aside>
        <footer data-host-bar>Status</footer>
      </div>
    );
  }
  await act(async () => root.render(<ShellHarness />));
  const file = new File(["data"], "report.pdf", { type: "application/pdf" });
  for (const selector of ["aside[data-sidebar]", "footer[data-host-bar]"]) {
    const target = host.querySelector(selector)!;
    const dt = { types: ["Files"], items: [{ kind: "file" }], files: [file], dropEffect: "copy" };
    const over = new Event("dragover", { bubbles: true, cancelable: true }) as DragEvent;
    Object.defineProperty(over, "dataTransfer", { value: dt });
    const drop = new Event("drop", { bubbles: true, cancelable: true }) as DragEvent;
    Object.defineProperty(drop, "dataTransfer", { value: dt });
    await act(async () => {
      target.dispatchEvent(over);
      target.dispatchEvent(drop);
    });
    expect(over.defaultPrevented).toBe(true);
    expect(dt.dropEffect).toBe("none");
    expect(drop.defaultPrevented).toBe(true);
  }
  expect(useUIStore.getState().errorMsg).toBe("");
  expect(useComposerStore.getState().composerFiles).toEqual([]);
});

it("collapses offline read errors into one concise status banner and hides raw Failed to fetch", async () => {
  await act(async () =>
    root.render(
      <ChetWorkspace
        {...chetPanelSettingsProps()}
        isActive
        isDark={false}
        isSmallScreen={false}
        controller={voiceController({ refreshError: "codexVoiceStatusStale", owned: false })}
        chet={chetConversationStub({
          lifecycle: "running",
          historyError: "Failed to fetch",
          statusError: { code: "NETWORK_ERROR", message: "Failed to fetch" },
          composerProblem: {
            code: "NETWORK_ERROR",
            message: "Failed to fetch",
            recoveryOwners: [],
          },
        })}
        onOpenSidebar={vi.fn()}
        onLeave={vi.fn()}
      />,
    ),
  );
  expect(host.textContent).not.toContain("Failed to fetch");
  expect(host.querySelectorAll("[data-codex-voice-status-read]")).toHaveLength(1);
  expect(host.querySelector("[data-codex-voice-status-read]")?.textContent).toContain(
    "codexVoiceStatusStaleLabel",
  );
  expect(host.textContent).not.toContain("chet.historyUnavailable");
  expect(host.textContent).not.toContain("chet.statusUnavailable");
  expect(host.querySelector('[data-chet-composer] [role="alert"]')?.textContent).toContain(
    "modals:chet.composer.networkOffline",
  );
});

it("uses project directory names in Chet @group menu subtitles and only shows group IDs when name and directory collide", () => {
  const groups: GroupMeta[] = [
    {
      group_id: "g_alpha",
      title: "AlphaProject",
      active_scope_url: "/Users/me/work/alpha-repo",
      state: "active",
    },
    { group_id: "g_nodir", title: "SoloGroup", state: "active" },
    {
      group_id: "g_dup1",
      title: "DuplicateLab",
      active_scope_url: "/tmp/ws_dup1/",
      state: "active",
    },
    {
      group_id: "g_dup2",
      title: "DuplicateLab",
      active_scope_url: "/tmp/ws_dup2",
      state: "active",
    },
    { group_id: "g_same_a", title: "Twin", active_scope_url: "/tmp/shared-dir", state: "active" },
    { group_id: "g_same_b", title: "Twin", active_scope_url: "/other/shared-dir", state: "active" },
  ];
  const suggestions = buildChetGroupMentionSuggestions(groups, "g_alpha", "");
  const byId = new Map(suggestions.map((item) => [item.value, item.meta]));
  expect(byId.get("g_alpha")).toBe("alpha-repo");
  expect(byId.get("g_nodir")).toBeUndefined();
  expect(byId.get("g_dup1")).toBe("ws_dup1");
  expect(byId.get("g_dup2")).toBe("ws_dup2");
  expect(byId.get("g_same_a")).toBe("shared-dir · g_same_a");
  expect(byId.get("g_same_b")).toBe("shared-dir · g_same_b");

  // Directory name is searchable.
  expect(
    buildChetGroupMentionSuggestions(groups, "g_alpha", "ws_dup2").map((s) => s.value),
  ).toEqual(["g_dup2"]);
});
