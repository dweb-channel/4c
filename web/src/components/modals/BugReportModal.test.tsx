// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { BugReportModal, type BugReportModalProps } from "./BugReportModal";
import {
  BUG_REPORT_NEW_ISSUE_URL,
  MAX_GITHUB_ISSUE_URL_CHARS,
  buildBugReportMarkdown,
  buildDiagnosticsMarkdown,
  buildGithubIssueUrl,
  formatRuntimeSummary,
} from "./bugReportModel";
import type { BugReportContext } from "../../services/api/diagnostics";

const { fetchBugReportContextMock, copyTextToClipboardMock } = vi.hoisted(() => ({
  fetchBugReportContextMock: vi.fn(),
  copyTextToClipboardMock: vi.fn(),
}));

const mockT = (key: string, params?: Record<string, unknown>) =>
  params ? `${key}:${JSON.stringify(params)}` : key;
const mockI18n = { language: "zh", resolvedLanguage: "zh" };

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: mockT, i18n: mockI18n }) }));

vi.mock("../../services/api/diagnostics", () => ({
  fetchBugReportContext: (...args: unknown[]) => fetchBugReportContextMock(...args),
}));

vi.mock("../../utils/copy", () => ({
  copyTextToClipboard: (...args: unknown[]) => copyTextToClipboardMock(...args),
}));

const sampleContext: BugReportContext = {
  web_version: "0.5.7",
  daemon_version: "0.5.7",
  os: "macos",
  arch: "aarch64",
  developer_mode: false,
  active_runtimes: [
    { runtime: "antigravity", runtime_mode: "acp", runner: "headless", running: true, count: 2 },
  ],
  log_excerpt: [
    "[daemon] WARN actor_busy in [REDACTED:path]",
    "[web] ERROR connect failed [REDACTED:url]",
  ],
  log_total_candidates: 40,
  log_warn_error_count: 2,
  redacted_hits: 3,
};

let root: Root | null = null;
let host: HTMLDivElement | null = null;

async function flushMicrotasks() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

async function mount(overrides: Partial<BugReportModalProps> = {}) {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  const props: BugReportModalProps = {
    isOpen: true,
    isDark: false,
    groupId: "g_demo",
    onClose: vi.fn(),
    ...overrides,
  };
  await act(async () => {
    root!.render(<BugReportModal {...props} />);
  });
  await flushMicrotasks();
  return props;
}

afterEach(async () => {
  await act(async () => {
    root?.unmount();
  });
  host?.remove();
  root = null;
  host = null;
  vi.clearAllMocks();
  vi.restoreAllMocks();
});

describe("bugReportModel", () => {
  it("formats runtime summary and redacted diagnostics markdown safely", () => {
    expect(formatRuntimeSummary(sampleContext)).toBe("antigravity (acp) ×2");
    const md = buildDiagnosticsMarkdown(sampleContext, "zh");
    expect(md).toContain("- Version: web v0.5.7 / daemon v0.5.7 (match)");
    expect(md).toContain("- OS: macos (aarch64)");
    expect(md).toContain("- Active Runtimes: antigravity (acp) ×2");
    expect(md).toContain("- Developer Mode: off");
    expect(md).toContain("[daemon] WARN actor_busy in [REDACTED:path]");
    expect(md).toContain("Showing 2 of 40 recent lines");
  });

  it("uses client-only fallback markdown when diagnostics context is null", () => {
    const md = buildDiagnosticsMarkdown(null, "en");
    expect(md).toContain("Diagnostics: unavailable (client-only fallback)");
    expect(md).toContain("- UI Language: en");
  });

  it("truncates overly long GitHub issue URLs cleanly and marks bodyTruncated", () => {
    const body = buildBugReportMarkdown({
      kind: "bug",
      description: "Repro:\n" + "x".repeat(12_000),
      includeDiagnostics: false,
      diagnosticsMarkdown: "",
    });
    const res = buildGithubIssueUrl({ kind: "bug", title: "Long bug", body });
    expect(res.bodyTruncated).toBe(true);
    expect(res.url.startsWith(`${BUG_REPORT_NEW_ISSUE_URL}?`)).toBe(true);
    expect(res.url.length).toBeLessThanOrEqual(MAX_GITHUB_ISSUE_URL_CHARS);
    const parsed = new URL(res.url);
    expect(parsed.searchParams.get("labels")).toBe("bug");
    expect(parsed.searchParams.get("title")).toBe("Long bug");
    expect(parsed.searchParams.get("body")).not.toContain("copied to your clipboard");
  });

  it("bounds long multi-byte titles and avoids a partial Unicode character", () => {
    const result = buildGithubIssueUrl({
      kind: "bug",
      title: "测试".repeat(500),
      body: "😀".repeat(2000),
    });
    expect(result.url.length).toBeLessThanOrEqual(MAX_GITHUB_ISSUE_URL_CHARS);
    expect(new URL(result.url).searchParams.get("body")).not.toContain("\uFFFD");
  });
});

async function includeLogs() {
  await act(async () => {
    document.querySelector<HTMLInputElement>("[data-bug-report-include-diagnostics]")!.click();
  });
  await flushMicrotasks();
}

describe("BugReportModal", () => {
  it("never carries a previous group's logs, edits or consent into a new report", async () => {
    fetchBugReportContextMock
      .mockResolvedValueOnce({ ok: true, result: sampleContext })
      .mockReturnValueOnce(new Promise(() => {}));
    const props = await mount();
    expect(fetchBugReportContextMock).not.toHaveBeenCalled();
    await includeLogs();
    expect(document.querySelector("[data-bug-report-preview-text]")?.textContent).toContain(
      "actor_busy",
    );
    await act(async () => root!.render(<BugReportModal {...props} groupId="other" />));
    expect(
      document.querySelector<HTMLInputElement>("[data-bug-report-include-diagnostics]")!.checked,
    ).toBe(false);
    expect(document.body.textContent).not.toContain("actor_busy");
    await includeLogs();
    expect(document.querySelector<HTMLButtonElement>("[data-bug-report-submit]")!.disabled).toBe(
      true,
    );
    expect(document.querySelector<HTMLButtonElement>("[data-bug-report-copy]")!.disabled).toBe(
      true,
    );
    expect(document.body.textContent).not.toContain("actor_busy");
  });

  it("loads redacted diagnostics, renders summary chips, supports preview edit and copy", async () => {
    fetchBugReportContextMock.mockResolvedValue({ ok: true, result: sampleContext });
    copyTextToClipboardMock.mockResolvedValue(true);

    await mount();
    await includeLogs();
    expect(fetchBugReportContextMock).toHaveBeenCalledWith("g_demo");

    const modal = document.querySelector<HTMLElement>("[data-bug-report-modal]")!;
    expect(modal.textContent).toContain("web v0.5.7 / daemon v0.5.7");
    expect(modal.textContent).toContain("macos aarch64");
    expect(modal.textContent).toContain("antigravity (acp) ×2");
    expect(modal.textContent).toContain('bugReport.warnErrorChip:{"count":2}');

    const pre = document.querySelector<HTMLElement>("[data-bug-report-preview-text]")!;
    expect(pre.textContent).toContain("[daemon] WARN actor_busy in [REDACTED:path]");

    await act(async () => {
      document.querySelector<HTMLButtonElement>("[data-bug-report-edit-toggle]")!.click();
    });
    const editor = document.querySelector<HTMLTextAreaElement>("[data-bug-report-preview-editor]")!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
      setter.call(editor, "## Environment\n- Custom edited note");
      editor.dispatchEvent(new Event("input", { bubbles: true }));
    });

    const titleInput = document.querySelector<HTMLInputElement>("[data-bug-report-title]")!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(titleInput, "ACP turn stuck");
      titleInput.dispatchEvent(new Event("input", { bubbles: true }));
    });

    await act(async () => {
      document.querySelector<HTMLButtonElement>("[data-bug-report-copy]")!.click();
    });
    await flushMicrotasks();

    expect(copyTextToClipboardMock).toHaveBeenCalledOnce();
    const copiedText = copyTextToClipboardMock.mock.calls[0][0] as string;
    expect(copiedText).toContain("# ACP turn stuck");
    expect(copiedText).toContain("- Custom edited note");
    expect(document.querySelector("[data-bug-report-status]")?.textContent).toBe(
      "bugReport.copied",
    );
  });

  it("omits diagnostics when unchecked and opens GitHub prefilled URL", async () => {
    fetchBugReportContextMock.mockResolvedValue({ ok: true, result: sampleContext });
    const openSpy = vi.spyOn(window, "open").mockImplementation(() => null);

    await mount();

    await includeLogs();
    const checkbox = document.querySelector<HTMLInputElement>(
      "[data-bug-report-include-diagnostics]",
    )!;
    await act(async () => {
      checkbox.click();
    });
    expect(checkbox.checked).toBe(false);

    await act(async () => {
      document.querySelector<HTMLButtonElement>("[data-bug-report-submit]")!.click();
    });
    await flushMicrotasks();

    expect(openSpy).toHaveBeenCalledOnce();
    const [url, target, features] = openSpy.mock.calls[0];
    expect(target).toBe("_blank");
    expect(features).toBe("noopener,noreferrer");
    const parsed = new URL(String(url));
    expect(parsed.origin + parsed.pathname).toBe(BUG_REPORT_NEW_ISSUE_URL);
    expect(parsed.searchParams.get("labels")).toBe("bug");
    expect(parsed.searchParams.get("body")).not.toContain("## Environment");
    expect(copyTextToClipboardMock).not.toHaveBeenCalled();
  });

  it.each([true, false])("reports clipboard outcome for oversized reports (%s)", async (copied) => {
    fetchBugReportContextMock.mockResolvedValue({ ok: true, result: sampleContext });
    copyTextToClipboardMock.mockResolvedValue(copied);
    const openSpy = vi.spyOn(window, "open").mockImplementation(() => null);

    await mount();

    const desc = document.querySelector<HTMLTextAreaElement>("[data-bug-report-description]")!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
      setter.call(desc, "long detail ".repeat(900));
      desc.dispatchEvent(new Event("input", { bubbles: true }));
    });

    await act(async () => {
      document.querySelector<HTMLButtonElement>("[data-bug-report-submit]")!.click();
    });
    await flushMicrotasks();

    expect(copyTextToClipboardMock).toHaveBeenCalledOnce();
    expect(openSpy).toHaveBeenCalledOnce();
    expect(new URL(String(openSpy.mock.calls[0][0])).searchParams.get("body")).not.toContain(
      "was copied",
    );
    expect(String(openSpy.mock.calls[0][0]).length).toBeLessThanOrEqual(MAX_GITHUB_ISSUE_URL_CHARS);
    expect(document.querySelector("[data-bug-report-status]")?.textContent).toBe(
      copied ? "bugReport.openedWithClipboard" : "bugReport.openedTruncated",
    );
  });

  it("falls back gracefully when fetching diagnostics context fails", async () => {
    fetchBugReportContextMock.mockResolvedValue({
      ok: false,
      error: { code: "forbidden", message: "admin required" },
    });

    await mount();
    await includeLogs();
    const modal = document.querySelector<HTMLElement>("[data-bug-report-modal]")!;
    expect(modal.textContent).toContain("admin required");

    const pre = document.querySelector<HTMLElement>("[data-bug-report-preview-text]")!;
    expect(pre.textContent).toContain("client-only fallback");
  });

  it("initializes title and description from prefill while keeping diagnostics opt-in", async () => {
    await mount({
      prefill: {
        kind: "bug",
        title: "Web realtime event stream disconnected",
        description: "Stream state: disconnected (socket)",
        nonce: 7,
      },
    });

    expect(fetchBugReportContextMock).not.toHaveBeenCalled();
    expect(document.querySelector<HTMLInputElement>("[data-bug-report-title]")!.value).toBe(
      "Web realtime event stream disconnected",
    );
    expect(
      document.querySelector<HTMLTextAreaElement>("[data-bug-report-description]")!.value,
    ).toBe("Stream state: disconnected (socket)");
    expect(
      document.querySelector<HTMLInputElement>("[data-bug-report-include-diagnostics]")!.checked,
    ).toBe(false);
  });
});
