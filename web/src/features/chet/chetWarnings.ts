/**
 * Warnings that only report what CCCC already did, such as opening a new session after a
 * Runtime change the user confirmed or rolling back rejected settings to the previous
 * running session. They are shown, but Chet does not need the user for them.
 */
const NOTICE_ONLY_WARNINGS = new Set([
  "analyst_configuration_started_new_session",
  "analyst_configuration_rollback",
]);

export function chetWarningNeedsUser(code: string | null | undefined): boolean {
  const normalized = String(code || "")
    .trim()
    .toLowerCase();
  return Boolean(normalized) && !NOTICE_ONLY_WARNINGS.has(normalized);
}
