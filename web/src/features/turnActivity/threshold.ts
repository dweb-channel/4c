import type { InlineLiveActorTurn } from "../../pages/chat/inlineLiveTurnModel";

// No activity is a warning, not proof of a failed turn.
export const QUIET_MS = 3 * 60_000;
// Active shell/tool calls legitimately stay silent for several minutes;
// show a neutral wait label at QUIET_MS and only escalate to "possibly stuck" later.
export const ACTIVE_TOOL_STUCK_MS = 15 * 60_000;

// Only the queued-message control uses this shorter interval. No timeout
// here authorizes stopping a turn or declaring its reply complete.
export const QUEUED_WAIT_MS = 15_000;

export function toolWait(turn: InlineLiveActorTurn) {
  const tool = turn.activeTool;
  if (!tool) return null;
  if (/^(?:run\s+)?schedule(?:\s|$)/i.test((tool.toolName || tool.summary).trim())) return "timer";
  if (tool.kind !== "command") return "tool";
  const pos = turn.timelineSteps.findIndex(
    (step) => step.id === tool.id && step.status === "running",
  );
  if (
    pos >= 0 &&
    turn.timelineSteps.some(
      (step, i) =>
        i > pos && step.id !== tool.id && (step.status === "completed" || step.status === "failed"),
    )
  )
    return "background";
  return "tool";
}
