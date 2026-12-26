import { formatBytes } from "../../features/hostStatus/hostStatusReading";
import type { GroupDeletePreview } from "../../services/api/groups";

const MIN_SHOWN_BYTES = 1024 * 1024;

/** Empty when the daemon reports no size, or one too small to matter. */
export function freedSpace(preview: GroupDeletePreview | null, locale: string): string {
  const bytes = preview?.reclaimable_bytes ?? 0;
  return bytes >= MIN_SHOWN_BYTES ? formatBytes(bytes, locale).replace(" ", "\u00a0") : "";
}
