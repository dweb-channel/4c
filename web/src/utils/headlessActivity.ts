import type { HeadlessStreamEvent, StreamingActivity } from "../types";

function parseNonNegativeInt(value: unknown): number | undefined {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) return undefined;
  return Math.trunc(value);
}

/** Parse only the structured activity kinds that the headless client already projects. */
export function parseHeadlessActivity(ev: HeadlessStreamEvent): StreamingActivity | null {
  const type = String(ev.type || "").trim();
  if (
    ![
      "headless.activity.started",
      "headless.activity.updated",
      "headless.activity.completed",
      "headless.activity.failed",
    ].includes(type)
  )
    return null;
  const data = ev.data && typeof ev.data === "object" ? ev.data : {};
  const id = typeof data.activity_id === "string" ? data.activity_id.trim() : "";
  const summary = typeof data.summary === "string" ? data.summary.trim() : "";
  if (!id || !summary) return null;
  const explicitStatus = typeof data.status === "string" ? data.status.trim().toLowerCase() : "";
  const status = explicitStatus === "failed" ? "failed" : type.replace("headless.activity.", "");
  const outputPreview = typeof data.output_preview === "string" ? data.output_preview.trim() : "";
  const diffAdded = parseNonNegativeInt(data.diff_added);
  const diffRemoved = parseNonNegativeInt(data.diff_removed);

  return {
    id,
    kind: typeof data.kind === "string" ? data.kind.trim() : "thinking",
    status,
    summary,
    detail: typeof data.detail === "string" ? data.detail.trim() : undefined,
    ts: typeof ev.ts === "string" ? ev.ts : new Date().toISOString(),
    raw_item_type: typeof data.raw_item_type === "string" ? data.raw_item_type.trim() : undefined,
    tool_name: typeof data.tool_name === "string" ? data.tool_name.trim() : undefined,
    server_name: typeof data.server_name === "string" ? data.server_name.trim() : undefined,
    command: typeof data.command === "string" ? data.command.trim() : undefined,
    cwd: typeof data.cwd === "string" ? data.cwd.trim() : undefined,
    file_paths: Array.isArray(data.file_paths)
      ? data.file_paths.map((item) => String(item || "").trim()).filter(Boolean)
      : undefined,
    query: typeof data.query === "string" ? data.query.trim() : undefined,
    plan_entries: Array.isArray(data.plan_entries)
      ? data.plan_entries
          .map((item) => {
            if (!item || typeof item !== "object") return null;
            const rec = item as Record<string, unknown>;
            const content = typeof rec.content === "string" ? rec.content.trim() : "";
            if (!content) return null;
            const entryStatus = typeof rec.status === "string" ? rec.status.trim() : "pending";
            const priority = typeof rec.priority === "string" ? rec.priority.trim() : undefined;
            return { content, status: entryStatus, ...(priority ? { priority } : {}) };
          })
          .filter((item): item is { content: string; status: string; priority?: string } =>
            Boolean(item),
          )
      : undefined,
    output_preview: outputPreview || undefined,
    diff_added: diffAdded,
    diff_removed: diffRemoved,
  };
}
