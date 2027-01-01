import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  Bug,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  RefreshCw,
  ShieldCheck,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useModalA11y } from "../../hooks/useModalA11y";
import { fetchBugReportContext, type BugReportContext } from "../../services/api/diagnostics";
import type { BugReportPrefill } from "../../stores/useModalStore";
import { copyTextToClipboard } from "../../utils/copy";
import { ModalFrame } from "./ModalFrame";
import { SegmentedChoice } from "../ui/segmented-choice";
import {
  BUG_REPORT_REPO,
  MAX_REPORT_TITLE_CHARS,
  buildBugReportMarkdown,
  buildDiagnosticsMarkdown,
  buildGithubIssueUrl,
  formatRuntimeSummary,
  type BugReportKind,
} from "./bugReportModel";

export interface BugReportModalProps {
  isOpen: boolean;
  isDark: boolean;
  groupId?: string;
  prefill?: BugReportPrefill | null;
  onClose: () => void;
}

export function BugReportModal(props: BugReportModalProps) {
  if (!props.isOpen) return null;
  return <BugReportDraft key={`${props.groupId ?? ""}:${props.prefill?.nonce ?? 0}`} {...props} />;
}

function BugReportDraft({ isOpen, isDark, groupId, prefill, onClose }: BugReportModalProps) {
  const { t, i18n } = useTranslation("modals");
  const titleId = useId();
  const titleInputId = useId();
  const descInputId = useId();
  const { modalRef } = useModalA11y(isOpen, onClose);

  const [kind, setKind] = useState<BugReportKind>(prefill?.kind ?? "bug");
  const [title, setTitle] = useState(() => (prefill?.title ?? "").slice(0, MAX_REPORT_TITLE_CHARS));
  const [description, setDescription] = useState(prefill?.description ?? "");
  const [includeDiagnostics, setIncludeDiagnostics] = useState(false);
  const [previewExpanded, setPreviewExpanded] = useState(false);
  const [editingDraft, setEditingDraft] = useState(false);
  const [customDiagnostics, setCustomDiagnostics] = useState<string | null>(null);

  const [context, setContext] = useState<BugReportContext | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [loadErrorMessage, setLoadErrorMessage] = useState("");
  const [feedback, setFeedback] = useState("");
  const requestSeq = useRef(0);

  const loadContext = useCallback(async () => {
    const seq = ++requestSeq.current;
    setLoading(true);
    setEditingDraft(false);
    setPreviewExpanded(true);
    setCustomDiagnostics(null);
    setContext(null);
    setLoadFailed(false);
    setLoadErrorMessage("");
    try {
      const resp = await fetchBugReportContext(groupId);
      if (seq !== requestSeq.current) return;
      if (resp.ok && resp.result) {
        setContext(resp.result);
        setCustomDiagnostics(null);
      } else {
        setContext(null);
        setLoadFailed(true);
        setLoadErrorMessage(resp.error?.message || "");
      }
    } catch {
      if (seq !== requestSeq.current) return;
      setContext(null);
      setLoadFailed(true);
      setLoadErrorMessage("");
    } finally {
      if (seq === requestSeq.current) setLoading(false);
    }
  }, [groupId]);

  useEffect(
    () => () => {
      requestSeq.current++;
    },
    [],
  );
  const toggleDiagnostics = (checked: boolean) => {
    setIncludeDiagnostics(checked);
    setFeedback("");
    if (checked) {
      void loadContext();
    } else {
      requestSeq.current++;
      setLoading(false);
      setContext(null);
      setCustomDiagnostics(null);
    }
  };

  const generatedDiagnostics = useMemo(
    () => buildDiagnosticsMarkdown(context, i18n.language || "en"),
    [context, i18n.language],
  );
  const diagnosticsMarkdown = customDiagnostics ?? generatedDiagnostics;

  const fullReportBody = useMemo(
    () => buildBugReportMarkdown({ kind, description, includeDiagnostics, diagnosticsMarkdown }),
    [description, diagnosticsMarkdown, includeDiagnostics, kind],
  );

  const fullClipboardText = useMemo(() => {
    const trimmedTitle = title.trim();
    return trimmedTitle ? `# ${trimmedTitle}\n\n${fullReportBody}` : fullReportBody;
  }, [fullReportBody, title]);

  const handleCopy = async () => {
    const ok = await copyTextToClipboard(fullClipboardText);
    setFeedback(ok ? t("bugReport.copied") : t("bugReport.copyFailed"));
  };

  const handleSubmitGithub = async () => {
    const { url, bodyTruncated } = buildGithubIssueUrl({ kind, title, body: fullReportBody });
    // Keep window.open inside the user's click, even when the clipboard is asynchronous.
    const copy = bodyTruncated ? copyTextToClipboard(fullReportBody).catch(() => false) : null;
    window.open(url, "_blank", "noopener,noreferrer");
    if (copy) {
      const copied = await copy;
      setFeedback(copied ? t("bugReport.openedWithClipboard") : t("bugReport.openedTruncated"));
    } else {
      setFeedback(t("bugReport.openedGithub"));
    }
  };

  const versionChip = context
    ? `web v${context.web_version || "?"} / daemon v${context.daemon_version}`
    : null;
  const runtimeChip = context ? formatRuntimeSummary(context) : null;

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      surface="glass"
      placement="center"
      onClose={onClose}
      titleId={titleId}
      closeAriaLabel={t("bugReport.close")}
      modalRef={modalRef}
      panelClassName="w-full max-w-[680px] max-h-[min(88dvh,820px)] flex flex-col overflow-hidden"
      title={
        <div className="min-w-0">
          <div className="flex items-center gap-2 text-[15px] font-semibold text-[var(--color-text-primary)]">
            <Bug className="h-4 w-4 shrink-0 text-[var(--color-accent-primary,#3b82f6)]" />
            <span>{t("bugReport.title")}</span>
          </div>
          <p className="mt-1 text-xs font-normal text-[var(--color-text-secondary)]">
            {t("bugReport.subtitle")}
          </p>
        </div>
      }
      footerActions={
        <div className="flex w-full flex-wrap items-center justify-between gap-2.5">
          <span
            role="status"
            className="min-w-0 text-xs text-[var(--color-text-muted)]"
            data-bug-report-status
          >
            {feedback || t("bugReport.footerHint")}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void handleCopy()}
              disabled={loading}
              data-bug-report-copy
              className="inline-flex h-9 items-center gap-1.5 rounded-[9px] border border-[var(--glass-border)] bg-[var(--glass-tab-bg)] px-3.5 text-xs font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)]"
            >
              <Copy className="h-3.5 w-3.5 shrink-0" />
              <span>{t("bugReport.copyReport")}</span>
            </button>
            <button
              type="button"
              onClick={() => void handleSubmitGithub()}
              disabled={loading}
              data-bug-report-submit
              className="inline-flex h-9 items-center gap-1.5 rounded-[9px] bg-[var(--color-text-primary)] px-4 text-xs font-semibold text-[var(--color-bg-primary)] transition-opacity hover:opacity-90"
            >
              <span>{t("bugReport.submitGithub")}</span>
              <ExternalLink className="h-3.5 w-3.5 shrink-0" />
            </button>
          </div>
        </div>
      }
    >
      <div className="flex-1 space-y-3.5 overflow-y-auto px-5 py-4" data-bug-report-modal>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <SegmentedChoice
            ariaLabel={t("bugReport.kindLabel")}
            value={kind}
            onChange={(next) => setKind(next as BugReportKind)}
            options={[
              { value: "bug", label: t("bugReport.kindBug") },
              { value: "feature", label: t("bugReport.kindFeature") },
            ]}
          />
          <span className="rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2.5 py-0.5 font-mono text-[11px] text-[var(--color-text-muted)]">
            {BUG_REPORT_REPO}
          </span>
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor={titleInputId}
              className="text-xs font-medium text-[var(--color-text-secondary)]"
            >
              {t("bugReport.titleField")}
            </label>
            <span className="text-[11px] text-[var(--color-text-muted)]">
              {t("bugReport.titleHint")}
            </span>
          </div>
          <input
            id={titleInputId}
            maxLength={MAX_REPORT_TITLE_CHARS}
            type="text"
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            placeholder={
              kind === "bug"
                ? t("bugReport.titlePlaceholderBug")
                : t("bugReport.titlePlaceholderFeature")
            }
            data-bug-report-title
            className="w-full rounded-[10px] border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-3 py-2 text-sm text-[var(--color-text-primary)] placeholder:text-[var(--color-text-muted)] focus:border-[var(--color-border-focus)] focus:outline-none"
          />
        </div>

        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor={descInputId}
              className="text-xs font-medium text-[var(--color-text-secondary)]"
            >
              {kind === "bug"
                ? t("bugReport.descriptionFieldBug")
                : t("bugReport.descriptionFieldFeature")}
            </label>
            <span className="text-[11px] text-[var(--color-text-muted)]">
              {t("bugReport.descriptionHint")}
            </span>
          </div>
          <textarea
            id={descInputId}
            rows={3}
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            placeholder={
              kind === "bug"
                ? t("bugReport.descriptionPlaceholderBug")
                : t("bugReport.descriptionPlaceholderFeature")
            }
            data-bug-report-description
            className="w-full resize-y rounded-[10px] border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-3 py-2 text-sm leading-5 text-[var(--color-text-primary)] placeholder:text-[var(--color-text-muted)] focus:border-[var(--color-border-focus)] focus:outline-none"
          />
        </div>

        <div className="overflow-hidden rounded-[12px] border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]">
          <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5">
            <label className="inline-flex cursor-pointer items-center gap-2.5 text-xs font-medium text-[var(--color-text-primary)]">
              <input
                type="checkbox"
                checked={includeDiagnostics}
                onChange={(event) => toggleDiagnostics(event.target.checked)}
                data-bug-report-include-diagnostics
                className="h-4 w-4 accent-blue-500"
              />
              <span>{t("bugReport.includeDiagnostics")}</span>
            </label>
            <span className="inline-flex items-center gap-1 rounded-full border border-emerald-500/30 bg-emerald-500/10 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 dark:text-emerald-300">
              <ShieldCheck className="h-3 w-3 shrink-0" />
              <span>{t("bugReport.redactedBadge")}</span>
            </span>
          </div>

          {includeDiagnostics ? (
            <>
              <div className="flex flex-wrap gap-1.5 px-3.5 pb-2.5">
                {loading ? (
                  <span className="text-xs text-[var(--color-text-muted)]">
                    {t("bugReport.loadingDiagnostics")}
                  </span>
                ) : context ? (
                  <>
                    {versionChip ? (
                      <span className="rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 font-mono text-[11px] text-[var(--color-text-secondary)]">
                        {versionChip}
                      </span>
                    ) : null}
                    <span className="rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 font-mono text-[11px] text-[var(--color-text-secondary)]">
                      {context.os} {context.arch}
                    </span>
                    {runtimeChip ? (
                      <span className="rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 font-mono text-[11px] text-[var(--color-text-secondary)]">
                        {runtimeChip}
                      </span>
                    ) : null}
                    {context.log_warn_error_count > 0 ? (
                      <span className="rounded-md border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 font-mono text-[11px] text-amber-700 dark:text-amber-300">
                        {t("bugReport.warnErrorChip", { count: context.log_warn_error_count })}
                      </span>
                    ) : null}
                  </>
                ) : loadFailed ? (
                  <span className="text-xs text-amber-700 dark:text-amber-300">
                    {loadErrorMessage || t("bugReport.loadFallback")}
                  </span>
                ) : null}
              </div>

              <div className="border-t border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]/60 px-3.5 py-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => setPreviewExpanded((prev) => !prev)}
                    aria-expanded={previewExpanded}
                    data-bug-report-preview-toggle
                    className="inline-flex items-center gap-1 text-xs font-medium text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
                  >
                    {previewExpanded && !loading ? (
                      <ChevronDown className="h-3.5 w-3.5 shrink-0" />
                    ) : (
                      <ChevronRight className="h-3.5 w-3.5 shrink-0" />
                    )}
                    <span>
                      {t("bugReport.previewLabel", { chars: diagnosticsMarkdown.length })}
                    </span>
                  </button>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void loadContext()}
                      disabled={loading}
                      data-bug-report-refresh
                      className="inline-flex items-center gap-1 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
                    >
                      <RefreshCw className={`h-3 w-3 ${loading ? "animate-spin" : ""}`} />
                      <span>{t("bugReport.refresh")}</span>
                    </button>
                    <button
                      type="button"
                      disabled={loading}
                      onClick={() => {
                        setPreviewExpanded(true);
                        setEditingDraft((prev) => !prev);
                      }}
                      data-bug-report-edit-toggle
                      className="inline-flex items-center gap-1 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2 py-0.5 text-[11px] text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
                    >
                      {editingDraft ? <Check className="h-3 w-3" /> : null}
                      <span>
                        {editingDraft ? t("bugReport.doneEditing") : t("bugReport.editDraft")}
                      </span>
                    </button>
                  </div>
                </div>

                {previewExpanded && !loading ? (
                  <div className="mt-2">
                    {editingDraft ? (
                      <textarea
                        rows={8}
                        value={diagnosticsMarkdown}
                        onChange={(event) => setCustomDiagnostics(event.target.value)}
                        data-bug-report-preview-editor
                        className="w-full resize-y rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] p-2.5 font-mono text-[11px] leading-5 text-[var(--color-text-primary)] focus:border-[var(--color-border-focus)] focus:outline-none"
                      />
                    ) : (
                      <pre
                        data-bug-report-preview-text
                        className="max-h-48 overflow-auto whitespace-pre-wrap break-words rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] p-2.5 font-mono text-[11px] leading-5 text-[var(--color-text-secondary)] select-text"
                      >
                        {diagnosticsMarkdown}
                      </pre>
                    )}
                    <p className="mt-2 text-[11px] text-[var(--color-text-muted)]">
                      {t("bugReport.privacyNote")}
                    </p>
                  </div>
                ) : null}
              </div>
            </>
          ) : null}
        </div>
      </div>
    </ModalFrame>
  );
}
