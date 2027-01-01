import type React from "react";
import { useTranslation } from "react-i18next";

import { cn } from "../../lib/utils";
import { formatFullTime, formatMessageTimestamp } from "../../utils/time";
import type {
  CapabilityDomain,
  CapabilityMemberProjection,
  CapabilityOverviewItem,
  CapabilityStateResult,
} from "../../types";
import {
  canManageSlashCommandVisibility,
  isCapabilityHiddenFromSlashCommands,
} from "../modals/settings/capabilityManagementModel";
import { Button } from "../ui/button";
import { MiniBadge } from "./CapabilityBadges";
import { CapabilityControlsPanel } from "./CapabilityControlsPanel";
import {
  RecommendationDotIcon,
  RecommendationVerificationLabel,
} from "./CapabilityRecommendedView";
import {
  RECOMMENDATION_REASON_CODES,
  isReleaseRecommendation,
  recommendationAuthKey,
  recommendationBinding,
  recommendationCanEnableForGroup,
  recommendationDate,
  recommendationMemberDot,
  recommendationRunsOnKey,
  recommendationSourceLabel,
  recommendationVerification,
} from "./recommendationModel";
import {
  capabilityCenterDescription,
  capabilityCenterDisplayName,
  capabilityCenterIsBlocked,
  capabilityCenterNeedsSetup,
  capabilityCenterRemovalAction,
  capabilityCenterType,
  capabilityCenterTypeLabel,
} from "./capabilityCenterModel";
import type { UpdateOutcome } from "./CapabilityCenterWorkspace";

/** What a finished update did, and why an update cannot be offered here. */
const UPDATE_OUTCOMES: ReadonlySet<string> = new Set(["configured", "ready", "unchanged"]);
const UPDATE_UNAVAILABLE: ReadonlySet<string> = new Set([
  "delivery_form_not_supported",
  "credential_route_not_supported",
]);

export function CapabilityDetails(props: {
  item: CapabilityOverviewItem | null;
  state: CapabilityStateResult | null;
  hiddenIds: string[];
  groupId: string;
  domains: CapabilityDomain[];
  busyKey: string;
  /** "page" fills a narrow screen in place of the list; the default is the side panel. */
  layout?: "aside" | "page";
  onToggleSlash: (row: CapabilityOverviewItem) => void;
  onToggleBlock: (row: CapabilityOverviewItem) => void;
  onToggleEnable: (row: CapabilityOverviewItem) => void;
  onRemove: (
    row: CapabilityOverviewItem,
    action: Exclude<ReturnType<typeof capabilityCenterRemovalAction>, "none">,
  ) => void;
  onUpdate: (row: CapabilityOverviewItem) => void;
  updateOutcome: UpdateOutcome | null;
}) {
  const { t } = useTranslation("settings");
  // In place of the list on a narrow screen it is the page's main content, not a side panel.
  const Frame = props.layout === "page" ? "section" : "aside";
  const frame =
    props.layout === "page"
      ? "min-w-0 p-3 sm:p-4"
      : "hidden min-h-0 min-w-0 overflow-x-hidden overflow-y-auto bg-[var(--glass-panel-bg)] p-5 lg:block";
  if (!props.item) {
    return (
      <Frame className={cn(frame, "text-sm text-[var(--color-text-muted)]")}>
        {t("capabilityCenter.details.selectCapability")}
      </Frame>
    );
  }
  const row = props.item;
  const capId = String(row.capability_id || "").trim();
  const type = capabilityCenterType(row);
  const recommended = isReleaseRecommendation(row);
  const enabledIds = new Set([
    ...(props.state?.enabled_capabilities || []),
    ...(props.state?.enabled || []).map((item) => item.capability_id),
  ]);
  const enabled = enabledIds.has(capId);
  const hidden = isCapabilityHiddenFromSlashCommands(capId, props.hiddenIds);
  const canShowSlashToggle = enabled && canManageSlashCommandVisibility(row);
  const blocked = capabilityCenterIsBlocked(row);
  const needsSetup = capabilityCenterNeedsSetup(row);
  const preview = row.readiness_preview;
  const removalAction = capabilityCenterRemovalAction(row, { enabled });
  const binding = recommendationBinding(row);

  return (
    <Frame className={frame}>
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="text-xs uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
            {recommended
              ? t("capabilityCenter.recommended.kicker", { type: capabilityCenterTypeLabel(type) })
              : capabilityCenterTypeLabel(type)}
          </div>
          <h3 className="mt-1 break-words text-lg font-semibold [overflow-wrap:anywhere]">
            {capabilityCenterDisplayName(row)}
          </h3>
          <p className="mt-1 break-all text-xs text-[var(--color-text-muted)]">{capId}</p>
        </div>
        <div className="flex shrink-0 flex-wrap justify-end gap-1">
          {recommended ? (
            blocked ? (
              <MiniBadge kind="danger">{t("capabilityCenter.status.blocked")}</MiniBadge>
            ) : binding !== "none" ? (
              // Nothing enabled needs no word: the enable control below already says so.
              <MiniBadge kind={binding === "group" ? "good" : "neutral"}>
                {t(`capabilityCenter.recommended.binding.${binding}`)}
              </MiniBadge>
            ) : null
          ) : blocked ? (
            <MiniBadge kind="danger">{t("capabilityCenter.status.blocked")}</MiniBadge>
          ) : needsSetup ? (
            <MiniBadge kind="warn">{t("capabilityCenter.status.needsSetup")}</MiniBadge>
          ) : enabled ? (
            <MiniBadge kind="good">{t("capabilityCenter.status.enabled")}</MiniBadge>
          ) : !row.legacy_search_unverified ? (
            <MiniBadge>{t("capabilityCenter.status.ready")}</MiniBadge>
          ) : null}
          {row.legacy_search_unverified ? (
            <MiniBadge kind="warn" title={t("capabilityCenter.status.legacySearchUnverifiedHint")}>
              {t("capabilityCenter.status.legacySearchUnverified")}
            </MiniBadge>
          ) : null}
        </div>
      </div>

      <CapabilityControlsPanel
        row={row}
        enabled={enabled}
        hidden={hidden}
        blocked={blocked}
        canEnable={!recommended || recommendationCanEnableForGroup(row)}
        blockScope={row.blocked_group && !row.blocked_global ? "group" : "global"}
        canShowSlashToggle={canShowSlashToggle}
        removalAction={removalAction}
        busyKey={props.busyKey}
        groupId={props.groupId}
        onToggleEnable={props.onToggleEnable}
        onToggleSlash={props.onToggleSlash}
        onToggleBlock={props.onToggleBlock}
        onRemove={props.onRemove}
      />
      <UpdateNotice
        row={row}
        busy={props.busyKey === `update:${capId}`}
        outcome={props.updateOutcome?.capabilityId === capId ? props.updateOutcome.state : ""}
        onUpdate={props.onUpdate}
      />

      <div className="mt-5 space-y-4">
        {recommended ? (
          <RecommendationSections row={row} domains={props.domains} />
        ) : (
          <>
            {row.legacy_search_unverified ? (
              <p className="text-xs text-[var(--color-text-secondary)]">
                {t("capabilityCenter.status.legacySearchUnverifiedHint")}
              </p>
            ) : null}
            <DetailBlock title={t("capabilityCenter.details.description")}>
              {capabilityCenterDescription(row, t) || t("capabilityCenter.details.noDescription")}
            </DetailBlock>
            <DetailBlock title={t("capabilityCenter.details.source")}>
              {row.source_id || t("capabilityCenter.emptyDash")}
              {row.source_uri ? ` · ${row.source_uri}` : ""}
            </DetailBlock>
            <DetailBlock title={t("capabilityCenter.details.policy")}>
              {row.policy_level || t("capabilityCenter.emptyDash")}
              {row.legacy_search_unverified
                ? ` · ${t("capabilityCenter.status.legacySearchUnverified")}`
                : row.qualification_status
                  ? ` · ${row.qualification_status}`
                  : ""}
            </DetailBlock>
            {preview ? (
              <DetailBlock title={t("capabilityCenter.details.readiness")}>
                {[preview.preview_status, preview.next_step, preview.enable_block_reason]
                  .filter(Boolean)
                  .join(" · ") || t("capabilityCenter.emptyDash")}
              </DetailBlock>
            ) : null}
            {row.tool_names?.length ? (
              <DetailBlock title={t("capabilityCenter.details.tools")}>
                {row.tool_names.join(", ")}
              </DetailBlock>
            ) : null}
            {row.use_when?.length ? (
              <DetailList title={t("capabilityCenter.details.useWhen")} items={row.use_when} />
            ) : null}
            {row.gotchas?.length ? (
              <DetailList title={t("capabilityCenter.details.gotchas")} items={row.gotchas} />
            ) : null}
          </>
        )}
      </div>
    </Frame>
  );
}

/** A changed recipe is offered as a global update; an unrecorded one only as a check. */
function UpdateNotice(props: {
  row: CapabilityOverviewItem;
  busy: boolean;
  /** The state the last update of this capability returned, if any. */
  outcome: string;
  onUpdate: (row: CapabilityOverviewItem) => void;
}) {
  const { t } = useTranslation("settings");
  if (UPDATE_OUTCOMES.has(props.outcome)) {
    return (
      <p className="mt-3 text-xs text-[var(--color-text-muted)]" role="status">
        {t(`capabilityCenter.update.outcome.${props.outcome}`)}
      </p>
    );
  }
  const update = props.row.update;
  if (!update) return null;
  const changed = update.reason === "recipe_changed";
  if (!update.available) {
    // Only worth saying when there is something to update.
    const reason = String(update.unavailable_reason || "");
    return (changed || update.reason === "recipe_unknown") && UPDATE_UNAVAILABLE.has(reason) ? (
      <p className="mt-3 text-xs text-[var(--color-text-muted)]">
        {t(`capabilityCenter.update.unavailable.${reason}`)}
      </p>
    ) : null;
  }
  return (
    <section className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--glass-border-subtle)] px-3 py-2">
      <span
        className={cn(
          "min-w-0 text-xs leading-5",
          changed ? "text-amber-700 dark:text-amber-300" : "text-[var(--color-text-muted)]",
        )}
        data-status-tone={changed ? "warning" : undefined}
      >
        {t(changed ? "capabilityCenter.update.changed" : "capabilityCenter.update.unknown")}
      </span>
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={props.busy}
        onClick={() => props.onUpdate(props.row)}
      >
        {t(changed ? "capabilityCenter.update.update" : "capabilityCenter.update.verify")}
      </Button>
    </section>
  );
}

function RecommendationSections(props: {
  row: CapabilityOverviewItem;
  domains: CapabilityDomain[];
}) {
  const { t } = useTranslation("settings");
  const { row } = props;
  const domainName = (domainId: string) =>
    props.domains.find((domain) => domain.domain_id === domainId)?.name || domainId;
  const authKey = recommendationAuthKey(row.support);
  const runsOnKey = recommendationRunsOnKey(row.support);
  const where = [
    authKey ? t(`capabilityCenter.recommended.auth.${authKey}`) : "",
    runsOnKey ? t(`capabilityCenter.recommended.runsOn.${runsOnKey}`) : "",
  ].filter(Boolean);
  const verification = recommendationVerification(row.verification);
  return (
    <>
      <DetailBlock title={t("capabilityCenter.recommended.sections.why")}>
        <div className="space-y-2">
          {(row.recommendation || []).map((entry) => (
            <div key={entry.domain_id}>
              <div className="text-xs text-[var(--color-text-muted)]">
                {`${domainName(entry.domain_id)} · ${t(
                  entry.role === "primary"
                    ? "capabilityCenter.recommended.primary"
                    : "capabilityCenter.recommended.alternative",
                )}`}
              </div>
              {entry.reason ? <div>{entry.reason}</div> : null}
            </div>
          ))}
        </div>
      </DetailBlock>
      {row.use_when?.length ? (
        <DetailList
          title={t("capabilityCenter.recommended.sections.useWhen")}
          items={row.use_when}
        />
      ) : null}
      {row.avoid_when?.length ? (
        <DetailList
          title={t("capabilityCenter.recommended.sections.avoidWhen")}
          items={row.avoid_when}
        />
      ) : null}
      {row.gotchas?.length ? (
        <DetailList
          title={t("capabilityCenter.recommended.sections.gotchas")}
          items={row.gotchas}
        />
      ) : null}
      {where.length || row.requirements_summary ? (
        <DetailBlock title={t("capabilityCenter.recommended.sections.requirements")}>
          {where.length ? <div>{where.join(" · ")}</div> : null}
          {row.requirements_summary ? <div>{row.requirements_summary}</div> : null}
        </DetailBlock>
      ) : null}
      <RecommendationMembers row={row} />
      <DetailBlock title={t("capabilityCenter.recommended.sections.verification")}>
        {verification ? (
          // The label's hover tip carries the check's own words.
          <div>
            <RecommendationVerificationLabel item={row} className="text-sm" />
            {recommendationDate(verification.observed_at)
              ? ` · ${recommendationDate(verification.observed_at)}`
              : ""}
          </div>
        ) : (
          t("capabilityCenter.recommended.verification.none")
        )}
      </DetailBlock>
      <DetailBlock title={t("capabilityCenter.recommended.sections.source")}>
        {row.source_uri ? (
          <a
            href={row.source_uri}
            target="_blank"
            rel="noopener noreferrer"
            className="underline underline-offset-2"
          >
            {recommendationSourceLabel(row.source_uri)}
          </a>
        ) : (
          t("capabilityCenter.emptyDash")
        )}
        {row.license ? (
          <div className="text-xs text-[var(--color-text-muted)]">{row.license}</div>
        ) : null}
      </DetailBlock>
    </>
  );
}

const MEMBER_SCOPE_ORDER = ["session", "actor", "group"] as const;

export function RecommendationMembers({ row }: { row: CapabilityOverviewItem }) {
  const { t } = useTranslation("settings");
  const members = row.members || [];
  const describe = (member: CapabilityMemberProjection): string[] => {
    const parts: string[] = [];
    if (member.blocked) {
      parts.push(t("capabilityCenter.recommended.member.blocked"));
    } else if (member.availability === "compatible") {
      parts.push(
        t(
          member.activation_pending
            ? "capabilityCenter.recommended.member.pending"
            : "capabilityCenter.recommended.member.compatible",
        ),
      );
    } else {
      const reasons = (member.reason_codes || [])
        .filter((code) => !code.startsWith("blocked_by_"))
        .map((code) => {
          const env = member.credential_env || "";
          const source = member.credential_source;
          // Say where to put the token when the daemon knows which setting it reads.
          if (code === "missing_member_credential" && (source === "actor" || source === "profile"))
            return t(`capabilityCenter.recommended.credential.${source}`, { env });
          return RECOMMENDATION_REASON_CODES.has(code)
            ? t(`capabilityCenter.recommended.reason.${code}`, { env })
            : code;
        });
      parts.push(
        reasons.length
          ? reasons.join(" · ")
          : t(`capabilityCenter.recommended.member.${member.availability}`),
      );
    }
    // Where it is enabled is a separate fact from whether the member can run it now.
    const scopes = member.enabled_scopes || [];
    for (const scope of MEMBER_SCOPE_ORDER) {
      if (scopes.includes(scope)) parts.push(t(`capabilityCenter.recommended.member.${scope}`));
    }
    if (member.last_call) {
      parts.push(
        t(
          member.last_call.ok
            ? "capabilityCenter.recommended.member.lastCallOk"
            : "capabilityCenter.recommended.member.lastCallFailed",
          { time: formatMessageTimestamp(member.last_call.at) },
        ),
      );
    }
    return parts;
  };
  return (
    <DetailBlock title={t("capabilityCenter.recommended.sections.members")}>
      {members.length === 0 ? (
        t("capabilityCenter.recommended.member.none")
      ) : (
        <ul className="space-y-1.5">
          {members.map((member) => (
            <li
              key={member.actor_id}
              className="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-x-2"
              title={member.last_call ? formatFullTime(member.last_call.at) : undefined}
            >
              <RecommendationDotIcon
                dot={recommendationMemberDot(row, member)}
                className="mt-1.5"
              />
              <span className="min-w-0 break-words [overflow-wrap:anywhere]">
                <span className="font-medium text-[var(--color-text-primary)]">
                  {member.actor_id}
                </span>
                {` ${describe(member).join(" · ")}`}
              </span>
            </li>
          ))}
        </ul>
      )}
    </DetailBlock>
  );
}

function DetailBlock({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="min-w-0">
      <div className="text-xs font-semibold uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
        {title}
      </div>
      <div className="mt-1 min-w-0 break-words text-sm leading-6 text-[var(--color-text-secondary)] [overflow-wrap:anywhere]">
        {children}
      </div>
    </section>
  );
}

function DetailList({ title, items }: { title: string; items: string[] }) {
  return (
    <section className="min-w-0">
      <div className="text-xs font-semibold uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
        {title}
      </div>
      <ul className="mt-1 space-y-1 text-sm leading-6 text-[var(--color-text-secondary)]">
        {items.slice(0, 4).map((item, index) => (
          <li key={`${title}:${index}`} className="min-w-0 break-words [overflow-wrap:anywhere]">
            {item}
          </li>
        ))}
      </ul>
    </section>
  );
}
