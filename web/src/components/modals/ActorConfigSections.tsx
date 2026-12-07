import { type ReactNode, useId } from "react";
import { ChevronRightIcon } from "../Icons";

interface ActorConfigFormProps {
  identityLabel: string;
  runtimeLabel: string;
  /** Who the Agent is: avatar, name, role. */
  identity: ReactNode;
  /** How the Agent runs. */
  runtime: ReactNode;
  /** Rows under identity in the left column; an absent row leaves no divider behind. */
  directory?: ReactNode;
  notes?: ReactNode;
  advanced?: ReactNode;
}

/** One titled card of the Agent form. */
function ActorConfigCard({
  title,
  children,
  className = "",
}: {
  title?: string;
  children: ReactNode;
  className?: string;
}) {
  const headingId = useId();
  return (
    <section
      aria-labelledby={title ? headingId : undefined}
      className={`min-w-0 rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-4 ${className}`}
    >
      {title ? (
        <h3 id={headingId} className="mb-3 text-sm font-semibold text-[var(--color-text-primary)]">
          {title}
        </h3>
      ) : null}
      {children}
    </section>
  );
}

/**
 * The Agent form as titled cards. On wide screens one card holds who the Agent is and its
 * notes, the other how it runs; the working directory and advanced settings each span both
 * below. Narrow screens stack identity, runtime, directory, advanced.
 */
export function ActorConfigForm({
  identityLabel,
  runtimeLabel,
  identity,
  runtime,
  directory,
  notes,
  advanced,
}: ActorConfigFormProps) {
  const present = (node: ReactNode) => node != null && node !== false && node !== "";
  return (
    <div className="flex min-w-0 flex-1 flex-col gap-4">
      <div
        className="grid min-w-0 grid-cols-1 gap-4 lg:grid-cols-[minmax(0,5fr)_minmax(0,6fr)]"
        data-actor-config-grid
      >
        <ActorConfigCard title={identityLabel} className="flex flex-col gap-4">
          <div className="min-w-0">{identity}</div>
          {present(notes) ? (
            <div
              data-actor-config-row="notes"
              // The notes take whatever height the card has left.
              className="flex min-w-0 flex-1 flex-col border-t border-[var(--glass-border-subtle)] pt-4"
            >
              {notes}
            </div>
          ) : null}
        </ActorConfigCard>
        <ActorConfigCard title={runtimeLabel}>{runtime}</ActorConfigCard>
      </div>
      {present(directory) ? (
        <ActorConfigCard className="py-3">
          <div data-actor-config-row="directory" className="min-w-0">
            {directory}
          </div>
        </ActorConfigCard>
      ) : null}
      {present(advanced) ? (
        <ActorConfigCard className="py-1">
          <div data-actor-config-row="advanced" className="min-w-0">
            {advanced}
          </div>
        </ActorConfigCard>
      ) : null}
    </div>
  );
}

interface ActorConfigAdvancedProps {
  title: string;
  /** Edits awaiting completion or save. */
  summary?: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
}

/** Rarely needed settings, closed until asked for. Its content stays mounted to keep drafts. */
export function ActorConfigAdvanced({
  title,
  summary,
  open,
  onOpenChange,
  children,
}: ActorConfigAdvancedProps) {
  const panelId = useId();
  return (
    <div className="min-w-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => onOpenChange(!open)}
        className="flex min-h-[44px] w-full min-w-0 items-center gap-2 rounded-lg text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45"
      >
        <ChevronRightIcon
          size={16}
          aria-hidden="true"
          className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "rotate-90" : ""}`}
        />
        <span className="shrink-0 text-sm font-semibold text-[var(--color-text-primary)]">
          {title}
        </span>
        {summary ? (
          <span data-changed className="min-w-0 truncate text-xs text-[var(--color-text-primary)]">
            {summary}
          </span>
        ) : null}
      </button>
      <div id={panelId} hidden={!open} className="pt-2">
        {children}
      </div>
    </div>
  );
}
