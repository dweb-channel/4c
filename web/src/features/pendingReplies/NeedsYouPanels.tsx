import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRightIcon } from "../../components/Icons";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import type { NeedsYouItem } from "../../services/api/companion";
import { fetchHeadlessControlState, sendHeadlessControl } from "../../services/api/headlessControl";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta } from "../../types";
import { formatTime } from "../../utils/time";
import { approvalItemKey, groupTitleFor } from "./inbox";

function payloadString(payload: Record<string, unknown>, key: string): string {
  const value = payload[key];
  return typeof value === "string" ? value.trim() : "";
}

function payloadNumber(payload: Record<string, unknown>, key: string): number | null {
  const value = payload[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function buildApprovalIdempotencyKey(item: NeedsYouItem, allow: boolean): string {
  const requestId = payloadString(item.action_payload, "request_id") || item.since;
  return `needs-you:${item.group_id}:${item.actor_id}:${requestId}:${allow ? "allow" : "deny"}`;
}

/** 统一细线待办流中的待审批行（琥珀色点 + 摘要 + 来源 + 右侧拒绝/允许）。 */
export function NeedsYouApprovalRow({
  item,
  groupTitle,
  onOpenGroup,
  onOpenMember,
  onResolved,
  onRefresh,
}: {
  item: NeedsYouItem;
  groupTitle: string;
  onOpenGroup: (groupId: string) => void;
  onOpenMember: (groupId: string, actorId: string) => void;
  onResolved: (key: string) => void;
  onRefresh?: () => void;
}) {
  const { t, i18n } = useTranslation(["layout", "common"]);
  const [busy, setBusy] = useState<"allow" | "deny" | null>(null);
  const busyRef = useRef(false);
  const [rowError, setRowError] = useState("");
  const key = approvalItemKey(item);
  const timeText = formatTime(item.since, i18n.language);

  const handleApproval = useCallback(
    async (allow: boolean) => {
      if (busyRef.current) return;
      const requestId = payloadString(item.action_payload, "request_id");
      if (!requestId) {
        onOpenMember(item.group_id, item.actor_id);
        return;
      }
      busyRef.current = true;
      setBusy(allow ? "allow" : "deny");
      setRowError("");
      try {
        let generation = payloadString(item.action_payload, "generation");
        if (!generation) {
          const stateResp = await fetchHeadlessControlState(item.group_id, item.actor_id);
          if (stateResp.ok) {
            generation = String(stateResp.result.state?.generation || "").trim();
          }
        }
        if (!generation) {
          setRowError(t("needsYou.approvalStale"));
          return;
        }
        const resp = await sendHeadlessControl(
          item.group_id,
          item.actor_id,
          generation,
          { action: "permission", request_id: requestId, allow },
          { idempotencyKey: buildApprovalIdempotencyKey(item, allow) },
        );
        if (!resp.ok) {
          setRowError(resp.error.message || t("needsYou.approvalFailed"));
          return;
        }
        onResolved(key);
        useUIStore
          .getState()
          .showNotice({
            message: t(allow ? "needsYou.approvedNotice" : "needsYou.deniedNotice", {
              group: groupTitle,
              actor: item.actor_id,
            }),
          });
        onRefresh?.();
      } catch {
        setRowError(t("needsYou.approvalFailed"));
      } finally {
        busyRef.current = false;
        setBusy(null);
      }
    },
    [groupTitle, item, key, onOpenMember, onRefresh, onResolved, t],
  );

  return (
    <li
      data-needs-you-approval={key}
      data-needs-you-kind="waiting_approval"
      className="px-2 py-3 transition-colors hover:bg-[var(--glass-tab-bg)]/40 sm:px-3"
    >
      <div className="flex flex-col gap-2.5 sm:flex-row sm:items-start sm:justify-between sm:gap-4">
        <div className="flex min-w-0 flex-1 items-start gap-3">
          <span
            aria-hidden="true"
            className="mt-[7px] h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500 dark:bg-amber-400"
          />
          <div className="min-w-0 flex-1">
            <button
              type="button"
              onClick={() => onOpenMember(item.group_id, item.actor_id)}
              className="block w-full text-left text-[14px] font-medium leading-snug text-[var(--color-text-primary)] break-words line-clamp-2"
            >
              {item.summary || t("needsYou.approvalDefaultSummary")}
            </button>
            <div className="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
              <button
                type="button"
                onClick={() => onOpenGroup(item.group_id)}
                className="max-w-[180px] truncate text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] hover:underline"
              >
                {groupTitle}
              </button>
              {item.actor_id ? (
                <>
                  <span aria-hidden="true">·</span>
                  <button
                    type="button"
                    onClick={() => onOpenMember(item.group_id, item.actor_id)}
                    className="max-w-[140px] truncate hover:text-[var(--color-text-primary)] hover:underline"
                  >
                    {item.actor_id}
                  </button>
                </>
              ) : null}
              {timeText ? (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="shrink-0 tabular-nums">{timeText}</span>
                </>
              ) : null}
            </div>
            {rowError ? (
              <p role="alert" className="mt-1.5 text-xs text-rose-600 dark:text-rose-400">
                {rowError}
              </p>
            ) : null}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5 self-end sm:self-start sm:pt-0.5">
          <button
            type="button"
            disabled={Boolean(busy)}
            onClick={() => void handleApproval(false)}
            className="h-7 rounded-md border border-[var(--glass-border-subtle)] bg-transparent px-2.5 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
          >
            {busy === "deny" ? t("needsYou.submitting") : t("needsYou.deny")}
          </button>
          <button
            type="button"
            disabled={Boolean(busy)}
            onClick={() => void handleApproval(true)}
            className="h-7 rounded-md bg-[var(--color-accent-primary)] px-2.5 text-xs font-medium text-[var(--color-bg-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
          >
            {busy === "allow" ? t("needsYou.submitting") : t("needsYou.allow")}
          </button>
        </div>
      </div>
    </li>
  );
}

/** 统一细线待办流中的成员异常行（玫瑰色点 + 摘要 + 来源 + 整行点击直达成员）。 */
export function NeedsYouErrorRow({
  item,
  groupTitle,
  onOpenMember,
}: {
  item: NeedsYouItem;
  groupTitle: string;
  onOpenMember: (groupId: string, actorId: string) => void;
}) {
  const { t, i18n } = useTranslation("layout");
  const key = `${item.group_id}:${item.actor_id}:${item.since}`;
  const timeText = formatTime(item.since, i18n.language);

  return (
    <li data-needs-you-error={key} data-needs-you-kind="member_error">
      <button
        type="button"
        onClick={() => onOpenMember(item.group_id, item.actor_id)}
        className="group flex w-full items-start justify-between gap-3 px-2 py-3 text-left transition-colors hover:bg-[var(--glass-tab-bg)]/40 sm:px-3"
      >
        <div className="flex min-w-0 flex-1 items-start gap-3">
          <span
            aria-hidden="true"
            className="mt-[7px] h-1.5 w-1.5 shrink-0 rounded-full bg-rose-500 dark:bg-rose-400"
          />
          <div className="min-w-0 flex-1">
            <p className="text-[14px] font-medium leading-snug text-[var(--color-text-primary)] break-words line-clamp-2">
              {item.summary || t("needsYou.errorDefaultSummary")}
            </p>
            <div className="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
              <span className="max-w-[180px] truncate text-[var(--color-text-secondary)]">
                {groupTitle}
              </span>
              {item.actor_id ? (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="max-w-[140px] truncate text-rose-600/90 dark:text-rose-400/90">
                    {item.actor_id}
                  </span>
                </>
              ) : null}
              {timeText ? (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="shrink-0 tabular-nums">{timeText}</span>
                </>
              ) : null}
            </div>
          </div>
        </div>
        <ChevronRightIcon
          size={14}
          className="mt-1 shrink-0 text-[var(--color-text-tertiary)] opacity-55 transition-all group-hover:translate-x-0.5 group-hover:opacity-100"
        />
      </button>
    </li>
  );
}

/** 底部默认折叠的「已完成未读」轻入口，展开后沿用同一细线单行语言。 */
export function NeedsYouDoneUnreadSection({
  items,
  groupById,
  groupLabelById,
  onOpenGroup,
  onOpenMessage,
}: {
  items: readonly NeedsYouItem[];
  groupById: ReadonlyMap<string, GroupMeta>;
  groupLabelById: Record<string, string>;
  onOpenGroup: (groupId: string) => void;
  onOpenMessage: (groupId: string, eventId: string) => void;
}) {
  const { t, i18n } = useTranslation("layout");
  const [expanded, setExpanded] = useState(false);

  if (items.length === 0) return null;

  return (
    <section
      aria-labelledby="needs-you-done-heading"
      data-needs-you-section="done-unread"
      className="mt-3 pt-1"
    >
      <button
        id="needs-you-done-heading"
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="flex min-h-8 w-full items-center gap-1.5 rounded-md px-2 py-1 text-left text-xs font-medium text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)] sm:px-3"
      >
        <ChevronRightIcon
          size={13}
          className={`transition-transform duration-150 ${expanded ? "rotate-90" : ""}`}
        />
        <span>{t("needsYou.doneUnreadHeading", { count: items.length })}</span>
      </button>
      <SmoothDisclosure open={expanded}>
        <ul className="mt-1 divide-y divide-[var(--glass-border-subtle)]/60">
          {items.map((item) => {
            const eventId =
              item.resolution_event_id || payloadString(item.action_payload, "event_id");
            const unreadCount = payloadNumber(item.action_payload, "unread_count");
            const groupTitle = groupTitleFor(item.group_id, groupById, groupLabelById);
            const timeText = formatTime(item.since, i18n.language);
            const key = `${item.group_id}:${eventId || item.since}`;
            return (
              <li key={key} data-needs-you-done-item={item.group_id}>
                <button
                  type="button"
                  onClick={() => {
                    if (eventId) onOpenMessage(item.group_id, eventId);
                    else onOpenGroup(item.group_id);
                  }}
                  className="group flex w-full items-start justify-between gap-3 px-2 py-2.5 text-left transition-colors hover:bg-[var(--glass-tab-bg)]/40 sm:px-3"
                >
                  <div className="min-w-0 flex-1 pl-[18px]">
                    <p className="truncate text-[13px] text-[var(--color-text-secondary)] group-hover:text-[var(--color-text-primary)]">
                      {item.summary}
                    </p>
                    <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
                      <span className="max-w-[160px] truncate">{groupTitle}</span>
                      {item.actor_id ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="max-w-[120px] truncate">{item.actor_id}</span>
                        </>
                      ) : null}
                      {unreadCount && unreadCount > 1 ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <span>{t("needsYou.unreadCount", { count: unreadCount })}</span>
                        </>
                      ) : null}
                      {timeText ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="shrink-0 tabular-nums">{timeText}</span>
                        </>
                      ) : null}
                    </div>
                  </div>
                  <ChevronRightIcon
                    size={13}
                    className="mt-0.5 shrink-0 text-[var(--color-text-tertiary)] opacity-45 transition-all group-hover:translate-x-0.5 group-hover:opacity-90"
                  />
                </button>
              </li>
            );
          })}
        </ul>
      </SmoothDisclosure>
    </section>
  );
}
