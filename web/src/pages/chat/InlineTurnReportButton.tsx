import { useCallback, useSyncExternalStore } from "react";
import { Bug } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useLastActivity } from "../../features/turnActivity/liveActivity";
import { ACTIVE_TOOL_STUCK_MS, QUIET_MS, toolWait } from "../../features/turnActivity/threshold";
import { useModalStore } from "../../stores/useModalStore";
import { buildStuckTurnBugReportPrefill } from "../../components/modals/bugReportPrefills";
import type { InlineLiveActorTurn } from "./inlineLiveTurnModel";

// Only wake this leaf when the warning changes. Stream progress moves
// the deadline, so React cancels the previous subscription automatically.
function useDeadlineReached(deadline: number | null) {
  const subscribe = useCallback(
    (notify: () => void) => {
      if (deadline === null) return () => {};
      const remaining = deadline - Date.now();
      if (remaining <= 0) return () => {};
      const timer = window.setTimeout(notify, remaining);
      return () => window.clearTimeout(timer);
    },
    [deadline],
  );
  return useSyncExternalStore(
    subscribe,
    () => deadline !== null && Date.now() >= deadline,
    () => false,
  );
}

export function InlineTurnReportButton({
  turn,
  readOnly,
}: {
  turn: InlineLiveActorTurn;
  readOnly?: boolean;
}) {
  const { t } = useTranslation("chat");
  const activityAtMs = useLastActivity(turn);
  const wait = toolWait(turn);
  const waitingOnTimer = wait === "timer";
  const waitingOnTool = wait === "tool" || wait === "background";
  const isError = turn.phase === "error";
  const deadline =
    readOnly || isError || waitingOnTimer || activityAtMs === null
      ? null
      : activityAtMs + (waitingOnTool ? ACTIVE_TOOL_STUCK_MS : QUIET_MS);
  const isPossiblyStuck = useDeadlineReached(deadline);
  if (readOnly || (!isError && !isPossiblyStuck)) return null;

  const handleReport = () => {
    useModalStore
      .getState()
      .openBugReport(
        buildStuckTurnBugReportPrefill({
          runtime: turn.runtime,
          mode: turn.mode,
          phase: turn.phase,
          waitingOnTimer,
          waitingOnTool,
          toolKind: turn.activeTool?.kind,
          quietMinutes:
            isPossiblyStuck && activityAtMs !== null
              ? Math.floor((Date.now() - activityAtMs) / 60_000)
              : null,
        }),
      );
  };

  return (
    <button
      type="button"
      onClick={handleReport}
      data-inline-live-report-bug
      className={
        isError
          ? "inline-flex h-[22px] shrink-0 items-center gap-1 rounded-full border border-rose-500/30 bg-rose-500/10 px-2 text-[11px] font-medium leading-none text-rose-700 transition-colors hover:bg-rose-500/15 active:scale-[0.98] dark:border-rose-400/30 dark:bg-rose-400/10 dark:text-rose-300 dark:hover:bg-rose-400/20"
          : "inline-flex h-[22px] shrink-0 items-center gap-1 rounded-full border border-amber-500/35 bg-amber-500/10 px-2 text-[11px] font-medium leading-none text-amber-700 transition-colors hover:bg-amber-500/15 active:scale-[0.98] dark:border-amber-400/30 dark:bg-amber-400/10 dark:text-amber-300 dark:hover:bg-amber-400/20"
      }
    >
      <Bug className="h-3 w-3 shrink-0 opacity-80" strokeWidth={1.8} />
      <span>{t("inlineLive.reportBug", { defaultValue: "Report" })}</span>
    </button>
  );
}
