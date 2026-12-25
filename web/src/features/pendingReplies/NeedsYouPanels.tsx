import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronRightIcon } from "../../components/Icons";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import type { NeedsYouItem } from "../../services/api/companion";
import { fetchHeadlessControlState, sendHeadlessControl } from "../../services/api/headlessControl";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta } from "../../types";
import { formatTime } from "../../utils/time";

function payloadString(payload: Record<string, unknown>, key: string): string {
  const value = payload[key];
  return typeof value === "string" ? value.trim() : "";
}

function payloadNumber(payload: Record<string, unknown>, key: string): number | null {
  const value = payload[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function approvalItemKey(item: NeedsYouItem): string {
  const requestId = payloadString(item.action_payload, "request_id");
  return `${item.group_id}:${item.actor_id}:${requestId || item.since}`;
}

function buildApprovalIdempotencyKey(item: NeedsYouItem, allow: boolean): string {
  const requestId = payloadString(item.action_payload, "request_id") || item.since;
  return `needs-you:${item.group_id}:${item.actor_id}:${requestId}:${allow ? "allow" : "deny"}`;
}

function groupTitleFor(
  groupId: string,
  groupById: ReadonlyMap<string, GroupMeta>,
  groupLabelById: Record<string, string>,
): string {
  const meta = groupById.get(groupId);
  return String(meta?.title || groupLabelById[groupId] || groupId).trim();
}

export function NeedsYouUrgentSections({
  approvals,
  errors,
  groupById,
  groupLabelById,
  onOpenGroup,
  onOpenActor,
  onRefresh,
}: {
  approvals: readonly NeedsYouItem[];
  errors: readonly NeedsYouItem[];
  groupById: ReadonlyMap<string, GroupMeta>;
  groupLabelById: Record<string, string>;
  onOpenGroup: (groupId: string) => void;
  onOpenActor?: (groupId: string, actorId: string) => void;
  onRefresh?: () => void;
}) {
  const { t, i18n } = useTranslation(["layout", "common"]);
  const [busyByKey, setBusyByKey] = useState<Record<string, "allow" | "deny">>({});
  const [resolvedKeys, setResolvedKeys] = useState<Record<string, boolean>>({});
  const [errorByKey, setErrorByKey] = useState<Record<string, string>>({});

  const visibleApprovals = useMemo(
    () => approvals.filter((item) => !resolvedKeys[approvalItemKey(item)]),
    [approvals, resolvedKeys],
  );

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

  const handleApproval = useCallback(
    async (item: NeedsYouItem, allow: boolean) => {
      const key = approvalItemKey(item);
      const requestId = payloadString(item.action_payload, "request_id");
      if (!requestId) {
        openMember(item.group_id, item.actor_id);
        return;
      }
      setBusyByKey((prev) => ({ ...prev, [key]: allow ? "allow" : "deny" }));
      setErrorByKey((prev) => {
        if (!(key in prev)) return prev;
        const next = { ...prev };
        delete next[key];
        return next;
      });

      try {
        let generation = payloadString(item.action_payload, "generation");
        if (!generation) {
          const stateResp = await fetchHeadlessControlState(item.group_id, item.actor_id);
          if (stateResp.ok) {
            generation = String(stateResp.result.state?.generation || "").trim();
          }
        }
        if (!generation) {
          setErrorByKey((prev) => ({ ...prev, [key]: t("needsYou.approvalStale") }));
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
          setErrorByKey((prev) => ({
            ...prev,
            [key]: resp.error.message || t("needsYou.approvalFailed"),
          }));
          return;
        }
        setResolvedKeys((prev) => ({ ...prev, [key]: true }));
        const groupTitle = groupTitleFor(item.group_id, groupById, groupLabelById);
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
        setErrorByKey((prev) => ({ ...prev, [key]: t("needsYou.approvalFailed") }));
      } finally {
        setBusyByKey((prev) => {
          const next = { ...prev };
          delete next[key];
          return next;
        });
      }
    },
    [groupById, groupLabelById, onRefresh, openMember, t],
  );

  if (visibleApprovals.length === 0 && errors.length === 0) return null;

  return (
    <div className="flex flex-col gap-5">
      {visibleApprovals.length > 0 ? (
        <section aria-labelledby="needs-you-approvals-heading" data-needs-you-section="approvals">
          <div className="mb-2 flex items-center justify-between gap-2">
            <h2
              id="needs-you-approvals-heading"
              className="flex items-center gap-2 text-xs font-semibold uppercase tracking-[0.04em] text-[var(--color-text-secondary)]"
            >
              <span
                aria-hidden="true"
                className="h-1.5 w-1.5 rounded-full bg-[var(--color-accent-primary)]"
              />
              <span>{t("needsYou.approvalsHeading")}</span>
              <span className="font-mono text-[11px] font-medium text-[var(--color-text-tertiary)]">
                {visibleApprovals.length}
              </span>
            </h2>
          </div>
          <ul className="divide-y divide-[var(--glass-border-subtle)] border-y border-[var(--glass-border-subtle)]">
            {visibleApprovals.map((item) => {
              const key = approvalItemKey(item);
              const busy = busyByKey[key];
              const rowError = errorByKey[key];
              const groupTitle = groupTitleFor(item.group_id, groupById, groupLabelById);
              const timeText = formatTime(item.since, i18n.language);
              return (
                <li
                  key={key}
                  data-needs-you-approval={key}
                  className="flex flex-col gap-2 py-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
                      <button
                        type="button"
                        onClick={() => onOpenGroup(item.group_id)}
                        className="max-w-[160px] truncate font-medium text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)] hover:underline"
                      >
                        {groupTitle}
                      </button>
                      <span aria-hidden="true">·</span>
                      <button
                        type="button"
                        onClick={() => openMember(item.group_id, item.actor_id)}
                        className="max-w-[140px] truncate font-medium text-[var(--color-text-primary)] hover:underline"
                      >
                        {item.actor_id}
                      </button>
                      {timeText ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="shrink-0 tabular-nums">{timeText}</span>
                        </>
                      ) : null}
                    </div>
                    <button
                      type="button"
                      onClick={() => openMember(item.group_id, item.actor_id)}
                      className="mt-1 block w-full text-left text-sm leading-snug text-[var(--color-text-primary)] hover:underline break-words"
                    >
                      {item.summary || t("needsYou.approvalDefaultSummary")}
                    </button>
                    {rowError ? (
                      <p role="alert" className="mt-1 text-xs text-rose-600 dark:text-rose-400">
                        {rowError}
                      </p>
                    ) : null}
                  </div>
                  <div className="flex shrink-0 items-center gap-2 self-end sm:self-center">
                    <button
                      type="button"
                      disabled={Boolean(busy)}
                      onClick={() => void handleApproval(item, false)}
                      className="min-h-8 rounded-lg border border-[var(--glass-border-subtle)] bg-transparent px-3 py-1 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] disabled:opacity-50"
                    >
                      {busy === "deny" ? t("needsYou.submitting") : t("needsYou.deny")}
                    </button>
                    <button
                      type="button"
                      disabled={Boolean(busy)}
                      onClick={() => void handleApproval(item, true)}
                      className="min-h-8 rounded-lg bg-[var(--color-accent-primary)] px-3 py-1 text-xs font-medium text-[var(--color-bg-primary)] transition-opacity hover:opacity-90 disabled:opacity-50"
                    >
                      {busy === "allow" ? t("needsYou.submitting") : t("needsYou.allow")}
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      {errors.length > 0 ? (
        <section aria-labelledby="needs-you-errors-heading" data-needs-you-section="errors">
          <div className="mb-2 flex items-center justify-between gap-2">
            <h2
              id="needs-you-errors-heading"
              className="flex items-center gap-2 text-xs font-semibold uppercase tracking-[0.04em] text-[var(--color-text-secondary)]"
            >
              <span
                aria-hidden="true"
                className="h-1.5 w-1.5 rounded-full bg-rose-500 dark:bg-rose-400"
              />
              <span>{t("needsYou.errorsHeading")}</span>
              <span className="font-mono text-[11px] font-medium text-[var(--color-text-tertiary)]">
                {errors.length}
              </span>
            </h2>
          </div>
          <ul className="divide-y divide-[var(--glass-border-subtle)] border-y border-[var(--glass-border-subtle)]">
            {errors.map((item) => {
              const key = `${item.group_id}:${item.actor_id}:${item.since}`;
              const groupTitle = groupTitleFor(item.group_id, groupById, groupLabelById);
              const timeText = formatTime(item.since, i18n.language);
              return (
                <li key={key} data-needs-you-error={key}>
                  <button
                    type="button"
                    onClick={() => openMember(item.group_id, item.actor_id)}
                    className="group flex w-full items-start justify-between gap-3 py-2.5 text-left transition-colors hover:bg-[var(--glass-tab-bg-hover)]/40 -mx-2 px-2 rounded-lg"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
                        <span className="max-w-[160px] truncate font-medium text-[var(--color-text-secondary)]">
                          {groupTitle}
                        </span>
                        <span aria-hidden="true">·</span>
                        <span className="max-w-[140px] truncate font-medium text-rose-600 dark:text-rose-400">
                          {item.actor_id}
                        </span>
                        {timeText ? (
                          <>
                            <span aria-hidden="true">·</span>
                            <span className="shrink-0 tabular-nums">{timeText}</span>
                          </>
                        ) : null}
                      </div>
                      <p className="mt-0.5 text-sm leading-snug text-[var(--color-text-primary)] break-words">
                        {item.summary || t("needsYou.errorDefaultSummary")}
                      </p>
                    </div>
                    <ChevronRightIcon
                      size={14}
                      className="mt-1 shrink-0 text-[var(--color-text-tertiary)] opacity-60 transition-transform group-hover:translate-x-0.5 group-hover:opacity-100"
                    />
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}
    </div>
  );
}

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
      className="border-t border-[var(--glass-border-subtle)] pt-3"
    >
      <button
        id="needs-you-done-heading"
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="flex min-h-9 w-full items-center justify-between gap-2 rounded-lg px-1 py-1 text-left text-xs font-medium text-[var(--color-text-tertiary)] transition-colors hover:text-[var(--color-text-secondary)]"
      >
        <span className="flex items-center gap-1.5">
          <ChevronRightIcon
            size={14}
            className={`transition-transform duration-150 ${expanded ? "rotate-90" : ""}`}
          />
          <span>{t("needsYou.doneUnreadHeading", { count: items.length })}</span>
        </span>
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
                  className="group flex w-full items-start justify-between gap-3 rounded-lg px-2 py-2 text-left transition-colors hover:bg-[var(--glass-tab-bg-hover)]/40"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-[var(--color-text-tertiary)]">
                      <span className="max-w-[160px] truncate font-medium text-[var(--color-text-secondary)]">
                        {groupTitle}
                      </span>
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
                    <p className="mt-0.5 truncate text-xs text-[var(--color-text-secondary)]">
                      {item.summary}
                    </p>
                  </div>
                  <ChevronRightIcon
                    size={13}
                    className="mt-1 shrink-0 text-[var(--color-text-tertiary)] opacity-50 transition-transform group-hover:translate-x-0.5 group-hover:opacity-90"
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
