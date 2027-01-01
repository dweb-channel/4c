import { useMemo } from "react";
import type React from "react";
import { Eye, EyeOff, Power, PowerOff, Shield, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";

import { cn } from "../../lib/utils";
import type { CapabilityOverviewItem, CapabilityStateResult } from "../../types";
import { LcdIcon } from "../Icons";
import { MiniBadge, TooltipIconButton } from "./CapabilityBadges";
import { RecommendationDotIcon } from "./CapabilityRecommendedView";
import {
  isReleaseRecommendation,
  recommendationCanEnableForGroup,
  recommendationDot,
} from "./recommendationModel";
import {
  capabilityCenterDisplayName,
  capabilityCenterIsBlocked,
  capabilityCenterNeedsSetup,
  capabilityCenterRemovalAction,
  capabilityCenterType,
  capabilityCenterTypeLabel,
  CAPABILITY_CENTER_PAGE_SIZE_OPTIONS,
} from "./capabilityCenterModel";
import {
  canManageSlashCommandVisibility,
  isCapabilityHiddenFromSlashCommands,
} from "../modals/settings/capabilityManagementModel";

export function CapabilityTable(props: {
  items: CapabilityOverviewItem[];
  selectedId: string;
  state: CapabilityStateResult | null;
  hiddenIds: string[];
  busyKey: string;
  loading: boolean;
  onSelect: (capabilityId: string) => void;
  onToggleSlash: (row: CapabilityOverviewItem) => void;
  onRemove: (
    row: CapabilityOverviewItem,
    action: ReturnType<typeof capabilityCenterRemovalAction>,
  ) => void;
  onToggleBlock: (row: CapabilityOverviewItem) => void;
  onToggleEnable: (row: CapabilityOverviewItem) => void;
}) {
  const { t } = useTranslation("settings");
  const enabledIds = useMemo(
    () =>
      new Set([
        ...(props.state?.enabled_capabilities || []),
        ...(props.state?.enabled || []).map((item) => item.capability_id),
      ]),
    [props.state],
  );

  if (props.loading && props.items.length === 0) {
    return (
      <div className="p-6 text-sm text-[var(--color-text-muted)]">
        {t("capabilityCenter.loading")}
      </div>
    );
  }

  return (
    <div className="h-full min-h-0 overflow-auto scrollbar-subtle">
      <div className="hidden md:block">
        <div className="sticky top-0 z-[1] grid min-w-[812px] grid-cols-[minmax(176px,1.8fr)_88px_150px_130px_170px] gap-3 border-b border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-4 py-2 text-[11px] font-semibold uppercase tracking-[0.06em] text-[var(--color-text-muted)] lg:px-6">
          <div>{t("capabilityCenter.table.capability")}</div>
          <div>{t("capabilityCenter.table.type")}</div>
          <div>{t("capabilityCenter.table.state")}</div>
          <div>{t("capabilityCenter.table.source")}</div>
          <div>{t("capabilityCenter.table.actions")}</div>
        </div>
        <div className="min-w-[812px] divide-y divide-[var(--glass-border-subtle)]">
          {props.items.map((row) => {
            const capId = String(row.capability_id || "").trim();
            const selected = capId === props.selectedId;
            const type = capabilityCenterType(row);
            const enabled = enabledIds.has(capId);
            const hidden = isCapabilityHiddenFromSlashCommands(capId, props.hiddenIds);
            const canShowSlashToggle = enabled && canManageSlashCommandVisibility(row);
            const blocked = capabilityCenterIsBlocked(row);
            const needsSetup = capabilityCenterNeedsSetup(row);
            const recommended = isReleaseRecommendation(row);
            const removalAction = capabilityCenterRemovalAction(row, { enabled });
            return (
              <div
                key={capId}
                data-capability-row-id={capId}
                role="button"
                tabIndex={0}
                className={`grid w-full grid-cols-[minmax(176px,1.8fr)_88px_150px_130px_170px] items-center gap-3 px-4 py-2.5 text-left text-sm lg:px-6 ${
                  selected ? "bg-[var(--glass-bg-active)]" : "hover:bg-[var(--glass-bg-hover)]"
                }`}
                aria-current={selected ? "true" : undefined}
                onClick={() => props.onSelect(capId)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" || event.key === " ") {
                    event.preventDefault();
                    props.onSelect(capId);
                  }
                }}
              >
                <div className="min-w-0">
                  <div className="truncate font-medium">{capabilityCenterDisplayName(row)}</div>
                  <div className="truncate text-xs text-[var(--color-text-muted)]">{capId}</div>
                </div>
                <div>
                  <MiniBadge>{capabilityCenterTypeLabel(type)}</MiniBadge>
                </div>
                <div className="flex flex-wrap items-center gap-1">
                  <UpdateMark row={row} />
                  {enabled && !recommended ? (
                    <MiniBadge kind="good">{t("capabilityCenter.status.enabled")}</MiniBadge>
                  ) : null}
                  {row.legacy_search_unverified ? (
                    <MiniBadge
                      kind="warn"
                      title={t("capabilityCenter.status.legacySearchUnverifiedHint")}
                    >
                      {t("capabilityCenter.status.legacySearchUnverified")}
                    </MiniBadge>
                  ) : null}
                  {recommended ? (
                    // The recommended table's own summary of the members, so no list says "Ready"
                    // for something no member can use.
                    <RecommendationDotIcon dot={recommendationDot(row)} />
                  ) : blocked ? (
                    <MiniBadge kind="danger">{t("capabilityCenter.status.blocked")}</MiniBadge>
                  ) : needsSetup ? (
                    <MiniBadge kind="warn">{t("capabilityCenter.status.setup")}</MiniBadge>
                  ) : !row.legacy_search_unverified ? (
                    <MiniBadge>{t("capabilityCenter.status.ready")}</MiniBadge>
                  ) : null}
                </div>
                <div className="truncate text-xs text-[var(--color-text-secondary)]">
                  {recommended ? <RecommendedMark /> : row.source_id || "-"}
                </div>
                <CapabilityRowActions
                  row={row}
                  enabled={enabled}
                  hidden={hidden}
                  blocked={blocked}
                  canEnable={!recommended || recommendationCanEnableForGroup(row)}
                  canShowSlashToggle={canShowSlashToggle}
                  removalAction={removalAction}
                  busyKey={props.busyKey}
                  onToggleEnable={props.onToggleEnable}
                  onToggleSlash={props.onToggleSlash}
                  onToggleBlock={props.onToggleBlock}
                  onRemove={props.onRemove}
                />
              </div>
            );
          })}
          {props.items.length === 0 ? (
            <div className="px-6 py-10 text-sm text-[var(--color-text-muted)]">
              {t("capabilityCenter.noCapabilities")}
            </div>
          ) : null}
        </div>
      </div>
      <div className="grid gap-2 p-2 md:hidden">
        {props.items.map((row) => {
          const capId = String(row.capability_id || "").trim();
          const selected = capId === props.selectedId;
          const type = capabilityCenterType(row);
          const enabled = enabledIds.has(capId);
          const hidden = isCapabilityHiddenFromSlashCommands(capId, props.hiddenIds);
          const canShowSlashToggle = enabled && canManageSlashCommandVisibility(row);
          const blocked = capabilityCenterIsBlocked(row);
          const needsSetup = capabilityCenterNeedsSetup(row);
          const recommended = isReleaseRecommendation(row);
          const removalAction = capabilityCenterRemovalAction(row, { enabled });
          return (
            <div
              key={capId}
              data-capability-row-id={capId}
              role="button"
              tabIndex={0}
              className={`rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] p-3 text-left text-sm ${
                selected ? "ring-1" : ""
              }`}
              aria-current={selected ? "true" : undefined}
              onClick={() => props.onSelect(capId)}
              onKeyDown={(event) => {
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  props.onSelect(capId);
                }
              }}
            >
              <div className="flex min-w-0 items-start justify-between gap-3">
                <div className="min-w-0 flex-1">
                  <div className="break-words font-medium [overflow-wrap:anywhere]">
                    {capabilityCenterDisplayName(row)}
                  </div>
                  <div className="mt-0.5 break-words text-xs text-[var(--color-text-muted)] [overflow-wrap:anywhere]">
                    {capId}
                  </div>
                </div>
                <div className="flex shrink-0 flex-wrap justify-end gap-1">
                  {recommended ? <RecommendedMark /> : null}
                  <MiniBadge>{capabilityCenterTypeLabel(type)}</MiniBadge>
                </div>
              </div>
              <div className="mt-2 flex flex-wrap items-center gap-1.5">
                <UpdateMark row={row} />
                {enabled && !recommended ? (
                  <MiniBadge kind="good">{t("capabilityCenter.status.enabled")}</MiniBadge>
                ) : null}
                {row.legacy_search_unverified ? (
                  <MiniBadge
                    kind="warn"
                    title={t("capabilityCenter.status.legacySearchUnverifiedHint")}
                  >
                    {t("capabilityCenter.status.legacySearchUnverified")}
                  </MiniBadge>
                ) : null}
                {recommended ? (
                  <RecommendationDotIcon dot={recommendationDot(row)} />
                ) : blocked ? (
                  <MiniBadge kind="danger">{t("capabilityCenter.status.blocked")}</MiniBadge>
                ) : needsSetup ? (
                  <MiniBadge kind="warn">{t("capabilityCenter.status.setup")}</MiniBadge>
                ) : !row.legacy_search_unverified ? (
                  <MiniBadge>{t("capabilityCenter.status.ready")}</MiniBadge>
                ) : null}
                {row.source_id && !recommended ? <MiniBadge>{row.source_id}</MiniBadge> : null}
              </div>
              {row.legacy_search_unverified && selected ? (
                <p className="mt-2 text-xs text-[var(--color-text-secondary)]">
                  {t("capabilityCenter.status.legacySearchUnverifiedHint")}
                </p>
              ) : null}
              <CapabilityRowActions
                row={row}
                enabled={enabled}
                hidden={hidden}
                blocked={blocked}
                canEnable={!recommended || recommendationCanEnableForGroup(row)}
                canShowSlashToggle={canShowSlashToggle}
                removalAction={removalAction}
                busyKey={props.busyKey}
                onToggleEnable={props.onToggleEnable}
                onToggleSlash={props.onToggleSlash}
                onToggleBlock={props.onToggleBlock}
                onRemove={props.onRemove}
                compact
              />
            </div>
          );
        })}
        {props.items.length === 0 ? (
          <div className="px-6 py-10 text-sm text-[var(--color-text-muted)]">
            {t("capabilityCenter.noCapabilities")}
          </div>
        ) : null}
      </div>
    </div>
  );
}

/** Where a release recommendation comes from, said instead of its catalog id. */
function RecommendedMark() {
  const { t } = useTranslation("settings");
  return (
    <MiniBadge title={t("capabilityCenter.recommended.badgeHint")}>
      {t("capabilityCenter.recommended.badge")}
    </MiniBadge>
  );
}

/** A recipe that changed since it was installed. */
function UpdateMark({ row }: { row: CapabilityOverviewItem }) {
  const { t } = useTranslation("settings");
  return row.update?.available && row.update.reason === "recipe_changed" ? (
    <MiniBadge kind="warn">{t("capabilityCenter.update.badge")}</MiniBadge>
  ) : null;
}

function CapabilityRowActions(props: {
  row: CapabilityOverviewItem;
  enabled: boolean;
  hidden: boolean;
  blocked: boolean;
  /** False hides enabling when no member of the Group could use it; disabling stays. */
  canEnable?: boolean;
  canShowSlashToggle: boolean;
  removalAction: ReturnType<typeof capabilityCenterRemovalAction>;
  busyKey: string;
  compact?: boolean;
  onToggleSlash: (row: CapabilityOverviewItem) => void;
  onRemove: (
    row: CapabilityOverviewItem,
    action: ReturnType<typeof capabilityCenterRemovalAction>,
  ) => void;
  onToggleBlock: (row: CapabilityOverviewItem) => void;
  onToggleEnable: (row: CapabilityOverviewItem) => void;
}) {
  const { t } = useTranslation("settings");
  const capId = String(props.row.capability_id || "").trim();
  return (
    <div className={cn("flex gap-1.5", props.compact ? "mt-3 justify-start" : "justify-end")}>
      {props.enabled || props.canEnable !== false ? (
        <EnableCapabilityButton
          enabled={props.enabled}
          busy={props.busyKey === `enable:${capId}`}
          compact={props.compact}
          onClick={(event) => {
            event.stopPropagation();
            props.onToggleEnable(props.row);
          }}
        />
      ) : null}
      {props.canShowSlashToggle ? (
        <IconToggle
          hidden={props.hidden}
          busy={props.busyKey === `slash:${capId}`}
          compact={props.compact}
          onClick={(event) => {
            event.stopPropagation();
            props.onToggleSlash(props.row);
          }}
        />
      ) : null}
      <BlockCapabilityButton
        blocked={props.blocked}
        busy={props.busyKey === `block:${capId}`}
        compact={props.compact}
        onClick={(event) => {
          event.stopPropagation();
          props.onToggleBlock(props.row);
        }}
      />
      {props.removalAction !== "none" ? (
        <RemoveCapabilityButton
          action={props.removalAction}
          busy={props.busyKey === `remove:${capId}`}
          compact={props.compact}
          onClick={(event) => {
            event.stopPropagation();
            props.onRemove(props.row, props.removalAction);
          }}
        />
      ) : null}
      {!props.canShowSlashToggle && props.removalAction === "none" ? (
        <span className="self-center text-xs text-[var(--color-text-muted)]">
          {t("capabilityCenter.emptyDash")}
        </span>
      ) : null}
    </div>
  );
}

export function CapabilityPaginationBar(props: {
  loading: boolean;
  pageIndex: number;
  pageSize: number;
  totalPages: number;
  totalCount: number;
  rangeFrom: number;
  rangeTo: number;
  hasMore: boolean;
  onPageIndexChange: (pageIndex: number) => void;
  onPageSizeChange: (pageSize: number) => void;
}) {
  const { t } = useTranslation("settings");
  const canPrev = props.pageIndex > 0 && !props.loading;
  const canNext = props.pageIndex + 1 < props.totalPages && !props.loading;
  return (
    <div className="grid min-h-[48px] gap-2 border-t border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 py-2 text-xs text-[var(--color-text-secondary)] sm:flex sm:flex-wrap sm:items-center sm:justify-between lg:px-6">
      <div className="flex min-w-0 items-center gap-2">
        <span className="truncate">
          {props.totalCount > 0
            ? t("capabilityCenter.pagination.showing", {
                from: props.rangeFrom,
                to: props.rangeTo,
                total: props.totalCount,
              })
            : t("capabilityCenter.pagination.noResults")}
        </span>
        {props.hasMore ? (
          <MiniBadge>{t("capabilityCenter.pagination.moreAvailable")}</MiniBadge>
        ) : null}
      </div>
      <div className="grid gap-2 sm:flex sm:items-center">
        <label className="hidden items-center gap-2 sm:flex">
          <span>{t("capabilityCenter.pagination.rows")}</span>
          <select
            className="h-9 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-2 text-xs text-[var(--color-text-primary)] sm:h-8"
            data-lcd-field
            value={props.pageSize}
            disabled={props.loading}
            onChange={(event) => props.onPageSizeChange(Number(event.target.value))}
          >
            {CAPABILITY_CENTER_PAGE_SIZE_OPTIONS.map((size) => (
              <option key={size} value={size}>
                {size}
              </option>
            ))}
          </select>
        </label>
        <div className="grid grid-cols-[minmax(0,1fr)_64px_minmax(0,1fr)] items-center gap-2 sm:flex">
          <button
            type="button"
            className="inline-flex min-h-[36px] items-center justify-center rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 text-xs hover:bg-[var(--glass-bg-hover)] disabled:cursor-not-allowed disabled:opacity-50 pointer-fine:min-h-8 pointer-fine:text-[13px] sm:h-8 sm:min-h-0"
            disabled={!canPrev}
            onClick={() => props.onPageIndexChange(Math.max(0, props.pageIndex - 1))}
            data-lcd-key
          >
            {t("capabilityCenter.pagination.prev")}
          </button>
          <span className="text-center tabular-nums sm:min-w-[72px]">
            {props.pageIndex + 1} / {props.totalPages}
          </span>
          <button
            type="button"
            className="inline-flex min-h-[36px] items-center justify-center rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] px-3 text-xs hover:bg-[var(--glass-bg-hover)] disabled:cursor-not-allowed disabled:opacity-50 pointer-fine:min-h-8 pointer-fine:text-[13px] sm:h-8 sm:min-h-0"
            disabled={!canNext}
            onClick={() =>
              props.onPageIndexChange(Math.min(props.totalPages - 1, props.pageIndex + 1))
            }
            data-lcd-key
          >
            {t("capabilityCenter.pagination.next")}
          </button>
        </div>
      </div>
    </div>
  );
}

export function EnableCapabilityButton({
  enabled,
  busy,
  compact,
  onClick,
}: {
  enabled: boolean;
  busy: boolean;
  compact?: boolean;
  onClick: (event: React.MouseEvent<HTMLButtonElement>) => void;
}) {
  const { t } = useTranslation("settings");
  const Icon = enabled ? PowerOff : Power;
  const label = enabled
    ? t("capabilityCenter.enable.disable")
    : t("capabilityCenter.enable.enable");
  const tooltip = enabled
    ? t("capabilityCenter.enable.disableTitle")
    : t("capabilityCenter.enable.enableTitle");
  return (
    <TooltipIconButton label={tooltip}>
      {(referenceProps, setReference) => (
        <span ref={setReference} {...referenceProps}>
          <button
            type="button"
            className={cn(
              "inline-flex items-center justify-center rounded-md border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] text-[var(--color-text-primary)] hover:bg-[var(--glass-bg-hover)] disabled:opacity-60",
              compact ? "h-10 w-10" : "h-8 w-8",
              busy ? "cursor-not-allowed opacity-60" : "",
            )}
            disabled={busy}
            aria-label={label}
            onClick={onClick}
            data-lcd-key
          >
            <LcdIcon
              icon={Icon}
              glyph={enabled ? "power-off" : "power"}
              size={14}
              aria-hidden="true"
            />
          </button>
        </span>
      )}
    </TooltipIconButton>
  );
}

function IconToggle({
  hidden,
  busy,
  compact,
  onClick,
}: {
  hidden: boolean;
  busy: boolean;
  compact?: boolean;
  onClick: (event: React.MouseEvent<HTMLButtonElement>) => void;
}) {
  const { t } = useTranslation("settings");
  const Icon = hidden ? EyeOff : Eye;
  const label = hidden ? t("capabilityCenter.slashHidden") : t("capabilityCenter.slashVisible");
  const tooltip = hidden
    ? t("capabilityCenter.showInSlashCommands")
    : t("capabilityCenter.hideFromSlashCommands");
  return (
    <TooltipIconButton label={tooltip}>
      {(referenceProps, setReference) => (
        <span ref={setReference} {...referenceProps}>
          <button
            type="button"
            className={`inline-flex items-center justify-center rounded-lg border text-xs ${compact ? "h-10 w-10" : "h-8 w-8"} ${
              hidden
                ? "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
                : "border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-bg-hover)]"
            } ${busy ? "cursor-not-allowed opacity-60" : ""}`}
            disabled={busy}
            aria-label={label}
            onClick={onClick}
            data-lcd-key
            data-status-tone={hidden ? "neutral" : undefined}
          >
            <LcdIcon icon={Icon} glyph={hidden ? "eye-off" : "eye"} size={14} aria-hidden="true" />
          </button>
        </span>
      )}
    </TooltipIconButton>
  );
}

export function BlockCapabilityButton({
  blocked,
  busy,
  compact,
  onClick,
}: {
  blocked: boolean;
  busy: boolean;
  compact?: boolean;
  onClick: (event: React.MouseEvent<HTMLButtonElement>) => void;
}) {
  const { t } = useTranslation("settings");
  const label = blocked ? t("capabilityCenter.block.unblock") : t("capabilityCenter.block.block");
  const tooltip = blocked
    ? t("capabilityCenter.block.unblockTitle")
    : t("capabilityCenter.block.blockTitle");
  return (
    <TooltipIconButton label={tooltip}>
      {(referenceProps, setReference) => (
        <span ref={setReference} {...referenceProps}>
          <button
            type="button"
            className={`inline-flex items-center justify-center rounded-lg border text-xs ${compact ? "h-10 w-10" : "h-8 w-8"} ${
              blocked
                ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                : "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
            } ${busy ? "cursor-not-allowed opacity-60" : ""}`}
            disabled={busy}
            aria-label={label}
            onClick={onClick}
            data-status-tone={blocked ? "ok" : "warning"}
          >
            <LcdIcon icon={Shield} glyph="shield" size={15} aria-hidden="true" />
          </button>
        </span>
      )}
    </TooltipIconButton>
  );
}

export function RemoveCapabilityButton({
  action,
  busy,
  compact,
  onClick,
}: {
  action: Exclude<ReturnType<typeof capabilityCenterRemovalAction>, "none">;
  busy: boolean;
  compact?: boolean;
  onClick: (event: React.MouseEvent<HTMLButtonElement>) => void;
}) {
  const { t } = useTranslation("settings");
  const label = busy
    ? t("capabilityCenter.remove.busy")
    : t(`capabilityCenter.remove.label.${action}`);
  const tooltip = t(`capabilityCenter.remove.title.${action}`);
  return (
    <TooltipIconButton label={tooltip}>
      {(referenceProps, setReference) => (
        <span ref={setReference} {...referenceProps}>
          <button
            type="button"
            className={`inline-flex items-center justify-center rounded-lg border border-rose-500/25 bg-rose-500/10 text-xs text-rose-700 hover:bg-rose-500/15 disabled:cursor-not-allowed disabled:opacity-60 dark:text-rose-300 ${compact ? "h-10 w-10" : "h-8 w-8"} ${busy ? "cursor-not-allowed opacity-60" : ""}`}
            disabled={busy}
            aria-label={label}
            onClick={onClick}
            data-status-tone="error"
          >
            <LcdIcon icon={Trash2} glyph="trash" size={14} aria-hidden="true" />
          </button>
        </span>
      )}
    </TooltipIconButton>
  );
}
