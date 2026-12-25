import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Check, Link2, Plus, Search, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import { useOrderedGroups } from "../../hooks/useOrderedGroups";
import {
  buildChetGroupMentionSuggestions,
  disambiguateGroupLabels,
  getGroupRouteDisplayName,
} from "../../pages/chat/chatMentionSuggestions";
import { CHET_MAX_GROUPS, type ChetGroupContext } from "../../services/api/chet";
import { useGroupStore, useUIStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import type { ChetLinkedGroupsError, ChetLinkedGroupsLoadState } from "./useChetLinkedGroups";

function errorMessageKey(error: ChetLinkedGroupsError): string {
  switch (error) {
    case "invalid":
      return "modals:chet.linkedGroups.invalid";
    case "read_only":
      return "modals:chet.linkedGroups.readOnly";
    case "limit_reached":
      return "modals:chet.linkedGroups.limitReached";
    default:
      return "modals:chet.linkedGroups.saveFailed";
  }
}

/**
 * Shared searchable multi-select Popover for pinning Groups to the current Chet.
 * Reuses the exact local Group ordering and duplicate-directory disambiguation from @ mentions.
 */
function ChetLinkedGroupsPopover({
  open,
  onOpenChange,
  linkedGroups,
  saving,
  disabled = false,
  align = "end",
  onToggle,
  trigger,
  returnFocusRef,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  linkedGroups: readonly ChetGroupContext[];
  saving: boolean;
  disabled?: boolean;
  align?: "start" | "center" | "end";
  onToggle: (groupId: string) => void;
  trigger: ReactNode;
  returnFocusRef: React.RefObject<HTMLButtonElement | null>;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const orderedGroups = useOrderedGroups();
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  const linkedSet = useMemo(
    () => new Set(linkedGroups.map((group) => group.group_id)),
    [linkedGroups],
  );
  const atLimit = linkedGroups.length >= CHET_MAX_GROUPS;

  const suggestions = useMemo(
    () => buildChetGroupMentionSuggestions(orderedGroups, selectedGroupId, query),
    [orderedGroups, query, selectedGroupId],
  );

  useEffect(() => {
    if (open) {
      setQuery("");
      setActiveIndex(0);
    }
  }, [open]);

  useEffect(() => {
    setActiveIndex((current) => {
      if (!suggestions.length) return 0;
      return Math.min(current, suggestions.length - 1);
    });
  }, [suggestions.length]);

  const handleToggleItem = useCallback(
    (groupId: string) => {
      if (disabled) return;
      if (!linkedSet.has(groupId) && atLimit) return;
      onToggle(groupId);
    },
    [atLimit, disabled, linkedSet, onToggle],
  );

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "ArrowDown") {
      if (!suggestions.length) return;
      event.preventDefault();
      setActiveIndex((current) => (current + 1) % suggestions.length);
    } else if (event.key === "ArrowUp") {
      if (!suggestions.length) return;
      event.preventDefault();
      setActiveIndex((current) => (current - 1 + suggestions.length) % suggestions.length);
    } else if (event.key === "Enter" && document.activeElement === searchInputRef.current) {
      const target = suggestions[activeIndex];
      if (!target) return;
      event.preventDefault();
      handleToggleItem(target.value);
    }
  };

  const count = linkedGroups.length;

  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>{trigger}</PopoverTrigger>
      <PopoverContent
        align={align}
        sideOffset={6}
        collisionPadding={12}
        data-chet-linked-groups-popover
        className="w-[min(19rem,calc(100vw-1.5rem))] p-0"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          searchInputRef.current?.focus();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          returnFocusRef.current?.focus();
        }}
        onKeyDown={handleKeyDown}
      >
        <div className="border-b border-[var(--glass-border-subtle)] px-3 py-2">
          <div className="flex items-center gap-2">
            <Search
              size={14}
              aria-hidden="true"
              className="shrink-0 text-[var(--color-text-muted)]"
            />
            <input
              ref={searchInputRef}
              type="text"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("modals:chet.linkedGroups.searchPlaceholder")}
              aria-label={t("modals:chet.linkedGroups.searchPlaceholder")}
              data-chet-linked-groups-search
              className="min-w-0 flex-1 bg-transparent text-xs text-[var(--color-text-primary)] placeholder:text-[var(--color-text-muted)] focus:outline-none"
            />
            {query ? (
              <button
                type="button"
                aria-label={t("common:clear")}
                onClick={() => {
                  setQuery("");
                  searchInputRef.current?.focus();
                }}
                className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[var(--color-text-muted)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]"
              >
                <X size={12} aria-hidden="true" />
              </button>
            ) : null}
          </div>
        </div>

        <div
          role="listbox"
          aria-multiselectable="true"
          aria-label={t("modals:chet.linkedGroups.title")}
          className="max-h-64 overflow-y-auto p-1.5 scrollbar-subtle"
        >
          {orderedGroups.length === 0 ? (
            <p className="px-2.5 py-5 text-center text-xs text-[var(--color-text-muted)]">
              {t("modals:chet.linkedGroups.empty")}
            </p>
          ) : suggestions.length === 0 ? (
            <p className="px-2.5 py-5 text-center text-xs text-[var(--color-text-muted)]">
              {t("modals:chet.linkedGroups.noMatches")}
            </p>
          ) : (
            suggestions.map((item, index) => {
              const selected = linkedSet.has(item.value);
              const itemDisabled = !selected && atLimit;
              const highlighted = index === activeIndex;
              return (
                <button
                  key={item.value}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  disabled={itemDisabled}
                  data-chet-linked-option={item.value}
                  onMouseEnter={() => setActiveIndex(index)}
                  onClick={() => handleToggleItem(item.value)}
                  className={classNames(
                    "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)]",
                    highlighted && !itemDisabled && "bg-[var(--glass-tab-bg)]",
                    selected && "text-[var(--color-text-primary)]",
                    !selected && "text-[var(--color-text-secondary)]",
                    itemDisabled && "cursor-not-allowed opacity-45",
                  )}
                >
                  <span
                    aria-hidden="true"
                    className={classNames(
                      "flex h-4 w-4 shrink-0 items-center justify-center rounded border transition-colors",
                      selected
                        ? "border-[var(--color-text-primary)] bg-[var(--color-text-primary)] text-[var(--color-bg-primary)]"
                        : "border-black/20 bg-transparent dark:border-white/25",
                    )}
                  >
                    {selected ? <Check size={11} strokeWidth={2.5} /> : null}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium text-[var(--color-text-primary)]">
                      {item.label}
                    </span>
                    {item.meta && item.meta !== item.label ? (
                      <span className="block truncate text-[11px] text-[var(--color-text-muted)]">
                        {item.meta}
                      </span>
                    ) : null}
                  </span>
                </button>
              );
            })
          )}
        </div>

        {atLimit || saving ? (
          <div className="flex items-center justify-between gap-2 border-t border-[var(--glass-border-subtle)] px-3 py-1.5 text-[11px] text-[var(--color-text-muted)]">
            <span>
              {atLimit ? t("modals:chet.linkedGroups.limitReached", { max: CHET_MAX_GROUPS }) : ""}
            </span>
            <span className="tabular-nums">
              {count}/{CHET_MAX_GROUPS}
            </span>
          </div>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}

/**
 * Header trigger shown only when no Groups are pinned yet (or while opened from the header).
 * Once Groups are pinned, the inline "+" beside the last chip serves as the sole entry point.
 */
export function ChetLinkedGroupsPicker({
  open,
  onOpenChange,
  linkedGroups,
  saving,
  disabled = false,
  compact = false,
  onToggle,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  linkedGroups: readonly ChetGroupContext[];
  saving: boolean;
  disabled?: boolean;
  compact?: boolean;
  onToggle: (groupId: string) => void;
}) {
  const { t } = useTranslation(["modals"]);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const label = t("modals:chet.linkedGroups.button");

  return (
    <ChetLinkedGroupsPopover
      open={open}
      onOpenChange={onOpenChange}
      linkedGroups={linkedGroups}
      saving={saving}
      disabled={disabled}
      align="end"
      onToggle={onToggle}
      returnFocusRef={triggerRef}
      trigger={
        <button
          ref={triggerRef}
          type="button"
          disabled={disabled}
          data-chet-linked-groups-trigger
          aria-label={label}
          title={label}
          className={classNames(
            "inline-flex shrink-0 items-center justify-center gap-1.5 rounded-full border text-xs font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)] disabled:pointer-events-none disabled:opacity-45",
            compact
              ? "h-7 w-7 px-0 pointer-coarse:min-h-[40px] pointer-coarse:min-w-[40px]"
              : "h-7 px-2.5",
            open
              ? "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)]"
              : "border-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
          )}
        >
          <Link2 size={14} strokeWidth={1.75} aria-hidden="true" className="shrink-0" />
          {!compact ? <span className="whitespace-nowrap">{label}</span> : null}
        </button>
      }
    />
  );
}

/**
 * Single-row, horizontally scrollable strip pinned below the Chet header.
 * Collapses smoothly to 0px height when no Groups are linked and no load/save error is shown.
 * Places the "+" picker trigger directly after the last pinned Group chip.
 */
export function ChetLinkedGroupsStrip({
  linkedGroups,
  loadState = "ready",
  saving = false,
  error,
  pickerOpen = false,
  onPickerOpenChange,
  onToggleGroup,
  onOpenGroup,
  onRemove,
  onRetryLoad,
  onDismissError,
}: {
  linkedGroups: readonly ChetGroupContext[];
  loadState?: ChetLinkedGroupsLoadState;
  saving?: boolean;
  error: ChetLinkedGroupsError | null;
  pickerOpen?: boolean;
  onPickerOpenChange?: (open: boolean) => void;
  onToggleGroup: (groupId: string) => void;
  onOpenGroup?: (groupId: string) => void;
  onRemove: (groupId: string) => void;
  onRetryLoad?: () => void;
  onDismissError: () => void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const orderedGroups = useOrderedGroups();
  const webReadOnly = useUIStore((state) => state.webReadOnly);
  const addRef = useRef<HTMLButtonElement | null>(null);
  const loadFailed = loadState === "error";
  const showChipsRow = linkedGroups.length > 0 || pickerOpen;
  const shown = showChipsRow || loadFailed || error !== null;

  const chipQualifiers = useMemo(() => {
    const byId = new Map(
      orderedGroups.map((group) => [String(group.group_id || "").trim(), group]),
    );
    const items = orderedGroups.map((group) => ({
      groupId: String(group.group_id || "").trim(),
      label: getGroupRouteDisplayName(group),
      scopeUrl: group.active_scope_url,
    }));
    // Include any linked Group not yet in orderedGroups so early renders stay consistent.
    for (const group of linkedGroups) {
      if (byId.has(group.group_id)) continue;
      items.push({
        groupId: group.group_id,
        label: group.group_title?.trim() || group.group_id,
        scopeUrl: undefined,
      });
    }
    return disambiguateGroupLabels(items, { onlyWhenDuplicateName: true });
  }, [linkedGroups, orderedGroups]);

  return (
    <div
      data-chet-linked-groups-strip={shown ? "open" : "closed"}
      aria-hidden={!shown || undefined}
      inert={!shown || undefined}
      className={classNames(
        "grid flex-none transition-[grid-template-rows,opacity] duration-200 ease-out motion-reduce:transition-none",
        shown
          ? "grid-rows-[1fr] border-b border-[var(--glass-border-subtle)] opacity-100"
          : "pointer-events-none grid-rows-[0fr] border-b-0 opacity-0",
      )}
    >
      <div className="min-h-0 overflow-hidden">
        {showChipsRow ? (
          <div className="flex items-center gap-1.5 px-3 py-1.5 sm:px-4">
            <Link2
              size={13}
              aria-hidden="true"
              className="shrink-0 text-[var(--color-text-muted)]"
            />
            <div
              role="list"
              aria-label={t("modals:chet.linkedGroups.title")}
              data-chet-linked-groups-scroll
              className="-my-1 flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto px-0.5 py-1 pr-1 whitespace-nowrap scrollbar-none"
            >
              {linkedGroups.map((group) => {
                const label = group.group_title?.trim() || group.group_id;
                const qualifier = chipQualifiers.get(group.group_id);
                const accessibleName = qualifier ? `${label} (${qualifier})` : label;
                const labelContent = (
                  <>
                    <span className="truncate">{label}</span>
                    {qualifier ? (
                      <span
                        data-chet-linked-qualifier={group.group_id}
                        className="ml-1 shrink-0 max-w-[7rem] truncate font-normal text-[var(--color-text-muted)]"
                      >
                        {qualifier}
                      </span>
                    ) : null}
                  </>
                );
                return (
                  <div
                    key={group.group_id}
                    role="listitem"
                    data-chet-linked-chip={group.group_id}
                    className="inline-flex shrink-0 items-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-xs leading-5 text-[var(--color-text-secondary)] transition-colors hover:border-[var(--color-border-focus)]/60"
                  >
                    {onOpenGroup ? (
                      <button
                        type="button"
                        data-chet-linked-open={group.group_id}
                        onClick={() => onOpenGroup(group.group_id)}
                        title={t("modals:chet.linkedGroups.open", { name: accessibleName })}
                        className={classNames(
                          "inline-flex max-w-[15rem] items-baseline py-0.5 pl-2.5 text-left font-medium text-[var(--color-text-primary)] transition-colors hover:underline focus-visible:outline-2 focus-visible:outline-offset-[-1px] focus-visible:outline-[var(--color-text-secondary)]",
                          webReadOnly ? "pr-2.5 rounded-full" : "pr-1 rounded-l-full",
                        )}
                      >
                        {labelContent}
                      </button>
                    ) : (
                      <span
                        title={accessibleName}
                        className={classNames(
                          "inline-flex max-w-[15rem] items-baseline py-0.5 pl-2.5 font-medium text-[var(--color-text-primary)]",
                          webReadOnly ? "pr-2.5" : "pr-1",
                        )}
                      >
                        {labelContent}
                      </span>
                    )}
                    {!webReadOnly ? (
                      <button
                        type="button"
                        data-chet-linked-remove={group.group_id}
                        aria-label={t("modals:chet.linkedGroups.remove", { name: accessibleName })}
                        title={t("modals:chet.linkedGroups.remove", { name: accessibleName })}
                        onClick={() => onRemove(group.group_id)}
                        className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-r-full pr-0.5 text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-[-1px] focus-visible:outline-[var(--color-text-secondary)]"
                      >
                        <X size={12} aria-hidden="true" />
                      </button>
                    ) : null}
                  </div>
                );
              })}
              {!webReadOnly && onPickerOpenChange ? (
                <ChetLinkedGroupsPopover
                  open={pickerOpen}
                  onOpenChange={onPickerOpenChange}
                  linkedGroups={linkedGroups}
                  saving={saving}
                  disabled={loadState !== "ready"}
                  align="start"
                  onToggle={onToggleGroup}
                  returnFocusRef={addRef}
                  trigger={
                    <button
                      ref={addRef}
                      type="button"
                      disabled={loadState !== "ready"}
                      data-chet-linked-groups-add
                      aria-label={t("modals:chet.linkedGroups.addMore")}
                      title={t("modals:chet.linkedGroups.addMore")}
                      className={classNames(
                        "inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full border text-[var(--color-text-muted)] transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)] disabled:pointer-events-none disabled:opacity-45",
                        pickerOpen
                          ? "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)]"
                          : "border-transparent hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
                      )}
                    >
                      <Plus size={14} aria-hidden="true" />
                    </button>
                  }
                />
              ) : null}
            </div>
          </div>
        ) : null}

        {loadFailed ? (
          <div
            role="status"
            data-chet-linked-groups-load-error
            className="flex items-center justify-between gap-2 border-t border-[var(--glass-border-subtle)]/60 bg-amber-500/5 px-3 py-1.5 text-xs text-amber-700 first:border-t-0 dark:text-amber-300 sm:px-4"
          >
            <span className="min-w-0 flex-1 break-words">
              {t("modals:chet.linkedGroups.loadFailed")}
            </span>
            {onRetryLoad ? (
              <button
                type="button"
                data-chet-linked-groups-retry
                onClick={onRetryLoad}
                className="shrink-0 rounded px-1.5 py-0.5 text-[11px] font-medium hover:bg-amber-500/10"
              >
                {t("common:retry")}
              </button>
            ) : null}
          </div>
        ) : null}

        {error ? (
          <div
            role="alert"
            data-chet-linked-groups-error
            className="flex items-center justify-between gap-2 border-t border-[var(--glass-border-subtle)]/60 bg-rose-500/5 px-3 py-1.5 text-xs text-rose-600 first:border-t-0 dark:text-rose-300 sm:px-4"
          >
            <span className="min-w-0 flex-1 break-words">
              {t(errorMessageKey(error), { max: CHET_MAX_GROUPS })}
            </span>
            <button
              type="button"
              onClick={onDismissError}
              className="shrink-0 rounded px-1.5 py-0.5 text-[11px] font-medium hover:bg-rose-500/10"
            >
              {t("modals:codexVoiceDismissError")}
            </button>
          </div>
        ) : null}
      </div>
    </div>
  );
}
