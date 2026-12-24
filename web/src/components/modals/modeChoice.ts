/**
 * Props for a mode choice rendered as one segment of a segmented control (agent role,
 * runtime configuration mode, avatar style). The pressed state is exposed to assistive
 * technology, and data-mode-choice lets a style restyle the family as one.
 */
export function modeChoiceProps(selected: boolean) {
  return {
    "aria-pressed": selected,
    "data-mode-choice": "",
    className: [
      "min-w-0 whitespace-normal px-2.5 py-0.5 rounded-[6px] border text-[13px] min-h-[36px] sm:min-h-[28px] font-medium transition-colors duration-150",
      selected
        ? "border-transparent bg-[var(--color-bg-primary)] text-[var(--color-text-primary)] font-semibold shadow-[0_1px_2px_rgba(0,0,0,0.08)] dark:bg-white/12 dark:text-white dark:shadow-none"
        : "border-transparent bg-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]",
    ].join(" "),
  };
}

/** The track that holds a set of mode choices as one segmented control. */
export const MODE_CHOICE_GROUP_CLASS = "grid gap-0.5 rounded-lg bg-[var(--glass-tab-bg)] p-[3px]";
