import {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { AttachmentLightbox } from "../../components/messageBubble/AttachmentLightbox";
import { MobileSidebarKey } from "../../components/layout/MobileSidebarKey";
import { useAttachmentPreviewStore } from "../../stores/useAttachmentPreviewStore";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta, LedgerEvent } from "../../types";
import {
  approvalItemKey,
  groupTitleFor,
  inboxGroupOrder,
  inboxReadable,
  inboxStillOpen,
  inboxUnknown,
} from "./inbox";
import { aggregatePendingIndicator } from "./indicator";
import { NeedsYouApprovalRow, NeedsYouDoneUnreadSection, NeedsYouErrorRow } from "./NeedsYouPanels";
import type { Summary } from "./usePendingSummary";

const EMPTY_SUMMARIES: Record<string, Summary> = {};
import { PendingIndicatorText } from "./PendingIndicator";
import { PendingReplyInboxRow } from "./PendingReplyInboxRow";
import { PendingReplyStoreContext, replyKey } from "./store";
import { usePendingPages } from "./usePendingPages";
import { useVisiblePendingSummary } from "./useVisiblePendingSummary";

type Shown = Map<string, string>;

type GroupPagesSnapshot = {
  groupId: string;
  events: LedgerEvent[];
  loaded: boolean;
  loading: boolean;
  error: boolean;
  daemonUnsupported: boolean;
  accessDenied: boolean;
  unverified: boolean;
  hasMore: boolean;
  refresh: () => void;
  loadMore: () => Promise<void | false> | false;
};

/**
 * 附件全屏预览层：当前未选中具体工作组会话时，由本页统一托管所有跨群附件看图。
 */
function InboxAttachmentViewer({ isDark }: { isDark: boolean }) {
  const groupId = useAttachmentPreviewStore((state) => state.viewing?.panelGroupId ?? "");
  return groupId ? (
    <AttachmentLightbox groupId={groupId} isDark={isDark} canOpenInPanel={false} />
  ) : null;
}

/**
 * 无视图数据采集器：仅对有待回复计数的工作组调用 usePendingPages，
 * 把结果上抛给 PendingInbox，从而合并渲染为一条无割裂的统一细线待办流。
 */
function GroupPendingCollector({
  groupId,
  groupTitle,
  shown,
  onSnapshot,
  onRemove,
}: {
  groupId: string;
  groupTitle: string;
  shown: Shown;
  onSnapshot: (snapshot: GroupPagesSnapshot) => void;
  onRemove: (groupId: string) => void;
}) {
  const pages = usePendingPages(groupId, true);
  const openEvents = useMemo(
    () => pages.events.filter((event) => event.id && inboxStillOpen(event)),
    [pages.events],
  );

  useEffect(() => {
    for (const event of openEvents) shown.set(replyKey(groupId, event.id!), groupTitle);
  }, [groupId, groupTitle, openEvents, shown]);

  useEffect(() => {
    onSnapshot({
      groupId,
      events: openEvents,
      loaded: pages.loaded,
      loading: pages.loading,
      error: pages.error,
      daemonUnsupported: pages.daemonUnsupported,
      accessDenied: pages.accessDenied,
      unverified: pages.unverified,
      hasMore: pages.hasMore,
      refresh: pages.refresh,
      loadMore: pages.loadMore,
    });
  }, [
    groupId,
    onSnapshot,
    openEvents,
    pages.accessDenied,
    pages.daemonUnsupported,
    pages.error,
    pages.hasMore,
    pages.loaded,
    pages.loading,
    pages.loadMore,
    pages.refresh,
    pages.unverified,
  ]);

  useEffect(() => () => onRemove(groupId), [groupId, onRemove]);
  return null;
}

/** 跨工作组「待你答复 / Needs You」统一极简细线待办流。 */
export function PendingInbox({
  orderedGroups,
  archivedGroupIds,
  isDark,
  groupLabelById,
  onOpenSidebar,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onOpenGroup,
  onOpenActor,
  onOpenMessage,
}: {
  orderedGroups: readonly GroupMeta[];
  archivedGroupIds: readonly string[];
  isDark: boolean;
  groupLabelById: Record<string, string>;
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  voiceMenuKey?: ReactNode;
  voiceStatusBar?: ReactNode;
  onOpenGroup: (groupId: string) => void;
  onOpenActor?: (groupId: string, actorId: string) => void;
  onOpenMessage: (groupId: string, eventId: string) => void;
}) {
  const { t } = useTranslation(["layout", "chat", "common"]);
  const summary = useVisiblePendingSummary();
  const store = useContext(PendingReplyStoreContext);
  const groups = useMemo(
    () => inboxGroupOrder(orderedGroups, archivedGroupIds),
    [orderedGroups, archivedGroupIds],
  );
  const shownRef = useRef<Shown>(new Map());
  const listRef = useRef<HTMLDivElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const [resolvedApprovalKeys, setResolvedApprovalKeys] = useState<Record<string, boolean>>({});
  const [groupSnapshots, setGroupSnapshots] = useState<Record<string, GroupPagesSnapshot>>({});

  const handleSnapshot = useCallback((snapshot: GroupPagesSnapshot) => {
    setGroupSnapshots((prev) => {
      const current = prev[snapshot.groupId];
      if (
        current &&
        current.events === snapshot.events &&
        current.loaded === snapshot.loaded &&
        current.loading === snapshot.loading &&
        current.error === snapshot.error &&
        current.daemonUnsupported === snapshot.daemonUnsupported &&
        current.accessDenied === snapshot.accessDenied &&
        current.unverified === snapshot.unverified &&
        current.hasMore === snapshot.hasMore
      ) {
        return prev;
      }
      return { ...prev, [snapshot.groupId]: snapshot };
    });
  }, []);

  const handleRemoveSnapshot = useCallback((groupId: string) => {
    setGroupSnapshots((prev) => {
      if (!(groupId in prev)) return prev;
      const next = { ...prev };
      delete next[groupId];
      return next;
    });
  }, []);

  const markApprovalResolved = useCallback((key: string) => {
    setResolvedApprovalKeys((prev) => ({ ...prev, [key]: true }));
  }, []);

  // 已在列表内确认答复后给出一次轻提示。
  useEffect(() => {
    if (!store) return;
    return store.subscribe((state, previous) => {
      for (const [key, title] of shownRef.current) {
        if (state.entries[key]?.confirmed && !previous.entries[key]?.confirmed)
          useUIStore
            .getState()
            .showNotice({ message: t("pendingInboxAnswered", { group: title }) });
      }
    });
  }, [store, t]);

  // 键盘焦点接力：当前聚焦行离开列表后自动将焦点交给下一条，或回到页面标题。
  useEffect(() => {
    const root = listRef.current;
    if (!root) return;
    let lastIndex: number | null = null;
    const cards = () => Array.from(root.querySelectorAll<HTMLElement>("[data-pending-inbox-card]"));
    const remember = (target: Element | null) => {
      const card = target?.closest<HTMLElement>("[data-pending-inbox-card]");
      lastIndex = card && root.contains(card) ? cards().indexOf(card) : null;
    };
    const onFocusIn = (event: FocusEvent) => remember(event.target as Element | null);
    const observer = new MutationObserver(() => {
      if (lastIndex === null) return;
      const active = document.activeElement;
      if (active && active !== document.body) {
        remember(active);
        return;
      }
      const list = cards();
      const index = Math.min(lastIndex, list.length - 1);
      const next = index >= 0 ? list[index] : undefined;
      (next ?? headingRef.current)?.focus();
      lastIndex = next ? index : null;
    });
    root.addEventListener("focusin", onFocusIn);
    observer.observe(root, { childList: true, subtree: true });
    return () => {
      root.removeEventListener("focusin", onFocusIn);
      observer.disconnect();
    };
  }, []);

  const openGroup = useCallback((groupId: string) => onOpenGroup(groupId), [onOpenGroup]);
  const openMember = useCallback(
    (groupId: string, actorId: string) => {
      if (onOpenActor && actorId) {
        onOpenActor(groupId, actorId);
      } else {
        onOpenGroup(groupId);
      }
    },
    [onOpenActor, onOpenGroup],
  );

  const summaries = summary?.summaries ?? EMPTY_SUMMARIES;
  const needsYouItems = useMemo(() => summary?.needsYou?.items ?? [], [summary?.needsYou?.items]);
  const groupById = useMemo(
    () => new Map(groups.map((group) => [String(group.group_id || "").trim(), group])),
    [groups],
  );
  const approvalItems = useMemo(
    () =>
      needsYouItems.filter(
        (item) => item.kind === "waiting_approval" && !resolvedApprovalKeys[approvalItemKey(item)],
      ),
    [needsYouItems, resolvedApprovalKeys],
  );
  const errorItems = useMemo(
    () => needsYouItems.filter((item) => item.kind === "member_error"),
    [needsYouItems],
  );
  const doneUnreadItems = useMemo(
    () => needsYouItems.filter((item) => item.kind === "done_unread"),
    [needsYouItems],
  );
  const effectiveSummaries = useMemo(() => {
    // 扣除已在页面内乐观处理完毕但后端尚未回包的审批数，避免页头计数与列表行数短暂错位。
    const resolvedByGroup = new Map<string, number>();
    for (const item of needsYouItems) {
      if (item.kind !== "waiting_approval") continue;
      if (!resolvedApprovalKeys[approvalItemKey(item)]) continue;
      resolvedByGroup.set(item.group_id, (resolvedByGroup.get(item.group_id) ?? 0) + 1);
    }
    if (resolvedByGroup.size === 0) return summaries;
    const adjusted: Record<string, Summary> = { ...summaries };
    for (const [gid, count] of resolvedByGroup) {
      const current = adjusted[gid];
      if (!current?.urgentExtra) continue;
      const nextExtra = Math.max(0, current.urgentExtra - count);
      adjusted[gid] =
        nextExtra > 0
          ? { ...current, urgentExtra: nextExtra }
          : { ...current, urgentExtra: undefined };
    }
    return adjusted;
  }, [needsYouItems, resolvedApprovalKeys, summaries]);
  const total = summary
    ? aggregatePendingIndicator(
        effectiveSummaries,
        groups.map((group) => group.group_id),
      )
    : null;
  const daemonUnsupported = groups.some((group) => summaries[group.group_id]?.daemonUnsupported);
  const readable = useMemo(
    () => groups.filter((group) => inboxReadable(summaries[group.group_id])),
    [groups, summaries],
  );
  const unknown = useMemo(
    () => groups.filter((group) => inboxUnknown(summaries[group.group_id])),
    [groups, summaries],
  );

  // 按工作组既有顺序汇总全部待回复行。
  const replyRows = useMemo(() => {
    const rows: {
      groupId: string;
      groupTitle: string;
      event: LedgerEvent;
      readOnly: boolean;
      refresh: () => void;
    }[] = [];
    for (const group of readable) {
      const groupId = String(group.group_id || "").trim();
      const snapshot = groupSnapshots[groupId];
      if (!snapshot) continue;
      const groupTitle = groupTitleFor(groupId, groupById, groupLabelById);
      for (const event of snapshot.events) {
        rows.push({
          groupId,
          groupTitle,
          event,
          readOnly: snapshot.unverified,
          refresh: snapshot.refresh,
        });
      }
    }
    return rows;
  }, [groupById, groupLabelById, groupSnapshots, readable]);

  const loadingReplies = readable.some((group) => {
    const snapshot = groupSnapshots[group.group_id];
    return !snapshot || (!snapshot.loaded && snapshot.loading);
  });
  const groupErrors = readable
    .map((group) => ({ group, snapshot: groupSnapshots[group.group_id] }))
    .filter((entry) => entry.snapshot?.error);
  const groupHasMore = readable
    .map((group) => ({ group, snapshot: groupSnapshots[group.group_id] }))
    .filter((entry) => entry.snapshot?.hasMore && !entry.snapshot?.error);

  const allUnknown =
    groups.length > 0 &&
    unknown.length === groups.length &&
    approvalItems.length === 0 &&
    errorItems.length === 0 &&
    doneUnreadItems.length === 0;
  const hasActionItems = approvalItems.length > 0 || errorItems.length > 0 || replyRows.length > 0;
  const noUrgentItems =
    !hasActionItems && !loadingReplies && groupErrors.length === 0 && unknown.length === 0;

  return (
    <div className="flex h-full min-h-0 flex-col" data-pending-inbox>
      {readable.map((group) => {
        const groupId = String(group.group_id || "").trim();
        return (
          <GroupPendingCollector
            key={groupId}
            groupId={groupId}
            groupTitle={groupTitleFor(groupId, groupById, groupLabelById)}
            shown={shownRef.current}
            onSnapshot={handleSnapshot}
            onRemove={handleRemoveSnapshot}
          />
        );
      })}

      <div className="flex h-12 shrink-0 items-center gap-2 border-b border-[var(--glass-border-subtle)] px-3">
        <MobileSidebarKey onOpenSidebar={onOpenSidebar} chetAttention={chetAttention} />
        {voiceMenuKey}
        <h1
          ref={headingRef}
          tabIndex={-1}
          className="min-w-0 truncate text-base font-semibold text-[var(--color-text-primary)] outline-none"
        >
          {t("pendingInbox")}
        </h1>
        {total ? <PendingIndicatorText indicator={total} /> : null}
      </div>

      {voiceStatusBar}

      <div ref={listRef} className="min-h-0 flex-1 overflow-y-auto px-3 py-4 sm:px-6">
        <div className="chat-reading-width relative mx-auto" data-message-column>
          {daemonUnsupported ? (
            <p role="status" className="px-2 py-4 text-sm text-[var(--color-text-secondary)]">
              {t("chat:pendingReply.daemonUnsupported")}
            </p>
          ) : allUnknown ? (
            <div
              role="status"
              className="flex items-center gap-2 px-2 py-4 text-sm text-[var(--color-text-secondary)]"
            >
              <span>{t("pendingInboxUnavailable")}</span>
              <button type="button" className="min-h-8 underline" onClick={summary?.refresh}>
                {t("common:retry")}
              </button>
            </div>
          ) : (
            <>
              {hasActionItems ? (
                <ul
                  data-needs-you-list
                  className="divide-y divide-[var(--glass-border-subtle)] border-b border-[var(--glass-border-subtle)]"
                >
                  {approvalItems.map((item) => (
                    <NeedsYouApprovalRow
                      key={approvalItemKey(item)}
                      item={item}
                      groupTitle={groupTitleFor(item.group_id, groupById, groupLabelById)}
                      onOpenGroup={openGroup}
                      onOpenMember={openMember}
                      onResolved={markApprovalResolved}
                      onRefresh={summary?.refresh}
                    />
                  ))}
                  {errorItems.map((item) => (
                    <NeedsYouErrorRow
                      key={`${item.group_id}:${item.actor_id}:${item.since}`}
                      item={item}
                      groupTitle={groupTitleFor(item.group_id, groupById, groupLabelById)}
                      onOpenMember={openMember}
                    />
                  ))}
                  {replyRows.map(({ groupId, groupTitle, event, readOnly, refresh }) => (
                    <PendingReplyInboxRow
                      key={`${groupId}:${event.id}`}
                      groupId={groupId}
                      groupTitle={groupTitle}
                      event={event}
                      isDark={isDark}
                      readOnly={readOnly}
                      onOpenGroup={openGroup}
                      onOpenMessage={onOpenMessage}
                      onDismissed={refresh}
                    />
                  ))}
                </ul>
              ) : null}

              {loadingReplies ? (
                <div
                  role="status"
                  className="px-2 py-3 text-xs text-[var(--color-text-tertiary)] sm:px-3"
                >
                  {t("common:loading")}
                </div>
              ) : null}

              {groupHasMore.map(({ group, snapshot }) => {
                const groupTitle = groupTitleFor(group.group_id, groupById, groupLabelById);
                return (
                  <div
                    key={`more:${group.group_id}`}
                    className="flex items-center gap-2 px-2 py-2 text-xs text-[var(--color-text-tertiary)] sm:px-3"
                  >
                    <span className="truncate">{groupTitle}</span>
                    <button
                      type="button"
                      className="underline hover:text-[var(--color-text-primary)] disabled:opacity-50"
                      disabled={snapshot.loading}
                      onClick={() => void snapshot.loadMore()}
                    >
                      {t("pendingInboxShowMore")}
                    </button>
                  </div>
                );
              })}

              {groupErrors.map(({ group, snapshot }) => {
                const groupTitle = groupTitleFor(group.group_id, groupById, groupLabelById);
                return (
                  <div
                    key={`err:${group.group_id}`}
                    role="status"
                    className="flex min-w-0 items-center gap-2 px-2 py-2.5 text-xs text-[var(--color-text-secondary)] sm:px-3"
                  >
                    <button
                      type="button"
                      onClick={() => openGroup(group.group_id)}
                      className="min-w-0 truncate font-medium text-[var(--color-text-primary)] hover:underline"
                    >
                      {groupTitle}
                    </button>
                    <span aria-hidden="true">·</span>
                    <span className="shrink-0">
                      {snapshot.accessDenied
                        ? t("pendingInboxGroupUnavailable")
                        : t(
                            snapshot.daemonUnsupported
                              ? "chat:pendingReply.daemonUnsupported"
                              : "chat:pendingReply.loadFailed",
                          )}
                    </span>
                    {snapshot.accessDenied ? null : (
                      <button
                        type="button"
                        className="shrink-0 underline hover:text-[var(--color-text-primary)]"
                        onClick={snapshot.refresh}
                      >
                        {t("common:retry")}
                      </button>
                    )}
                  </div>
                );
              })}

              {unknown.map((group) => (
                <div
                  key={group.group_id}
                  role="status"
                  className="flex min-w-0 items-center gap-2 px-2 py-2.5 text-xs text-[var(--color-text-secondary)] sm:px-3"
                  data-pending-inbox-unknown={group.group_id}
                >
                  <button
                    type="button"
                    className="min-w-0 truncate text-left font-medium text-[var(--color-text-primary)] hover:underline"
                    onClick={() => openGroup(group.group_id)}
                  >
                    {groupTitleFor(group.group_id, groupById, groupLabelById)}
                  </button>
                  <span aria-hidden="true">·</span>
                  <span className="shrink-0">{t("pendingInboxGroupUnavailable")}</span>
                  <button
                    type="button"
                    className="shrink-0 underline hover:text-[var(--color-text-primary)]"
                    onClick={summary?.refresh}
                  >
                    {t("common:retry")}
                  </button>
                </div>
              ))}

              {noUrgentItems ? (
                <p className="py-12 text-center text-sm text-[var(--color-text-tertiary)]">
                  {t("pendingInboxEmpty")}
                </p>
              ) : null}

              <NeedsYouDoneUnreadSection
                items={doneUnreadItems}
                groupById={groupById}
                groupLabelById={groupLabelById}
                onOpenGroup={openGroup}
                onOpenMessage={onOpenMessage}
              />
            </>
          )}
        </div>
      </div>

      <InboxAttachmentViewer isDark={isDark} />
    </div>
  );
}
