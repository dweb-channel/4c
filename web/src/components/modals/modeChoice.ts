/**
 * Props for a mode choice rendered as one segment of a segmented control (agent role,
 * runtime category, runtime configuration mode, avatar style). The pressed state is exposed
 * to assistive technology, and data-mode-choice lets a style restyle the family as one.
 */
export function modeChoiceProps(selected: boolean) {
  return {
    "aria-pressed": selected,
    "data-mode-choice": "",
    className: [
      "min-w-0 whitespace-normal px-3 py-1.5 rounded-[10px] border text-sm min-h-[44px] sm:min-h-[36px] font-medium transition-all ease-spring duration-200",
      selected
        ? "border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] text-[var(--color-text-primary)] font-semibold shadow-sm dark:border-white/20 dark:bg-white/14 dark:text-white"
        : "border-transparent bg-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]",
    ].join(" "),
  };
}

/** The track that holds a set of mode choices as one segmented control. */
export const MODE_CHOICE_GROUP_CLASS = "grid gap-0.5 rounded-xl bg-[var(--glass-tab-bg)] p-[3px]";
