import type { SecretaryTaskSummary } from "../../../types";

/** Keep task labels independent of transport prompts and opaque scope IDs. */
export function secretaryTaskSubject(task: SecretaryTaskSummary, documentTitle?: string): string {
  const text =
    task.target.kind === "document"
      ? documentTitle || task.target.document_path.split("/").pop() || task.preview
      : task.preview;
  return text.replace(/\s+/g, " ").trim();
}

export function secretaryTaskTime(task: SecretaryTaskSummary, language?: string): string {
  const date = new Date(task.created_at);
  return Number.isNaN(date.getTime())
    ? ""
    : date.toLocaleString(language, {
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
      });
}

/** Completion and delivery/application are separate, authoritative outcomes. */
export function secretaryTaskOutcome(task: SecretaryTaskSummary): string | null {
  if (task.phase !== "done") return null;
  if (task.projection_error) return "syncFailed";
  if (task.target.kind === "prompt") {
    if (task.receipt?.output.no_op || task.prompt_draft_status === "no_change") return "noChange";
    switch (task.prompt_draft_status) {
      case "applied":
        return "applied";
      case "stale":
        return "stale";
      case "dismissed":
        return "dismissed";
      default:
        return "draftReady";
    }
  }
  if (task.target.kind === "document" && task.receipt?.document_version) return "documentWritten";
  if (task.target.kind === "ask" && task.projected_at) return "answerReady";
  return "completed";
}

/** Semantic pill styling for a task phase across task rows, history, and stage header. */
export function secretaryTaskPhaseBadgeClass(task: SecretaryTaskSummary): string {
  if (task.phase === "failed" || task.projection_error) {
    return "bg-rose-500/12 text-rose-700 dark:bg-rose-500/20 dark:text-rose-200";
  }
  if (task.phase === "cancelled" || task.phase === "needs_user") {
    return "bg-amber-500/12 text-amber-800 dark:bg-amber-400/15 dark:text-amber-200";
  }
  if (task.phase === "running" || task.phase === "queued") {
    return "bg-[var(--color-accent-primary)]/12 text-[var(--color-accent-primary)]";
  }
  if (task.phase === "done") {
    return "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-200";
  }
  return "bg-[var(--color-bg-tertiary)] text-[var(--color-text-secondary)]";
}
