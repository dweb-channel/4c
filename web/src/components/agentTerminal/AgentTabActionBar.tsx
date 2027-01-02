import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import { classNames } from "../../utils/classNames";
import {
  EditIcon,
  InboxIcon,
  PlayIcon,
  PlusIcon,
  RefreshIcon,
  StopIcon,
  TrashIcon,
} from "../Icons";
import { canSwitchActorModel } from "../modals/runtimeModelCommand";
import { Button } from "../ui/button";
import { ActorModelSwitch } from "./ActorModelSwitch";
import { TerminalActionBar } from "./TerminalChrome";

interface AgentTabActionBarProps {
  actor: Actor;
  groupId: string;
  compact: boolean;
  isSmallScreen: boolean;
  lifecycleActive: boolean;
  accessOnly: boolean;
  stoppedTerminal: boolean;
  retired: boolean;
  fallbackTransitioning: boolean;
  canStartNewSession: boolean;
  eventStartKey: string;
  isBusy: boolean;
  connectionStatus: string;
  terminalWritable: boolean;
  unreadCount: number;
  onQuit: () => void;
  onInterrupt: () => void;
  onRelaunch: () => void;
  onNewSession: () => void;
  onEdit: () => void;
  onLaunch: () => void;
  onInbox: () => void;
  onRemove: () => void;
  onStatusChange?: () => void;
}

export function AgentTabActionBar({
  actor,
  groupId,
  compact,
  isSmallScreen,
  lifecycleActive,
  accessOnly,
  stoppedTerminal,
  retired,
  fallbackTransitioning,
  canStartNewSession,
  eventStartKey,
  isBusy,
  connectionStatus,
  terminalWritable,
  unreadCount,
  onQuit,
  onInterrupt,
  onRelaunch,
  onNewSession,
  onEdit,
  onLaunch,
  onInbox,
  onRemove,
  onStatusChange,
}: AgentTabActionBarProps) {
  const { t } = useTranslation("actors");

  return (
    <TerminalActionBar compact={compact}>
      {lifecycleActive ? (
        <>
          <Button
            type="button"
            variant="outline"
            size={compact ? "sm" : undefined}
            onClick={onQuit}
            disabled={isBusy}
            data-lcd-key
            className={
              compact ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs" : "flex-shrink-0"
            }
            aria-label={t(accessOnly ? "dotsPause" : "quitAgent")}
            title={accessOnly ? t("dotsPauseHint") : undefined}
          >
            <StopIcon size={compact ? 13 : 16} />
            {!isSmallScreen && t(accessOnly ? "dotsPause" : "quit")}
          </Button>
          {!accessOnly ? (
            <Button
              type="button"
              variant="ghost"
              size={compact ? "sm" : undefined}
              onClick={onInterrupt}
              disabled={connectionStatus !== "connected" || !terminalWritable}
              data-lcd-key
              className={
                compact ? "h-7 min-h-7 flex-shrink-0 rounded-lg px-2 text-xs" : "flex-shrink-0"
              }
              title={t("sendInterruptTitle")}
              aria-label={t("sendInterruptLabel")}
            >
              ⌃C
            </Button>
          ) : null}
          {!accessOnly && !retired ? (
            <Button
              type="button"
              variant="outline"
              size={compact ? "sm" : undefined}
              onClick={onRelaunch}
              disabled={isBusy}
              data-lcd-key
              className={
                compact
                  ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs"
                  : "flex-shrink-0"
              }
              aria-label={t("relaunchAgent")}
            >
              <RefreshIcon size={compact ? 13 : 16} />
              {!isSmallScreen && t("relaunch")}
            </Button>
          ) : null}
          {canStartNewSession ? (
            <Button
              type="button"
              variant="outline"
              size={compact ? "sm" : undefined}
              onClick={onNewSession}
              disabled={isBusy}
              data-lcd-key
              className={
                compact
                  ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs"
                  : "flex-shrink-0"
              }
              aria-label={t("newSessionAgent")}
            >
              <PlusIcon size={compact ? 13 : 16} />
              {!isSmallScreen && t("newSession")}
            </Button>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            size={compact ? "sm" : undefined}
            onClick={onEdit}
            disabled={isBusy}
            data-lcd-key
            className={
              compact ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs" : "flex-shrink-0"
            }
            aria-label={t("editAgentConfig")}
          >
            <EditIcon size={compact ? 13 : 16} />
            {!isSmallScreen && t("common:edit")}
          </Button>
        </>
      ) : (
        <>
          {!stoppedTerminal && !retired && !fallbackTransitioning ? (
            <Button
              type="button"
              variant="default"
              size={compact ? "sm" : undefined}
              onClick={onLaunch}
              disabled={isBusy}
              className={
                compact
                  ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2.5 text-xs"
                  : "flex-shrink-0"
              }
              aria-label={t(accessOnly ? eventStartKey : "launchAgentLabel")}
              data-lcd-primary
            >
              <PlayIcon size={compact ? 13 : 16} />
              {isBusy ? t("common:loading") : t(accessOnly ? eventStartKey : "launch")}
            </Button>
          ) : null}
          {canStartNewSession ? (
            <Button
              type="button"
              variant="outline"
              size={compact ? "sm" : undefined}
              onClick={onNewSession}
              disabled={isBusy}
              data-lcd-key
              className={
                compact
                  ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs"
                  : "flex-shrink-0"
              }
              aria-label={t("newSessionAgent")}
            >
              <PlusIcon size={compact ? 13 : 16} />
              {t("newSession")}
            </Button>
          ) : null}
          <Button
            type="button"
            variant="ghost"
            size={compact ? "sm" : undefined}
            onClick={onEdit}
            disabled={isBusy}
            data-lcd-key
            className={
              compact ? "h-7 min-h-7 flex-shrink-0 gap-1 rounded-lg px-2 text-xs" : "flex-shrink-0"
            }
            aria-label={t("editAgentConfig")}
          >
            <EditIcon size={compact ? 13 : 16} />
            {!isSmallScreen && t("common:edit")}
          </Button>
        </>
      )}
      {!accessOnly && !retired && canSwitchActorModel(actor) ? (
        <ActorModelSwitch
          actor={actor}
          groupId={groupId}
          running={lifecycleActive}
          disabled={isBusy}
          compact={compact}
          compactLabel={isSmallScreen}
          onRestart={onRelaunch}
          onSaved={onStatusChange}
        />
      ) : null}
      <button
        onClick={onInbox}
        data-lcd-key
        data-status-tone="neutral"
        className={classNames(
          "ml-auto flex items-center transition-colors flex-shrink-0 whitespace-nowrap border",
          compact
            ? "h-7 min-h-7 gap-1 rounded-lg px-2 text-xs"
            : "gap-1.5 rounded-xl px-4 py-2.5 text-sm min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5",
          unreadCount > 0
            ? "border-black/10 bg-[rgb(245,245,245)] text-[rgb(35,36,37)] hover:bg-white dark:border-white/12 dark:bg-white/[0.08] dark:text-white dark:hover:bg-white/[0.12]"
            : "border-black/10 bg-white text-[rgb(35,36,37)] hover:bg-[rgb(245,245,245)] dark:border-white/10 dark:bg-white/[0.06] dark:text-white dark:hover:bg-white/[0.1]",
        )}
        aria-label={`${t("openInbox")}${unreadCount > 0 ? t("unreadMessages", { count: unreadCount }) : ""}`}
      >
        <InboxIcon size={compact ? 13 : 16} />
        {!isSmallScreen && t("inbox")}
        {unreadCount > 0 && (
          <span
            className="text-xs px-1.5 py-0.5 rounded-full font-semibold tracking-tight shadow-sm bg-[rgb(35,36,37)] text-white dark:bg-white dark:text-[rgb(20,20,22)]"
            aria-hidden="true"
            data-terminal-unread-count
          >
            {unreadCount > 99 ? "99+" : unreadCount}
          </span>
        )}
      </button>
      <button
        onClick={onRemove}
        disabled={isBusy}
        className={classNames(
          "flex items-center disabled:opacity-50 transition-colors flex-shrink-0 whitespace-nowrap",
          compact
            ? "h-7 min-h-7 gap-1 rounded-lg px-2 text-xs"
            : "gap-1.5 rounded-xl px-4 py-2.5 text-sm min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5",
          "destructive-key text-rose-600 hover:bg-rose-500/10 dark:text-rose-400",
        )}
        title={t("removeAgent")}
        aria-label={t("removeAgent")}
      >
        <TrashIcon size={compact ? 13 : 16} />
        {!isSmallScreen && t("common:remove")}
      </button>
    </TerminalActionBar>
  );
}
