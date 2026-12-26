import type { ReactNode } from "react";
import { classNames } from "../../utils/classNames";

interface GroupMenuActionProps {
  label: string;
  detail?: string;
  ariaLabel?: string;
  title?: string;
  itemKey?: string;
  icon?: ReactNode;
  /** Reserve the icon column so labels line up when siblings carry icons. */
  iconSlot?: boolean;
  disabled?: boolean;
  tone?: "default" | "danger";
  onClick: () => void;
}

export function GroupMenuAction({
  label,
  detail,
  ariaLabel,
  title,
  itemKey,
  icon,
  iconSlot,
  disabled,
  tone = "default",
  onClick,
}: GroupMenuActionProps) {
  return (
    <button
      type="button"
      role="menuitem"
      aria-label={ariaLabel}
      title={title ?? ariaLabel}
      data-menu-action={itemKey}
      data-tone={tone}
      disabled={disabled}
      className={classNames(
        "group flex h-8 w-full items-center gap-2.5 rounded-lg px-2.5 text-left text-[13px] font-normal leading-none transition-colors duration-100 outline-none select-none disabled:pointer-events-none disabled:opacity-45 pointer-coarse:h-10",
        tone === "danger"
          ? "text-rose-600/90 hover:bg-rose-500/10 hover:text-rose-600 focus-visible:bg-rose-500/10 focus-visible:text-rose-600 dark:text-rose-400/90 dark:hover:bg-rose-400/12 dark:hover:text-rose-300 dark:focus-visible:bg-rose-400/12 dark:focus-visible:text-rose-300"
          : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:bg-[var(--glass-tab-bg-hover)] focus-visible:text-[var(--color-text-primary)]",
      )}
      onClick={(event) => {
        event.stopPropagation();
        onClick();
      }}
    >
      {icon || iconSlot ? (
        <span
          className={classNames(
            "inline-flex size-3.5 shrink-0 items-center justify-center transition-colors duration-100",
            tone === "danger"
              ? "text-current opacity-85 group-hover:opacity-100"
              : "text-[var(--color-text-tertiary)] group-hover:text-[var(--color-text-primary)] group-focus-visible:text-[var(--color-text-primary)]",
          )}
          aria-hidden="true"
        >
          {icon}
        </span>
      ) : null}
      <span className="min-w-0 flex-1 truncate">{detail ? `${label} · ${detail}` : label}</span>
    </button>
  );
}
