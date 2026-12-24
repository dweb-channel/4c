import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { AccountIcon, AttachmentIcon, CloseIcon, PinIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";
import type { ChatFilter } from "../../stores/useUIStore";
import type { Actor } from "../../types";
import type { SharedDisplayGroup } from "../../utils/memberDisplayNames";

/**
 * 仅在进入非默认筛选视图（已固定、附件、与我相关、特定发言者）时显示的一行轻量条件条，
 * 每个生效条件以可单项清除的轻标签展示，同时支持一键返回全部与 Esc 退出。
 */
export function ActiveFilterBanner({
  filter,
  senders,
  actors,
  sharedGroup,
  pinnedCount,
  onClear,
  onClearFilter,
  onRemoveSender,
}: {
  filter: ChatFilter;
  senders: readonly string[];
  actors: Actor[];
  sharedGroup?: SharedDisplayGroup | null;
  pinnedCount: number | null;
  onClear: () => void;
  onClearFilter?: () => void;
  onRemoveSender?: (senderId: string) => void;
}) {
  const { t } = useTranslation("chat");
  const displayNameMap = useActorDisplayNameMap(actors, sharedGroup);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      const target = event.target instanceof Element ? event.target : null;
      if (
        target?.closest(
          'input, textarea, select, [contenteditable="true"], [role="dialog"], [role="menu"]',
        )
      ) {
        return;
      }
      onClear();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClear]);

  const filterLabel =
    filter === "pinned"
      ? t("filterPinned")
      : filter === "attachments"
        ? t("filterAttachments")
        : filter === "user"
          ? t("filterUser")
          : "";

  const senderEntries = senders.map((id) => ({
    id,
    label:
      id === "user"
        ? t("messageAuthorYou")
        : displayNameMap.get(id) || (id.startsWith("user:") ? id.slice(5) || id : id),
  }));

  const chipClass =
    "inline-flex h-7 max-w-full items-center gap-1.5 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] pl-2.5 pr-1.5 text-xs text-[var(--color-text-primary)]";
  const removeBtnClass =
    "inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-text-secondary)]";

  return (
    <div
      className="flex min-h-[44px] min-w-0 flex-1 flex-wrap items-center gap-1.5 py-1 text-sm md:min-h-9"
      role="status"
      data-active-filter-banner={filter}
    >
      {filterLabel ? (
        <span className={chipClass} data-active-filter-chip="scope">
          {filter === "pinned" ? (
            <PinIcon size={12} className="shrink-0 text-[var(--color-text-tertiary)]" />
          ) : filter === "attachments" ? (
            <AttachmentIcon size={12} className="shrink-0 text-[var(--color-text-tertiary)]" />
          ) : (
            <AccountIcon size={12} className="shrink-0 text-[var(--color-text-tertiary)]" />
          )}
          <span className="truncate font-medium">{filterLabel}</span>
          {filter === "pinned" && pinnedCount !== null ? (
            <span
              className="shrink-0 text-[11px] tabular-nums text-[var(--color-text-tertiary)]"
              data-pinned-count
            >
              {pinnedCount}
            </span>
          ) : null}
          {onClearFilter ? (
            <button
              type="button"
              onClick={onClearFilter}
              aria-label={t("filterPanel.removeCondition", { label: filterLabel })}
              data-active-filter-remove="scope"
              className={removeBtnClass}
            >
              <CloseIcon size={11} aria-hidden="true" />
            </button>
          ) : null}
        </span>
      ) : null}

      {senderEntries.map(({ id, label }) => (
        <span key={id} className={chipClass} data-active-filter-chip={`sender:${id}`}>
          <span className="shrink-0 text-[var(--color-text-tertiary)]">{t("senderLabel")}:</span>
          <span className="max-w-[10rem] truncate font-medium">{label}</span>
          {onRemoveSender ? (
            <button
              type="button"
              onClick={() => onRemoveSender(id)}
              aria-label={t("filterPanel.removeCondition", { label })}
              data-active-filter-remove={`sender:${id}`}
              className={removeBtnClass}
            >
              <CloseIcon size={11} aria-hidden="true" />
            </button>
          ) : null}
        </span>
      ))}

      <span className="ml-auto flex flex-none items-center gap-1">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          data-lcd-key
          data-active-filter-exit
          onClick={onClear}
          className="h-7 px-2 text-xs text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]"
        >
          {t("filterAll")}
        </Button>
      </span>
    </div>
  );
}
