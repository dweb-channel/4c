import { useContext, useMemo } from "react";
import { ChevronRight, Layers } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useStore } from "zustand";
import type { ChatDisplayEvent } from "../../hooks/chat/chatInternalChatter";
import { TurnContext } from "../../features/turnActivity/liveActivity";
import type { Task } from "../../types";
import type { ToggleUpdate } from "../timelineUpdates/UpdateFold";
import { buildChatterFallbackDigest } from "./chatterFallbackDigestModel";

export interface ChatterFallbackDigestCardProps {
  messages: readonly ChatDisplayEvent[];
  displayNameMap: ReadonlyMap<string, string>;
  groupId: string;
  groupLabelById: Readonly<Record<string, string>>;
  taskById: ReadonlyMap<string, Task>;
  onToggleUpdate: ToggleUpdate;
}

export function ChatterFallbackDigestCard({
  messages,
  displayNameMap,
  groupId,
  groupLabelById,
  taskById,
  onToggleUpdate,
}: ChatterFallbackDigestCardProps) {
  const { t, i18n } = useTranslation("chat");
  const separator = /^(zh|ja)/i.test(i18n?.language || "") ? "、" : ", ";
  const hasActiveTurn = useStore(
    useContext(TurnContext),
    (state) => state.groupId === groupId && state.turns.length > 0,
  );

  const digest = useMemo(
    () =>
      buildChatterFallbackDigest({
        messages,
        displayNameMap,
        groupLabelById,
        taskById,
        separator,
        hasActiveTurn,
      }),
    [displayNameMap, groupLabelById, hasActiveTurn, messages, separator, taskById],
  );

  if (!digest) return null;

  const handleExpandAll = () => {
    for (const key of digest.collapsedKeys) {
      onToggleUpdate(key, true);
    }
  };

  return (
    <section
      data-chatter-fallback-digest
      aria-label={t("internalChatter.fallbackTitle")}
      className="my-2 rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)]/55 px-3.5 py-2.5 text-xs"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 font-medium text-[var(--color-text-secondary)]">
          <Layers className="h-3.5 w-3.5 shrink-0 text-[var(--color-text-muted)]" />
          <span className="truncate">{t("internalChatter.fallbackTitle")}</span>
        </div>
        <button
          type="button"
          onClick={handleExpandAll}
          data-chatter-fallback-expand-all
          className="inline-flex shrink-0 items-center rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
        >
          {t("internalChatter.fallbackExpandAll", { count: digest.totalMessages })}
        </button>
      </div>

      <ul className="mt-2 space-y-1">
        {digest.items.map((item) => (
          <li key={item.toggleKey}>
            <button
              type="button"
              onClick={() => onToggleUpdate(item.toggleKey, true)}
              data-chatter-fallback-item={item.toggleKey}
              className="group flex w-full items-center gap-2 rounded-lg px-2 py-1 text-left transition-colors hover:bg-[var(--color-bg-primary)]/80"
            >
              <ChevronRight className="h-3 w-3 shrink-0 text-[var(--color-text-muted)] transition-transform group-hover:translate-x-0.5" />
              {item.topicLabel ? (
                <span className="shrink-0 rounded bg-[var(--color-bg-primary)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--color-text-secondary)]">
                  {item.topicLabel}
                </span>
              ) : null}
              <span className="shrink-0 font-medium text-[var(--color-text-primary)]">
                {item.direction}
              </span>
              {item.snippet ? (
                <span className="min-w-0 flex-1 truncate text-[var(--color-text-secondary)]">
                  {item.snippet}
                </span>
              ) : null}
              {item.count > 1 ? (
                <span className="shrink-0 tabular-nums text-[10px] text-[var(--color-text-muted)]">
                  {t("internalChatter.fallbackCount", { count: item.count })}
                </span>
              ) : null}
            </button>
          </li>
        ))}
      </ul>

      {digest.hiddenTopicCount > 0 ? (
        <p className="mt-1.5 pl-2 text-[11px] text-[var(--color-text-muted)]">
          {t("internalChatter.fallbackMoreTopics", { count: digest.hiddenTopicCount })}
        </p>
      ) : null}
    </section>
  );
}
