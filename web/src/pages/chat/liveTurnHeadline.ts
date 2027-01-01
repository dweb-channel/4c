import {
  findRunningTimelineStep,
  type WorkTimelineStep,
} from "../../components/messageBubble/workRhythmModel";
import type { InlineLiveActorTurn } from "./inlineLiveTurnModel";

export type LiveTurnTranslator = (key: string, opts?: Record<string, unknown>) => string;

export function statusTextForTurn(turn: InlineLiveActorTurn, t: LiveTurnTranslator): string {
  if (turn.activeTool) return turn.activeTool.summary;
  const activePlan = turn.planSteps.find((step) => step.status === "in_progress");
  if (activePlan) return activePlan.content;
  if (turn.mode === "pty" && turn.statusLine && turn.statusKey === "ptyWorking") {
    return turn.statusLine;
  }
  switch (turn.statusKey) {
    case "thinking":
      return t("inlineLive.statusThinking", { defaultValue: "Thinking" });
    case "queued":
      return t("inlineLive.statusQueued", { defaultValue: "Queued" });
    case "waiting":
      return t("inlineLive.statusWaiting", { defaultValue: "Waiting for input or confirmation" });
    case "error":
      return t("inlineLive.statusError", { defaultValue: "Runtime error, check terminal" });
    case "ptyPermission":
      return t("inlineLive.statusPtyPermission", {
        defaultValue: "Waiting for terminal permission",
      });
    case "ptyAuth":
      return t("inlineLive.statusPtyAuth", { defaultValue: "Waiting for terminal sign-in" });
    case "ptyQuestion":
      return t("inlineLive.statusPtyQuestion", { defaultValue: "Waiting for terminal input" });
    case "ptyWorking":
      return t("inlineLive.statusPtyWorking", { defaultValue: "Working" });
    case "working":
    default:
      return t("inlineLive.statusWorking", { defaultValue: "Working" });
  }
}

export function resolveLiveActionHeadline(
  turn: InlineLiveActorTurn,
  liveTimelineSteps: readonly WorkTimelineStep[],
  rawMarkdown: string,
  t: LiveTurnTranslator,
): string {
  if (turn.activeTool) {
    return (
      findRunningTimelineStep(liveTimelineSteps, turn.activeTool.id)?.summaryLabel ||
      turn.activeTool.summary
    );
  }
  if (rawMarkdown) return t("inlineLive.responding", { defaultValue: "Responding" });
  if (turn.thoughtText && !turn.planSteps.length) {
    return t("inlineLive.statusThinking", { defaultValue: "Thinking" });
  }
  const latest = liveTimelineSteps[liveTimelineSteps.length - 1];
  if (latest && !turn.planSteps.some((step) => step.status === "in_progress")) {
    return latest.summaryLabel;
  }
  return statusTextForTurn(turn, t);
}
