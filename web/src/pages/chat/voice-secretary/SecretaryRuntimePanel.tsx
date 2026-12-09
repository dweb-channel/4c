import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { AlertCircle, AlertTriangle, Lock, Terminal } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ProcessRecoveryDialog } from "../../../components/modals/ProcessRecoveryDialog";
import { Button } from "../../../components/ui/button";
import { LcdIcon } from "../../../components/Icons";
import { useUIStore } from "../../../stores/useUIStore";
import { RUNTIME_INFO } from "../../../types";
import * as api from "../../../services/api";
import type { ProcessRecoveryOwner } from "../../../services/api/processRecovery";
import type { SecretaryRuntimeState } from "../../../services/api/voiceSecretary";
import { secretaryTaskSubject } from "./secretaryTaskPresentation";
import { secretaryReadinessIssue } from "../../../features/voice/secretaryReadiness";
import { classNames } from "../../../utils/classNames";

// The runtime reports only the daemon's records, so the review shows that owner alone.
const DAEMON_RECORDS: ProcessRecoveryOwner[] = ["daemon"];

const NativeSessionTerminal = lazy(() =>
  import("../../../features/voice/NativeSessionTerminal").then((module) => ({
    default: module.NativeSessionTerminal,
  })),
);

/** Observes the daemon-owned global session; reads never start model work. */
export function SecretaryRuntimePanel({ active, isDark }: { active: boolean; isDark: boolean }) {
  const { t } = useTranslation("settings");
  const restricted = useUIStore((s) => s.canAccessGlobalSettings) === false;
  const [state, setState] = useState<SecretaryRuntimeState | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [recoveryOpen, setRecoveryOpen] = useState(false);
  const visit = useRef(0);
  const mutation = useRef<number | null>(null);
  const sequence = useRef(0);
  const pendingRead = useRef<number | null>(null);
  // Opening the panel asks for the session once per visit, so its terminal shows
  // before any task. It sends no prompt; a failure is reported, not retried.
  const startAsked = useRef<number | null>(null);
  const load = useCallback(
    async (id: number) => {
      if (id !== visit.current || pendingRead.current === sequence.current) return;
      const read = ++sequence.current;
      pendingRead.current = read;
      try {
        const response = await api.fetchSecretaryRuntime();
        if (id !== visit.current || read !== sequence.current || mutation.current !== null) return;
        if (response.ok) {
          setState(response.result);
          setError("");
          const idle = response.result;
          if (
            idle.phase === "not_started" &&
            idle.ready &&
            !idle.confirmation_terminal &&
            !idle.diagnostic &&
            startAsked.current !== id
          ) {
            startAsked.current = id;
            void api.startSecretaryRuntime().then(
              (started) => {
                if (id !== visit.current) return;
                if (!started.ok) setError(started.error.message);
                else void load(id);
              },
              () => {
                if (id === visit.current) setError(t("voiceSettings.actionFailed"));
              },
            );
          }
        } else setError(response.error.message);
      } catch {
        if (id === visit.current && read === sequence.current)
          setError(t("voiceSettings.loadFailed"));
      } finally {
        if (pendingRead.current === read) pendingRead.current = null;
      }
    },
    [t],
  );
  useEffect(() => {
    const id = ++visit.current;
    sequence.current++;
    mutation.current = null;
    setBusy(false);
    if (!active || restricted) {
      setState(null);
      return;
    }
    void load(id);
    const timer = window.setInterval(() => {
      if (mutation.current === null) void load(id);
    }, 2000);
    return () => {
      visit.current = id + 1;
      window.clearInterval(timer);
    };
  }, [active, load, restricted]);
  const generation = state?.generation || "";
  const buildWebSocketUrl = useCallback(
    (query: string) => api.getSecretaryTerminalWebSocketUrl(generation, query),
    [generation],
  );
  const act = async (action: "reset" | "cancel") => {
    if (!state || busy || mutation.current !== null) return;
    const id = visit.current;
    mutation.current = id;
    sequence.current++;
    setBusy(true);
    try {
      const response =
        action === "reset"
          ? await api.resetSecretaryRuntime(generation)
          : state.task &&
            (await api.cancelSecretaryTask(state.task.target.group_id, state.task.task_id));
      if (id !== visit.current) return;
      if (response && !response.ok) setError(response.error.message);
      else {
        mutation.current = null;
        await load(id);
      }
    } catch {
      if (id === visit.current) setError(t("voiceSettings.actionFailed"));
    } finally {
      if (mutation.current === id) mutation.current = null;
      if (id === visit.current) setBusy(false);
    }
  };
  if (restricted)
    return (
      <section
        data-secretary-runtime
        className="flex min-h-0 flex-1 items-center justify-center p-4"
      >
        <div className="flex max-w-md flex-col items-center rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] px-6 py-7 text-center">
          <div className="flex h-10 w-10 items-center justify-center rounded-full bg-[var(--color-bg-tertiary)] text-[var(--color-text-secondary)]">
            <LcdIcon icon={Lock} glyph="lock" size={18} aria-hidden="true" />
          </div>
          <p className="mt-3 text-sm leading-6 text-[var(--color-text-secondary)]">
            {t("voiceSettings.resident.adminOnly")}
          </p>
        </div>
      </section>
    );
  const running = state?.phase === "working" || state?.phase === "starting";
  const starting = state?.phase === "starting";
  const confirming = Boolean(state?.confirmation_terminal && generation);
  const connected = state?.phase === "ready" || running;
  const showTerminal = Boolean((state?.native_terminal && generation && connected) || confirming);
  const runtime = state?.runtime;
  const readinessIssue = secretaryReadinessIssue(state);
  const diagnostic = error || readinessIssue?.detail || (!readinessIssue && state?.diagnostic);

  const statusTone: "error" | "warning" | "active" | "ready" | "idle" =
    diagnostic || readinessIssue
      ? "error"
      : confirming || state?.process_recovery_pending
        ? "warning"
        : running
          ? "active"
          : state?.phase === "ready"
            ? "ready"
            : "idle";

  const statusDotClass =
    statusTone === "error"
      ? "bg-rose-500"
      : statusTone === "warning"
        ? "bg-amber-500 animate-pulse"
        : statusTone === "active"
          ? "bg-[var(--color-accent-primary)] animate-pulse"
          : statusTone === "ready"
            ? "bg-emerald-500"
            : "bg-[var(--color-text-tertiary)]";

  const statusLabel = readinessIssue
    ? t(readinessIssue.titleKey)
    : state
      ? t(`voiceSettings.resident.phases.${state.phase}`)
      : t("common:loading");

  const headerSubtitle =
    running && state?.task
      ? [
          state.group_title || state.task.target.group_id,
          t(`voiceSettings.kinds.${state.task.target.kind}`),
          secretaryTaskSubject(state.task),
        ]
          .filter(Boolean)
          .join(" · ")
      : t(
          readinessIssue
            ? readinessIssue.hintKey
            : state?.manual_turn
              ? "voiceSettings.resident.manualTurn"
              : "voiceSettings.resident.sharedHint",
        );

  return (
    <section data-secretary-runtime className="flex min-h-0 flex-1 flex-col gap-2.5">
      {/* 压缩单行状态栏：将主要垂直空间留给下方 PTY 预览区 */}
      <header className="flex shrink-0 items-center justify-between gap-2.5 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] px-3 py-2">
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <span
            aria-hidden="true"
            data-status-motion={statusTone === "active" ? "working" : undefined}
            data-status-dot={
              statusTone === "error"
                ? "failed"
                : statusTone === "warning"
                  ? "attention"
                  : statusTone === "active" || statusTone === "ready"
                    ? "active"
                    : "inactive"
            }
            className={classNames("h-2 w-2 shrink-0 rounded-full", statusDotClass)}
          />
          <div className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2 gap-y-0.5">
            <p
              role="status"
              className="shrink-0 text-[13px] font-medium text-[var(--color-text-primary)]"
            >
              {runtime ? `${RUNTIME_INFO[runtime]?.label || runtime} · ` : ""}
              {statusLabel}
            </p>
            <p
              className="min-w-0 truncate text-xs text-[var(--color-text-muted)]"
              title={headerSubtitle}
            >
              {headerSubtitle}
            </p>
            {state?.activity && running ? (
              <span className="min-w-0 truncate text-xs text-[var(--color-text-secondary)]">
                · {state.activity}
              </span>
            ) : null}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1.5">
          {running && state?.task ? (
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => void act("cancel")}
              className="h-7 min-h-7 px-2.5 text-xs"
            >
              {t("voiceSettings.cancelTask")}
            </Button>
          ) : (
            generation &&
            !confirming && (
              <Button
                size="sm"
                variant="ghost"
                disabled={busy || running || !connected}
                onClick={() => void act("reset")}
                className="h-7 min-h-7 px-2.5 text-xs"
              >
                {t("voiceSettings.resident.newSession")}
              </Button>
            )
          )}
        </div>
      </header>

      {state?.process_recovery_pending ? (
        <div
          data-secretary-process-recovery
          className="flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 dark:border-amber-400/30 dark:bg-amber-400/10"
        >
          <div className="flex min-w-0 flex-1 items-start gap-2">
            <LcdIcon
              icon={AlertTriangle}
              glyph="warning-diamond"
              size={14}
              aria-hidden="true"
              className="mt-0.5 shrink-0 text-amber-600 dark:text-amber-300"
            />
            <p
              data-status-tone="warning"
              className="min-w-0 flex-1 break-words text-xs leading-5 text-amber-800 dark:text-amber-200"
            >
              {t("voiceSettings.resident.processRecoveryPending")}
            </p>
          </div>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => setRecoveryOpen(true)}
            className="h-7 min-h-7 shrink-0 px-2.5 text-xs"
          >
            {t("voiceSettings.resident.reviewProcessRecovery")}
          </Button>
        </div>
      ) : null}

      {diagnostic && (
        <div className="flex shrink-0 items-start gap-2 rounded-xl border border-rose-500/25 bg-rose-500/8 px-3 py-2 dark:border-rose-400/30 dark:bg-rose-500/12">
          <LcdIcon
            icon={AlertCircle}
            glyph="square-alert"
            size={14}
            aria-hidden="true"
            className="mt-0.5 shrink-0 text-rose-600 dark:text-rose-300"
          />
          <p
            role="alert"
            data-status-tone="error"
            className="min-w-0 flex-1 break-words text-xs leading-5 text-rose-700 dark:text-rose-200"
          >
            {diagnostic}
          </p>
        </div>
      )}

      {showTerminal ? (
        <div
          className={classNames(
            "flex min-h-[16rem] flex-1 flex-col overflow-hidden rounded-xl border shadow-sm",
            confirming
              ? "border-amber-500/45 dark:border-amber-400/40"
              : "border-[var(--glass-border-subtle)]",
          )}
        >
          {confirming ? (
            <div className="flex shrink-0 items-start gap-2 border-b border-amber-500/25 bg-amber-500/10 px-3 py-2 dark:border-amber-400/25 dark:bg-amber-400/12">
              <LcdIcon
                icon={AlertTriangle}
                glyph="warning-diamond"
                size={14}
                aria-hidden="true"
                className="mt-0.5 shrink-0 text-amber-600 dark:text-amber-300"
              />
              <p
                data-secretary-confirmation
                data-status-tone="warning"
                className="min-w-0 flex-1 break-words text-xs leading-5 text-amber-800 dark:text-amber-200"
              >
                {t("voiceSettings.resident.confirmationHint")}
              </p>
            </div>
          ) : null}
          <div className="min-h-0 flex-1" data-secretary-native-terminal>
            <Suspense
              fallback={
                <div className="flex h-full items-center justify-center bg-[#111214] text-xs text-slate-400">
                  {t("common:loading")}
                </div>
              }
            >
              <NativeSessionTerminal
                generation={generation}
                scopeId="voice-secretary"
                runtime={runtime || ""}
                isVisible={active}
                buildWebSocketUrl={buildWebSocketUrl}
                lifecycleHint={t(
                  confirming
                    ? "voiceSettings.resident.confirmationHint"
                    : "voiceSettings.resident.terminalHint",
                )}
                rejectedHint={t("voiceSettings.terminalRejected")}
                reconnectHint={t("voiceSettings.terminalReconnectHint")}
              />
            </Suspense>
          </div>
        </div>
      ) : (
        <div
          data-secretary-runtime-output
          className={classNames(
            "flex min-h-[14rem] flex-1 flex-col overflow-y-auto rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] p-4 scrollbar-subtle",
            !state?.progress && "items-center justify-center text-center",
          )}
        >
          {state?.progress ? (
            <pre
              className={classNames(
                "whitespace-pre-wrap break-words font-sans text-sm leading-6",
                isDark ? "text-slate-200" : "text-slate-700",
              )}
            >
              {state.progress}
            </pre>
          ) : (
            <div className="flex max-w-md flex-col items-center gap-2.5">
              <div className="flex h-10 w-10 items-center justify-center rounded-full bg-[var(--color-bg-tertiary)] text-[var(--color-text-secondary)]">
                <LcdIcon
                  icon={Terminal}
                  glyph="terminal"
                  size={18}
                  aria-hidden="true"
                  className={starting ? "animate-pulse text-[var(--color-accent-primary)]" : ""}
                />
              </div>
              <p className="text-sm font-medium text-[var(--color-text-primary)]">{statusLabel}</p>
              <p className="text-xs leading-5 text-[var(--color-text-muted)]">
                {t(
                  state?.phase === "not_started"
                    ? "voiceSettings.resident.notStartedHint"
                    : "voiceSettings.resident.outputHint",
                )}
              </p>
            </div>
          )}
        </div>
      )}
      <ProcessRecoveryDialog
        isOpen={recoveryOpen}
        owners={DAEMON_RECORDS}
        isDark={isDark}
        onClose={() => setRecoveryOpen(false)}
      />
    </section>
  );
}
