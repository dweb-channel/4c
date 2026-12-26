import { useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";
import { PanelRightClose, PanelRightOpen, Plus, Trash2, X } from "lucide-react";
import { LcdIcon } from "../Icons";
import type { GroupPresentation } from "../../types";
import { classNames } from "../../utils/classNames";
import { ensurePresentation } from "../../utils/presentation";
import { SidePanelButton, SidePanelHeader } from "../layout/SidePanelHeader";
import { PresentationSlotPreview } from "./PresentationSlotPreview";

type PresentationRailProps = {
  groupId: string;
  presentation: GroupPresentation | null;
  isDark: boolean;
  readOnly?: boolean;
  compact?: boolean;
  onToggleCompact?: () => void;
  onClose?: () => void;
  attentionSlots?: Record<string, boolean>;
  onOpenSlot: (slotId: string) => void;
  onPinSlot?: (slotId: string) => void;
  onClearSlot?: (slotId: string) => void | Promise<void>;
};

export function PresentationRail({
  groupId,
  presentation,
  isDark,
  readOnly,
  compact = false,
  onToggleCompact,
  onClose,
  attentionSlots,
  onOpenSlot,
  onPinSlot,
  onClearSlot,
}: PresentationRailProps) {
  const { t, i18n } = useTranslation("chat");
  const normalized = useMemo(() => ensurePresentation(presentation), [presentation]);
  const filled = normalized.slots.filter((slot) => slot.card).length;
  const [confirmSlotId, setConfirmSlotId] = useState<string | null>(null);
  const [clearingSlotId, setClearingSlotId] = useState<string | null>(null);

  useEffect(() => {
    if (!confirmSlotId) return;
    const timer = window.setTimeout(() => setConfirmSlotId(null), 3500);
    return () => window.clearTimeout(timer);
  }, [confirmSlotId]);

  const handleClearClick = async (event: MouseEvent<HTMLButtonElement>, slotId: string) => {
    event.stopPropagation();
    if (!onClearSlot || clearingSlotId) return;
    if (confirmSlotId !== slotId) {
      setConfirmSlotId(slotId);
      return;
    }
    setConfirmSlotId(null);
    setClearingSlotId(slotId);
    try {
      await onClearSlot(slotId);
    } finally {
      setClearingSlotId((curr) => (curr === slotId ? null : curr));
    }
  };

  const firstEmptyIndex = normalized.slots.findIndex((slot) => !slot.card);
  const firstEmptySlot =
    firstEmptyIndex >= 0
      ? { slot_id: normalized.slots[firstEmptyIndex].slot_id, index: firstEmptyIndex }
      : undefined;
  const date = new Date(normalized.updated_at || "");
  const updated =
    filled && Number.isFinite(date.getTime())
      ? date.toLocaleString(i18n.language, {
          month: "short",
          day: "numeric",
          hour: "2-digit",
          minute: "2-digit",
        })
      : "";
  const toggleRef = useRef<HTMLButtonElement>(null);
  const restoreToggleFocus = useRef(false);
  useLayoutEffect(() => {
    if (restoreToggleFocus.current) toggleRef.current?.focus();
    restoreToggleFocus.current = false;
  }, [compact]);
  const toggleCompact = (event: MouseEvent<HTMLButtonElement>) => {
    restoreToggleFocus.current = document.activeElement === event.currentTarget;
    onToggleCompact?.();
  };
  const closeLabel = t("presentationCloseDockAction");
  return (
    <section
      className="@container flex h-full min-h-0 w-full flex-col"
      aria-label={t("presentationSectionLabel")}
      data-presentation-density={compact ? "compact" : "expanded"}
    >
      {compact ? (
        <div className="flex shrink-0 justify-center border-b border-[var(--glass-border-subtle)] py-1.5">
          <SidePanelButton
            title={t("presentationExpandSlots")}
            ref={toggleRef}
            onClick={toggleCompact}
          >
            <LcdIcon icon={PanelRightOpen} glyph="square-chevron-left" />
          </SidePanelButton>
        </div>
      ) : (
        <SidePanelHeader
          title={t("presentationTitle")}
          subtitle={`${filled}/${normalized.slots.length}${updated ? ` · ${t("presentationUpdatedAt", { value: updated })}` : ""}`}
          onClose={onClose}
          closeLabel={closeLabel}
        >
          {onToggleCompact && (
            <SidePanelButton
              title={t("presentationCompactSlots")}
              ref={toggleRef}
              onClick={toggleCompact}
            >
              <LcdIcon icon={PanelRightClose} glyph="square-chevron-right" />
            </SidePanelButton>
          )}
        </SidePanelHeader>
      )}
      <div
        className={classNames(
          "min-h-0 flex-1 overflow-y-auto scrollbar-subtle",
          compact ? "p-2" : "p-3",
        )}
      >
        <div className={"flex flex-col gap-2"}>
          {normalized.slots.map((slot, index) => {
            const card = slot.card;
            if (!card) return null;
            const attention = !!attentionSlots?.[slot.slot_id];
            const label = t("presentationOpenSlot", { index: index + 1, title: card.title });
            const canClear = !compact && !readOnly && Boolean(onClearSlot);
            const isConfirming = confirmSlotId === slot.slot_id;
            const isClearing = clearingSlotId === slot.slot_id;
            return (
              <div
                key={slot.slot_id}
                className="group/slot relative min-w-0"
                onMouseLeave={() => {
                  if (isConfirming) setConfirmSlotId(null);
                }}
              >
                <button
                  type="button"
                  title={card.title}
                  aria-label={attention ? `${label} · ${t("presentationUpdatedNotice")}` : label}
                  data-presentation-slot
                  data-presentation-highlight={
                    slot.slot_id === normalized.highlight_slot_id || undefined
                  }
                  data-presentation-attention={attention || undefined}
                  onClick={() => onOpenSlot(slot.slot_id)}
                  className={classNames(
                    "relative w-full min-w-0 overflow-hidden rounded-lg border border-[var(--glass-panel-border)] text-left transition-colors hover:bg-[var(--glass-tab-bg)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2",
                    compact
                      ? "flex h-12 items-center justify-center"
                      : classNames("flex items-center gap-3 p-2.5", canClear && "pr-10"),
                    slot.slot_id === normalized.highlight_slot_id && "bg-[var(--glass-tab-bg)]",
                    attention && (isDark ? "ring-2 ring-cyan-300/60" : "ring-2 ring-cyan-600/50"),
                  )}
                >
                  <div
                    className={classNames(
                      "pointer-events-none flex items-center justify-center overflow-hidden",
                      compact
                        ? "h-7 w-7"
                        : "h-12 w-16 shrink-0 rounded-md bg-[var(--color-bg-secondary)]",
                    )}
                  >
                    <PresentationSlotPreview
                      key={`${slot.slot_id}:${card.published_at}:${card.content.url || ""}`}
                      groupId={groupId}
                      slot={slot}
                    />
                  </div>
                  {!compact && (
                    <div className="flex min-w-0 flex-1 items-start gap-2">
                      <span className="text-xs tabular-nums text-[var(--color-text-tertiary)]">
                        {index + 1}
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-medium">{card.title}</span>
                        {(card.summary || card.content.url || card.content.workspace_rel_path) && (
                          <span className="mt-1 block truncate text-xs text-[var(--color-text-secondary)]">
                            {card.summary || card.content.url || card.content.workspace_rel_path}
                          </span>
                        )}
                      </span>
                    </div>
                  )}
                  {compact && (
                    <span className="absolute bottom-0.5 left-1 text-[9px] text-[var(--color-text-tertiary)]">
                      {index + 1}
                    </span>
                  )}
                  {attention && (
                    <span
                      data-status-dot="active"
                      className="absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-cyan-500"
                      aria-hidden="true"
                    />
                  )}
                </button>
                {canClear ? (
                  <button
                    type="button"
                    disabled={isClearing}
                    data-presentation-clear-slot={slot.slot_id}
                    data-presentation-clear-confirm={isConfirming ? "true" : undefined}
                    title={
                      isConfirming
                        ? t("presentationClearConfirm", { index: index + 1 })
                        : t("presentationClearAction")
                    }
                    aria-label={
                      isConfirming
                        ? t("presentationClearConfirm", { index: index + 1 })
                        : `${t("presentationClearAction")} ${card.title}`
                    }
                    onClick={(event) => void handleClearClick(event, slot.slot_id)}
                    className={classNames(
                      "absolute right-2 top-1/2 -translate-y-1/2 inline-flex items-center justify-center rounded-md transition-all focus-visible:opacity-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1",
                      isConfirming
                        ? "h-6 border border-rose-500/35 bg-rose-500/12 px-2 text-[11px] font-medium text-rose-600 opacity-100 hover:bg-rose-500/20 dark:border-rose-400/35 dark:bg-rose-400/15 dark:text-rose-300 dark:hover:bg-rose-400/25"
                        : "h-7 w-7 text-[var(--color-text-tertiary)] opacity-0 hover:bg-rose-500/10 hover:text-rose-600 group-hover/slot:opacity-100 group-focus-within/slot:opacity-100 pointer-coarse:opacity-80 dark:hover:bg-rose-400/15 dark:hover:text-rose-400",
                      isClearing && "cursor-wait opacity-60",
                    )}
                  >
                    {isConfirming ? (
                      <span>{t("presentationClearAction")}</span>
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} aria-hidden="true" />
                    )}
                  </button>
                ) : null}
              </div>
            );
          })}
          {!readOnly && onPinSlot && firstEmptySlot ? (
            <button
              type="button"
              key={firstEmptySlot.slot_id}
              title={t("presentationPinSlotTitle", { index: firstEmptySlot.index + 1 })}
              aria-label={t("presentationPinSlotTitle", { index: firstEmptySlot.index + 1 })}
              data-presentation-pin-next
              onClick={() => onPinSlot(firstEmptySlot.slot_id)}
              className={
                compact
                  ? "flex h-12 w-full items-center justify-center rounded-lg border border-[var(--glass-panel-border)] text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2"
                  : "flex items-center gap-2 rounded-lg border border-[var(--glass-panel-border)] px-2.5 py-2 text-left text-xs text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2"
              }
            >
              <LcdIcon icon={Plus} glyph="plus" className="h-4 w-4" />
              {!compact && (
                <span>{t("presentationPinSlotTitle", { index: firstEmptySlot.index + 1 })}</span>
              )}
            </button>
          ) : null}
        </div>
        {!compact && filled === 0 && (
          <p className="mt-3 text-xs leading-5 text-[var(--color-text-tertiary)]">
            {t(readOnly ? "presentationEmptyReadOnlyHint" : "presentationEmptyActionHint")}
          </p>
        )}
      </div>
      {compact && onClose && (
        <div className="flex shrink-0 justify-center border-t border-[var(--glass-border-subtle)] py-1">
          <SidePanelButton title={closeLabel} onClick={onClose}>
            <LcdIcon icon={X} glyph="close" />
          </SidePanelButton>
        </div>
      )}
    </section>
  );
}
