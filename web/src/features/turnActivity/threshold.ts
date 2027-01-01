// No activity is a warning, not proof of a failed turn.
export const QUIET_MS = 3 * 60_000;
// Active shell/tool calls legitimately stay silent for several minutes;
// show a neutral wait label at QUIET_MS and only escalate to "possibly stuck" later.
export const ACTIVE_TOOL_STUCK_MS = 15 * 60_000;
