import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AttachmentIcon, CheckIcon, FilterIcon, PinIcon } from "../../components/Icons";
import { ActorAvatar } from "../../components/ActorAvatar";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import { useActorDisplayNameMap } from "../../hooks/useActorDisplayName";
import type { ChatFilter, ChatSenderFilter } from "../../stores/useUIStore";
import type { Actor } from "../../types";
import { classNames } from "../../utils/classNames";
import type { SharedDisplayGroup } from "../../utils/memberDisplayNames";

export interface ChatFilterPopoverProps {
  filter: ChatFilter;
  senders: ChatSenderFilter;
  actors: Actor[];
  /** 共享工作组的远端成员与远端 Agent，用于补齐发言者筛选项与名称消歧。 */
  sharedGroup?: SharedDisplayGroup | null;
  isDark: boolean;
  /** 是否提供「已固定」视图；提供时附带已知计数。 */
  pinned: { count: number | null } | null;
  /** 是否提供「附件」视图。 */
  attachmentsOffered?: boolean;
  /** 主时间线是否默认折叠连续的 Agent 内部协作消息。 */
  collapseInternalChatter: boolean;
  onToggleCollapseInternalChatter: () => void;
  onFilterChange: (next: ChatFilter) => void;
  onSendersChange: (next: ChatSenderFilter) => void;
  onClearAll: () => void;
  /** 移动端顶栏使用 44px 触控热区，桌面端沿用 32px 工具栏图标尺寸。 */
  mobile?: boolean;
  className?: string;
}

/**
 * 顶栏轻量「筛选」入口与分组面板：
 * 将消息降噪（全部 / 与我相关 / 折叠内部协作）、群资料视图（已固定 / 附件）
 * 与按发言者多选收拢在一处，未筛选时主聊天区 0 常驻占高。
 */
export function ChatFilterPopover({
  filter,
  senders,
  actors,
  sharedGroup,
  isDark,
  pinned,
  attachmentsOffered = true,
  collapseInternalChatter,
  onToggleCollapseInternalChatter,
  onFilterChange,
  onSendersChange,
  onClearAll,
  mobile = false,
  className,
}: ChatFilterPopoverProps) {
  const { t } = useTranslation("chat");
  const [open, setOpen] = useState(false);

  const hasActiveFilter = filter !== "all" || senders.length > 0;

  // 合并本机智能体（领班排前）、共享群其他真人与远端智能体，并保留已离开但仍在筛选中的发言者以便取消勾选。
  const senderOptions = useMemo(() => {
    const items: Array<{ id: string; kind: "actor" | "person"; actor?: Actor }> = [];
    const seen = new Set<string>(["user"]);

    const sortedActors = [...actors].sort(
      (a, b) => Number(b.role === "foreman") - Number(a.role === "foreman"),
    );
    for (const actor of sortedActors) {
      if (!actor.id || seen.has(actor.id)) continue;
      seen.add(actor.id);
      items.push({ id: actor.id, kind: "actor", actor });
    }

    if (sharedGroup) {
      const activeHandles = new Set<string>();
      for (const person of sharedGroup.people ?? []) {
        const handle = String(person.handle || "").trim();
        if (!handle || person.removed || handle === sharedGroup.handle) continue;
        activeHandles.add(handle);
        const id = `user:${handle}`;
        if (seen.has(id)) continue;
        seen.add(id);
        items.push({ id, kind: "person" });
      }
      for (const agent of sharedGroup.agents ?? []) {
        const id = String(agent.id || "").trim();
        if (!id || !agent.enabled || !activeHandles.has(agent.handle) || seen.has(id)) continue;
        seen.add(id);
        items.push({ id, kind: "actor", actor: { id, title: agent.title } as Actor });
      }
    }

    for (const id of senders) {
      if (!id || seen.has(id)) continue;
      seen.add(id);
      items.push({
        id,
        kind: id.startsWith("user:") ? "person" : "actor",
        actor: id.startsWith("user:") ? undefined : ({ id } as Actor),
      });
    }
    return items;
  }, [actors, senders, sharedGroup]);

  const displayNameMap = useActorDisplayNameMap(actors, sharedGroup);

  const applyFilter = (next: ChatFilter, closeAfter = false) => {
    // 浮层展开状态下不能触发浏览器 View Transition：::view-transition 会进入 Top Layer，
    // 盖住仍然打开的 Popover 造成图层错乱，直接即时切换筛选更干脆。
    if (closeAfter) setOpen(false);
    if (next === filter) return;
    onFilterChange(next);
  };

  const toggleViewFilter = (target: "pinned" | "attachments") => {
    const next: ChatFilter = filter === target ? "all" : target;
    applyFilter(next, true);
  };

  const toggleSender = (senderId: string) => {
    const next = senders.includes(senderId)
      ? senders.filter((id) => id !== senderId)
      : [...senders, senderId];
    onSendersChange(next);
  };

  const showViewsSection = Boolean(pinned) || attachmentsOffered;
  const triggerLabel = hasActiveFilter ? t("filterPanel.activeTitle") : t("filterPanel.title");

  return (
    <Popover open={open} onOpenChange={setOpen} modal={false}>
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={triggerLabel}
          title={triggerLabel}
          aria-expanded={open}
          data-chat-filter-trigger
          data-chat-filter-active={hasActiveFilter ? "true" : undefined}
          className={classNames(
            "relative inline-flex shrink-0 items-center justify-center rounded-md transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-text-secondary)]",
            mobile
              ? "h-[44px] w-[44px] md:h-8 md:w-8"
              : "h-8 w-8 pointer-coarse:h-10 pointer-coarse:w-10",
            open || hasActiveFilter
              ? "bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)]"
              : "text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
            className,
          )}
        >
          <FilterIcon size={mobile ? 17 : 15} strokeWidth={1.5} aria-hidden="true" />
          {hasActiveFilter ? (
            <span
              data-chat-filter-dot
              aria-hidden="true"
              className={classNames(
                "absolute h-1.5 w-1.5 rounded-full bg-[var(--color-accent-primary)]",
                mobile ? "right-2.5 top-2.5 md:right-1.5 md:top-1.5" : "right-1.5 top-1.5",
              )}
            />
          ) : null}
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        sideOffset={6}
        collisionPadding={12}
        className="w-[18rem] max-w-[calc(100vw-1.5rem)] p-2"
        data-chat-filter-popover
      >
        {/* 区块一：消息范围与主线降噪 */}
        <div className="space-y-1.5">
          <div className="px-2 pt-0.5 text-[11px] font-medium text-[var(--color-text-tertiary)]">
            {t("filterPanel.scope")}
          </div>
          <div
            className="grid grid-cols-2 gap-0.5 rounded-xl bg-[var(--glass-tab-bg)] p-0.5"
            role="group"
            aria-label={t("filterPanel.scope")}
          >
            {(
              [
                ["all", t("filterAll")],
                ["user", t("filterUser")],
              ] as const
            ).map(([key, label]) => {
              const active = filter === key;
              return (
                <button
                  key={key}
                  type="button"
                  aria-pressed={active}
                  data-chat-filter-option={key}
                  onClick={() => applyFilter(key)}
                  className={classNames(
                    "flex h-8 items-center justify-center rounded-[10px] px-2 text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
                    active
                      ? "bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)] shadow-[0_1px_2px_rgba(17,18,20,0.08)] dark:shadow-none"
                      : "text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]",
                  )}
                >
                  {label}
                </button>
              );
            })}
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={collapseInternalChatter}
            data-chat-filter-collapse-chatter
            onClick={onToggleCollapseInternalChatter}
            className={classNames(
              "flex w-full items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
              filter === "all" && senders.length === 0
                ? "text-[var(--color-text-primary)]"
                : "text-[var(--color-text-secondary)] opacity-75",
            )}
          >
            <span className="truncate">{t("filterPanel.collapseInternalChatter")}</span>
            <span
              aria-hidden="true"
              className={classNames(
                "relative inline-flex h-4 w-7 shrink-0 items-center rounded-full transition-colors duration-150",
                collapseInternalChatter
                  ? "bg-[var(--color-text-primary)]"
                  : "bg-[var(--glass-border-subtle)]",
              )}
            >
              <span
                className={classNames(
                  "inline-block h-3 w-3 rounded-full bg-[var(--color-bg-primary)] shadow-xs transition-transform duration-150",
                  collapseInternalChatter ? "translate-x-3.5" : "translate-x-0.5",
                )}
              />
            </span>
          </button>
        </div>

        {/* 区块二：群资料视图（已固定 / 附件） */}
        {showViewsSection ? (
          <div className="mt-2 border-t border-[var(--glass-border-subtle)] pt-2">
            <div className="px-2 pb-1.5 text-[11px] font-medium text-[var(--color-text-tertiary)]">
              {t("filterPanel.views")}
            </div>
            <div
              className={classNames(
                "grid gap-1.5",
                pinned && attachmentsOffered ? "grid-cols-2" : "grid-cols-1",
              )}
            >
              {pinned ? (
                <button
                  type="button"
                  aria-pressed={filter === "pinned"}
                  data-chat-filter-option="pinned"
                  onClick={() => toggleViewFilter("pinned")}
                  className={classNames(
                    "flex h-9 items-center justify-between gap-1.5 rounded-xl border px-2.5 text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
                    filter === "pinned"
                      ? "border-[var(--color-text-primary)]/35 bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)]"
                      : "border-[var(--glass-border-subtle)] bg-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
                  )}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    <PinIcon size={13} className="shrink-0" aria-hidden="true" />
                    <span className="truncate">{t("filterPinned")}</span>
                  </span>
                  {pinned.count !== null ? (
                    <span
                      className="shrink-0 text-[11px] tabular-nums text-[var(--color-text-tertiary)]"
                      data-chat-filter-pinned-count
                    >
                      {pinned.count}
                    </span>
                  ) : null}
                </button>
              ) : null}
              {attachmentsOffered ? (
                <button
                  type="button"
                  aria-pressed={filter === "attachments"}
                  data-chat-filter-option="attachments"
                  onClick={() => toggleViewFilter("attachments")}
                  className={classNames(
                    "flex h-9 items-center gap-1.5 rounded-xl border px-2.5 text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
                    filter === "attachments"
                      ? "border-[var(--color-text-primary)]/35 bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)]"
                      : "border-[var(--glass-border-subtle)] bg-transparent text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
                  )}
                >
                  <AttachmentIcon size={13} className="shrink-0" aria-hidden="true" />
                  <span className="truncate">{t("filterAttachments")}</span>
                </button>
              ) : null}
            </div>
          </div>
        ) : null}

        {/* 区块三：按发言者多选 */}
        <div className="mt-2 border-t border-[var(--glass-border-subtle)] pt-2">
          <div className="flex items-center justify-between px-2 pb-1">
            <span className="text-[11px] font-medium text-[var(--color-text-tertiary)]">
              {t("senderLabel")}
            </span>
            {senders.length > 0 ? (
              <button
                type="button"
                data-chat-filter-clear-senders
                onClick={() => onSendersChange([])}
                className="text-[11px] text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-primary)]"
              >
                {t("filterPanel.clearSenders")}
              </button>
            ) : null}
          </div>
          <div
            className="max-h-48 space-y-0.5 overflow-y-auto"
            role="group"
            aria-label={t("senderFilter")}
          >
            {/* 用户本人 */}
            {(() => {
              const selected = senders.includes("user");
              return (
                <button
                  type="button"
                  aria-pressed={selected}
                  data-chat-filter-sender="user"
                  onClick={() => toggleSender("user")}
                  className={classNames(
                    "flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
                    selected
                      ? "bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)]"
                      : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
                  )}
                >
                  <ActorAvatar
                    isUser
                    isDark={isDark}
                    sizeClassName="h-5 w-5"
                    textClassName="text-[10px]"
                  />
                  <span className="min-w-0 flex-1 truncate">{t("messageAuthorYou")}</span>
                  {selected ? (
                    <CheckIcon size={13} className="shrink-0 text-[var(--color-text-primary)]" />
                  ) : null}
                </button>
              );
            })()}
            {/* 群内智能体与共享群成员 */}
            {senderOptions.map(({ id, kind, actor }) => {
              const selected = senders.includes(id);
              const fallbackLabel = id.startsWith("user:") ? id.slice(5) || id : id;
              const label = displayNameMap.get(id) || fallbackLabel;
              return (
                <button
                  key={id}
                  type="button"
                  aria-pressed={selected}
                  data-chat-filter-sender={id}
                  onClick={() => toggleSender(id)}
                  className={classNames(
                    "flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
                    selected
                      ? "bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)]"
                      : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]",
                  )}
                >
                  {kind === "person" ? (
                    <span
                      aria-hidden="true"
                      className="grid h-5 w-5 shrink-0 place-items-center rounded-full bg-[var(--glass-tab-bg)] text-[10px] font-medium uppercase text-[var(--color-text-secondary)]"
                    >
                      {Array.from(label)[0] || "?"}
                    </span>
                  ) : (
                    <ActorAvatar
                      avatarUrl={actor?.avatar_url}
                      avatarBadge={actor?.avatar_badge}
                      runtime={actor?.runtime}
                      title={label}
                      isDark={isDark}
                      sizeClassName="h-5 w-5"
                      textClassName="text-[10px]"
                    />
                  )}
                  <span className="min-w-0 flex-1 truncate">{label}</span>
                  {actor?.role === "foreman" ? (
                    <span className="shrink-0 rounded bg-[var(--glass-tab-bg)] px-1.5 py-0.5 text-[10px] font-normal text-[var(--color-text-tertiary)]">
                      {t("senderForeman")}
                    </span>
                  ) : null}
                  {selected ? (
                    <CheckIcon size={13} className="shrink-0 text-[var(--color-text-primary)]" />
                  ) : null}
                </button>
              );
            })}
          </div>
        </div>

        {/* 底部一键恢复全部（仅在有筛选生效时显示） */}
        {hasActiveFilter ? (
          <div className="mt-2 border-t border-[var(--glass-border-subtle)] pt-1.5">
            <button
              type="button"
              data-chat-filter-reset-all
              onClick={() => {
                onClearAll();
                setOpen(false);
              }}
              className="flex h-8 w-full items-center justify-center rounded-lg text-xs text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)]"
            >
              {t("filterPanel.resetAll")}
            </button>
          </div>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}
