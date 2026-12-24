import { type ReactNode, useId } from "react";
import { ChevronRightIcon } from "../Icons";

interface ActorConfigFormProps {
  /** Retained for semantic labeling when needed; single-column layout separates sections with hairline dividers. */
  identityLabel?: string;
  runtimeLabel?: string;
  /** Who the Agent is: avatar, name, role. */
  identity: ReactNode;
  /** How the Agent runs. Shown first so runtime and model lead the dialog. */
  runtime: ReactNode;
  /** Working directory row below notes; an absent row leaves no divider behind. */
  directory?: ReactNode;
  notes?: ReactNode;
  advanced?: ReactNode;
}

/**
 * 单列无框智能体配置表单：
 * 头像与名称 → 用什么运行 / 额度用完时改用 → 提示词 → 工作目录 → 高级设置，
 * 用细分割线组织层级，避免嵌套卡片。
 */
export function ActorConfigForm({
  identity,
  runtime,
  directory,
  notes,
  advanced,
}: ActorConfigFormProps) {
  const present = (node: ReactNode) => node != null && node !== false && node !== "";
  return (
    <div className="flex min-w-0 flex-col gap-3.5" data-actor-config-grid>
      <section className="min-w-0" data-actor-config-row="identity">
        {identity}
      </section>

      <section
        className="min-w-0 border-t border-[var(--glass-border-subtle)] pt-3.5"
        data-actor-config-row="runtime"
      >
        {runtime}
      </section>

      {present(notes) ? (
        <div
          data-actor-config-row="notes"
          className="flex min-w-0 flex-col border-t border-[var(--glass-border-subtle)] pt-3.5"
        >
          {notes}
        </div>
      ) : null}

      {present(directory) ? (
        <div
          data-actor-config-row="directory"
          className="min-w-0 border-t border-[var(--glass-border-subtle)] pt-2.5"
        >
          {directory}
        </div>
      ) : null}

      {present(advanced) ? (
        <div
          data-actor-config-row="advanced"
          className="min-w-0 border-t border-[var(--glass-border-subtle)] pt-1"
        >
          {advanced}
        </div>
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
        className="flex min-h-[40px] w-full min-w-0 items-center gap-1.5 rounded-lg py-1 text-left text-[var(--color-text-secondary)] transition-colors hover:text-[var(--color-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45"
      >
        <ChevronRightIcon
          size={15}
          aria-hidden="true"
          className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "rotate-90" : ""}`}
        />
        <span className="shrink-0 text-[13px] font-medium">{title}</span>
        {summary ? (
          <span data-changed className="min-w-0 truncate text-xs text-[var(--color-text-muted)]">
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
