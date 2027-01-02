import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import { classNames } from "../../utils/classNames";
import { ActorAvatar } from "../ActorAvatar";
import { ActorUsageSummary } from "../usage/ActorUsageSummary";
import {
  ActorFallbackActionButton,
  ActorFallbackBadge,
  ActorFallbackStatusPill,
} from "../../features/runtimeSwitch/ActorFallbackControls";
import { ActorPaneSizeButton, ActorQuickControls } from "./ActorQuickControls";
import { TerminalHeader } from "./TerminalChrome";
import {
  compactIdentityClass,
  compactTitleBarClass,
  useTerminalTitlePaging,
} from "./useTerminalTitlePaging";
import { normalizeActorGroupRole } from "./agentStatusPresentation";

const ACTOR_GROUP_ROLE_BADGE_CLASS = "shrink-0 whitespace-nowrap text-xs font-normal";

interface AgentTabHeaderProps {
  actor: Actor;
  groupId: string;
  isDark: boolean;
  isVisible: boolean;
  compact: boolean;
  navigation?: ReactNode;
  onPage?: (direction: -1 | 1) => void;
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
  rtLabel?: string;
  runtimeStatusText: string;
  runtimeStatusDetail: string;
  reportedStartupWait?: string;
  compactStatusText: string;
  compactIdentityTitle: string;
  lcdStatusShape?: string;
  lcdStatusText: string;
  sessionReplacedMark: ReactNode;
  isEventActor: boolean;
  isNativeSession: boolean;
  isWebModel: boolean;
  isHeadless: boolean;
  accessOnly: boolean;
  retired: boolean;
  canControl: boolean;
  lifecycleActive: boolean;
  isBusy: boolean;
  fallbackTransitioning: boolean;
  fallbackHeaderStatus: unknown;
  fallbackProfileName: string;
  fallbackSwitchingText: string;
  fallbackMenuAction: {
    active: boolean;
    label: string;
    interruptsTurn: boolean;
    onTrigger: () => void;
  } | null;
  terminalReady: boolean;
  terminalWritable: boolean;
  connectionStatus: string;
  connectionFailed: boolean;
  canStartNewSession: boolean;
  dotsConnected: boolean;
  unreadCount: number;
  onFallbackSwitch: (active: boolean) => void;
  onInterrupt: () => void;
  onLaunch: () => void;
  onReconnect: () => void;
  onTakeover: () => void;
  onNewSession: () => void;
  onRestart: () => void;
  onStop: () => void;
  onEdit: () => void;
  onInbox: () => void;
  onRemove: () => void;
}

export function AgentTabHeader({
  actor,
  groupId,
  isDark,
  isVisible,
  compact,
  navigation,
  onPage,
  onMaximize,
  onRestoreLayout,
  restoreLayout,
  rtLabel,
  runtimeStatusText,
  runtimeStatusDetail,
  reportedStartupWait,
  compactStatusText,
  compactIdentityTitle,
  lcdStatusShape,
  lcdStatusText,
  sessionReplacedMark,
  isEventActor,
  isNativeSession,
  isWebModel,
  isHeadless,
  accessOnly,
  retired,
  canControl,
  lifecycleActive,
  isBusy,
  fallbackTransitioning,
  fallbackHeaderStatus,
  fallbackProfileName,
  fallbackSwitchingText,
  fallbackMenuAction,
  terminalReady,
  terminalWritable,
  connectionStatus,
  connectionFailed,
  canStartNewSession,
  dotsConnected,
  unreadCount,
  onFallbackSwitch,
  onInterrupt,
  onLaunch,
  onReconnect,
  onTakeover,
  onNewSession,
  onRestart,
  onStop,
  onEdit,
  onInbox,
  onRemove,
}: AgentTabHeaderProps) {
  const { t } = useTranslation("actors");
  const actorGroupRole = normalizeActorGroupRole(actor.role);
  const pageFromTitle = isVisible ? onPage : undefined;
  const titlePaging = useTerminalTitlePaging(pageFromTitle);
  const titleTouchAction = pageFromTitle ? { touchAction: "pan-y pinch-zoom" } : undefined;
  const actorTitle = actor.title || actor.id;

  return (
    <>
      {compact ? (
        <div
          {...titlePaging}
          data-terminal-title-bar
          style={titleTouchAction}
          className={compactTitleBarClass(Boolean(navigation))}
        >
          <div className={compactIdentityClass(Boolean(navigation))}>
            <div
              key={String(actor.runtime || "default")}
              className={classNames(
                "relative h-7 w-7 shrink-0 transition-[opacity,transform] duration-200 ease-out motion-reduce:transition-none",
                fallbackTransitioning
                  ? "scale-[0.95] opacity-75"
                  : "fallback-settle scale-100 opacity-100",
              )}
              title={compactIdentityTitle}
            >
              <span aria-hidden="true">
                <ActorAvatar
                  avatarUrl={actor.avatar_url || undefined}
                  avatarBadge={actor.avatar_badge || undefined}
                  chetId={actor.chet?.id}
                  runtime={actor.runtime}
                  title={actor.title || actor.id}
                  isDark={isDark}
                  sizeClassName="h-7 w-7"
                  textClassName="text-[0.625rem]"
                  className="lcd-tile"
                />
              </span>
            </div>
            <span
              className="lcd-group-symbol"
              data-lcd-shape={lcdStatusShape}
              role="img"
              aria-label={runtimeStatusText}
              title={[runtimeStatusText, runtimeStatusDetail].filter(Boolean).join("\n")}
            >
              {lcdStatusText}
            </span>
            <span className="flex min-w-0 flex-1 items-center gap-1.5">
              <span
                id={`runtime-inspector-${groupId}-${actor.id}`}
                className="min-w-0 truncate font-semibold"
                title={compactIdentityTitle}
              >
                {actorTitle}
              </span>
              {fallbackHeaderStatus ? (
                <ActorFallbackStatusPill actor={actor} compact />
              ) : (
                <ActorFallbackBadge actor={actor} />
              )}
            </span>
            {compactStatusText ? (
              <span
                className="max-w-[32%] shrink-0 truncate text-[var(--color-text-secondary)]"
                title={[compactStatusText, runtimeStatusDetail].filter(Boolean).join("\n")}
              >
                {compactStatusText}
              </span>
            ) : null}
            {sessionReplacedMark}
          </div>
          {navigation}
          {!isNativeSession && !isWebModel ? (
            <ActorFallbackActionButton
              actor={actor}
              fallbackProfileName={fallbackProfileName || undefined}
              busy={isBusy || fallbackTransitioning}
              switchingLabel={fallbackSwitchingText}
              readOnly={!canControl}
              compact
              onSwitch={onFallbackSwitch}
            />
          ) : null}
          <ActorQuickControls
            key={String(isVisible)}
            actorTitle={actorTitle}
            running={lifecycleActive || fallbackTransitioning}
            busy={isBusy || fallbackTransitioning}
            readOnly={!canControl}
            hasTerminal={!isHeadless}
            writable={terminalWritable}
            connected={terminalReady && connectionStatus === "connected"}
            connectionFailed={connectionFailed}
            canStartNewSession={canStartNewSession}
            pauseCcccAccess={accessOnly}
            retired={retired}
            dotsConnected={dotsConnected}
            unreadCount={unreadCount}
            onInterrupt={onInterrupt}
            onLaunch={onLaunch}
            onReconnect={onReconnect}
            onTakeover={onTakeover}
            onNewSession={onNewSession}
            onRestart={onRestart}
            onStop={onStop}
            onEdit={onEdit}
            onInbox={onInbox}
            onRemove={onRemove}
            onMaximize={onMaximize}
            onRestoreLayout={onRestoreLayout}
            restoreLayout={restoreLayout}
            fallbackAction={fallbackMenuAction}
          />
        </div>
      ) : null}
      <TerminalHeader
        {...titlePaging}
        style={titleTouchAction}
        data-terminal-expanded-header
        className={compact ? "hidden" : undefined}
        isDark={isDark}
        runtime={actor.runtime}
        avatarUrl={actor.avatar_url}
        avatarBadge={actor.avatar_badge}
        chetId={actor.chet?.id}
        name={actorTitle}
        nameId={compact ? undefined : `runtime-inspector-${groupId}-${actor.id}`}
        transitioning={fallbackTransitioning}
        badge={
          <span className="inline-flex shrink-0 items-center gap-1.5">
            <span className={ACTOR_GROUP_ROLE_BADGE_CLASS} data-role-badge>
              {actorGroupRole === "foreman"
                ? t("groupRoleForeman", { defaultValue: "Foreman" })
                : t("groupRolePeer", { defaultValue: "Peer" })}
            </span>
            <ActorFallbackBadge actor={actor} />
          </span>
        }
        status={
          <>
            <span
              className="min-w-0 truncate"
              title={
                reportedStartupWait ||
                (!isEventActor && actor.runtime_observation_error) ||
                undefined
              }
            >
              {rtLabel || t("custom")} •{" "}
              <span className="lcd-group-symbol" data-lcd-shape={lcdStatusShape} aria-hidden="true">
                {lcdStatusText}
              </span>{" "}
              {runtimeStatusText}
            </span>
            {sessionReplacedMark}
          </>
        }
        mobileDetails={
          actor.fallback_active || fallbackTransitioning ? (
            fallbackHeaderStatus ? (
              <ActorFallbackStatusPill actor={actor} compact className="mt-1 sm:hidden" />
            ) : actor.usage_limits ? (
              <ActorUsageSummary
                usage={actor.usage_limits}
                variant="compact"
                className="mt-1 sm:hidden"
              />
            ) : null
          ) : (
            <ActorUsageSummary
              usage={actor.usage_limits}
              variant="compact"
              className="mt-1 sm:hidden"
            />
          )
        }
        details={
          actor.fallback_active || fallbackTransitioning ? (
            fallbackHeaderStatus ? (
              <ActorFallbackStatusPill actor={actor} className="hidden sm:inline-flex" />
            ) : actor.usage_limits ? (
              <div
                className={classNames(
                  "hidden sm:block min-w-0 flex-1 rounded-xl border px-3 py-1.5 backdrop-blur-sm",
                  isDark
                    ? "max-w-[min(660px,54vw)] border-white/10 bg-white/[0.035]"
                    : "max-w-[min(660px,54vw)] border-black/8 bg-white/78",
                )}
                aria-label={t("usageCardLabel", { defaultValue: "Usage" })}
                data-terminal-usage
              >
                <ActorUsageSummary usage={actor.usage_limits} variant="compact" />
              </div>
            ) : null
          ) : (
            <div
              className={classNames(
                "hidden sm:block min-w-0 flex-1 rounded-xl border px-3 py-1.5 backdrop-blur-sm",
                isDark
                  ? "max-w-[min(660px,54vw)] border-white/10 bg-white/[0.035]"
                  : "max-w-[min(660px,54vw)] border-black/8 bg-white/78",
              )}
              aria-label={t("usageCardLabel", { defaultValue: "Usage" })}
              data-terminal-usage
            >
              <ActorUsageSummary usage={actor.usage_limits} variant="compact" />
            </div>
          )
        }
        actions={
          !compact ? (
            <>
              {!isNativeSession && !isWebModel ? (
                <ActorFallbackActionButton
                  actor={actor}
                  fallbackProfileName={fallbackProfileName || undefined}
                  busy={isBusy || fallbackTransitioning}
                  switchingLabel={fallbackSwitchingText}
                  readOnly={!canControl}
                  alwaysShowWhenConfigured
                  onSwitch={onFallbackSwitch}
                />
              ) : null}
              {navigation}
              <ActorPaneSizeButton
                actorTitle={actorTitle}
                onMaximize={onMaximize}
                onRestoreLayout={onRestoreLayout}
                restoreLayout={restoreLayout}
              />
            </>
          ) : null
        }
      />
    </>
  );
}
