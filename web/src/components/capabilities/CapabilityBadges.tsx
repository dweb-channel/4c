import type React from "react";
import { HoverTooltip } from "../HoverTooltip";

function statusBadgeClass(kind: "neutral" | "good" | "warn" | "danger") {
  if (kind === "good")
    return "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
  if (kind === "warn")
    return "border-amber-500/28 bg-amber-500/12 text-amber-700 dark:text-amber-300";
  if (kind === "danger")
    return "border-rose-500/28 bg-rose-500/12 text-rose-700 dark:text-rose-300";
  return "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]";
}

// The LCD look reads a badge's meaning through the shared status hooks.
function statusBadgeTone(kind: "neutral" | "good" | "warn" | "danger") {
  if (kind === "good") return "ok";
  if (kind === "warn") return "warning";
  if (kind === "danger") return "error";
  return undefined;
}

export function MiniBadge({
  children,
  kind = "neutral",
  title,
}: {
  children: React.ReactNode;
  kind?: "neutral" | "good" | "warn" | "danger";
  title?: string;
}) {
  return (
    <span
      className={`inline-flex min-h-6 max-w-full items-center rounded border px-2 text-[11px] font-medium ${statusBadgeClass(kind)}`}
      data-status-tone={statusBadgeTone(kind)}
      title={title}
    >
      {children}
    </span>
  );
}

export function TooltipIconButton({
  label,
  children,
}: {
  label: React.ReactNode;
  children: (
    referenceProps: Record<string, unknown>,
    setReference: (node: HTMLElement | null) => void,
  ) => React.ReactNode;
}) {
  return (
    <HoverTooltip label={label}>
      {(getReferenceProps, setReference) =>
        children(getReferenceProps({ className: "inline-flex" }), setReference)
      }
    </HoverTooltip>
  );
}

export function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="min-w-0 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 py-2">
      <div className="truncate text-[11px] text-[var(--color-text-muted)]">{label}</div>
      <div className="text-lg font-semibold tabular-nums sm:text-xl">{value}</div>
    </div>
  );
}
