import type { ReactNode, RefObject } from "react";
import { useTranslation } from "react-i18next";
import type { Actor } from "../../types";
import type { DotsActorState, GrokActorState } from "../../services/api";
import { classNames } from "../../utils/classNames";
import { hasManagedRuntimeControls } from "../../utils/headlessRuntimeSupport";
import { NativeSessionPanel } from "../../features/localSessions/NativeSessionPanel";
import { ActorFallbackTransitionPanel } from "../../features/runtimeSwitch/ActorFallbackControls";
import { ActorAcpControls } from "../headless/ActorAcpControls";
import { WebModelRuntimePanel } from "../webModel/WebModelRuntimePanel";
import { DotsActorPanel } from "../webModel/DotsActorPanel";
import { GrokActorPanel } from "../webModel/GrokActorPanel";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { PlayIcon, RefreshIcon, TerminalIcon } from "../Icons";
import { Button } from "../ui/button";
import { getTerminalTheme } from "./terminalTheme";

interface AgentTabViewportProps {
  actor: Actor;
  groupId: string;
  isDark: boolean;
  isVisible: boolean;
  settingsOpen: boolean;
  compact: boolean;
  readOnly?: boolean;
  canControl: boolean;
  canAccessGlobalSettings: boolean;
  canInspectBrowserDelivery: boolean;
  isNativeSession: boolean;
  isHeadless: boolean;
  isWebModel: boolean;
  isDots: boolean;
  isGrok: boolean;
  isRunning: boolean;
  isBusy: boolean;
  retired: boolean;
  fallbackTransitioning: boolean;
  fallbackSwitchingText: string;
  runtimeStatusText: string;
  sessionNotice: ReactNode;
  termRef: RefObject<HTMLDivElement | null>;
  terminalReady: boolean;
  terminalWritable: boolean;
  connectionStatus: string;
  connectionFailed: boolean;
  stoppedTerminalLoading: boolean;
  stoppedTerminalOutputText: string;
  hasMaximize: boolean;
  onReceiveEventState: (state: DotsActorState | GrokActorState | null) => void;
  onOpenChatGptEditor: () => void;
  onOpenChatGptConnectorSettings?: () => void;
  onOpenGrokSettings?: () => void;
  onOpenChatGptLoginSettings?: () => void;
  onReconnect: () => void;
  onTakeover: () => void;
  onLaunch: () => void;
}

export function AgentTabViewport({
  actor,
  groupId,
  isDark,
  isVisible,
  settingsOpen,
  compact,
  readOnly,
  canControl,
  canAccessGlobalSettings,
  canInspectBrowserDelivery,
  isNativeSession,
  isHeadless,
  isWebModel,
  isDots,
  isGrok,
  isRunning,
  isBusy,
  retired,
  fallbackTransitioning,
  fallbackSwitchingText,
  runtimeStatusText,
  sessionNotice,
  termRef,
  terminalReady,
  terminalWritable,
  connectionStatus,
  connectionFailed,
  stoppedTerminalLoading,
  stoppedTerminalOutputText,
  hasMaximize,
  onReceiveEventState,
  onOpenChatGptEditor,
  onOpenChatGptConnectorSettings,
  onOpenGrokSettings,
  onOpenChatGptLoginSettings,
  onReconnect,
  onTakeover,
  onLaunch,
}: AgentTabViewportProps) {
  const { t } = useTranslation("actors");

  return (
    /* contain: layout prevents terminal content changes from triggering parent layout recalculation */
    <div
      className={classNames("flex-1 min-h-0 relative", "bg-[var(--color-bg-secondary)]")}
      style={{ contain: "layout", overflow: "hidden" }}
    >
      {isNativeSession ? (
        <NativeSessionPanel
          actor={actor}
          groupId={groupId}
          statusText={runtimeStatusText}
          isVisible={isVisible && !settingsOpen}
          canAccessRecovery={canAccessGlobalSettings && !readOnly}
        />
      ) : isHeadless ? (
        <div
          className={classNames(
            "flex h-full min-h-0 flex-col",
            compact
              ? "p-0"
              : isWebModel
                ? "px-3 pb-3 pt-2 sm:px-4 sm:pb-4"
                : "px-5 pb-5 pt-3 sm:px-7 sm:pb-6 sm:pt-3",
          )}
        >
          <div
            className={classNames(
              "mx-auto flex w-full min-h-0 flex-1 flex-col",
              compact ? "max-w-none gap-0" : isWebModel ? "max-w-none gap-3" : "max-w-6xl gap-4",
            )}
          >
            {isDots ? (
              <DotsActorPanel
                groupId={groupId}
                actorId={actor.id}
                isRunning={isRunning}
                isVisible={isVisible && !settingsOpen}
                readOnly={readOnly}
                compact={compact && hasMaximize}
                onSettings={onOpenChatGptEditor}
                canAccessConnection={canAccessGlobalSettings}
                onStateChange={onReceiveEventState}
                onOpenSharedSettings={onOpenChatGptConnectorSettings}
              />
            ) : isGrok ? (
              <GrokActorPanel
                groupId={groupId}
                actorId={actor.id}
                isVisible={isVisible && !settingsOpen}
                compact={compact}
                readOnly={readOnly}
                onStateChange={onReceiveEventState}
                canAccessConnection={canAccessGlobalSettings}
                onSettings={onOpenChatGptEditor}
                onOpenSharedSettings={onOpenGrokSettings}
              />
            ) : isWebModel ? (
              <WebModelRuntimePanel
                groupId={groupId}
                actor={actor}
                isRunning={isRunning}
                isDark={isDark}
                isVisible={isVisible}
                readOnly={readOnly}
                compact={compact}
                canAccessConnection={canInspectBrowserDelivery}
                onOpenSharedSettings={onOpenChatGptLoginSettings}
              />
            ) : null}
            {retired ? (
              <SettingsNotice tone="warning" role="status">
                {t("common:daemonErrors.runtime_retired")}
              </SettingsNotice>
            ) : null}
            {hasManagedRuntimeControls(actor) && (
              <ActorAcpControls
                groupId={groupId}
                actorId={actor.id}
                visible={isVisible}
                readOnly={readOnly}
                permissionsOnly
              />
            )}
            {!isWebModel && sessionNotice && !isRunning ? (
              <div
                className={`flex min-h-0 flex-1 ${compact ? "overflow-y-auto" : "min-h-[320px]"} items-center justify-center`}
              >
                {sessionNotice}
              </div>
            ) : null}
          </div>
        </div>
      ) : isRunning ? (
        // PTY agent - show terminal
        // contain: layout paint isolates layout/paint calculations to prevent jitter when terminal content updates
        // opacity transition hides initial backlog replay scrolling
        <>
          <div
            ref={termRef}
            className="h-full w-full transition-opacity duration-100"
            style={{
              contain: "layout paint",
              overflow: terminalWritable ? "hidden" : "auto",
              overscrollBehavior: terminalWritable ? undefined : "contain",
              // Also under the last whole row of a fitted writer, where the pane would show.
              backgroundColor: getTerminalTheme().background,
              opacity: terminalReady ? 1 : 0,
            }}
          />
          {/* Connection error overlay — shown when all reconnect attempts failed and terminal never became ready */}
          {connectionStatus === "disconnected" && !terminalReady && (
            <div
              className={classNames(
                compact
                  ? "absolute inset-0 flex flex-col items-center overflow-y-auto p-2 text-xs"
                  : "absolute inset-0 flex flex-col items-center justify-center p-8",
                "text-[var(--color-text-tertiary)] bg-[var(--glass-panel-bg)]",
              )}
            >
              <div className="mb-4">
                <TerminalIcon size={48} />
              </div>
              <div className="text-lg font-medium mb-2">{t("connectionLost")}</div>
              <div className="text-sm text-center max-w-md mb-4">
                {t("connectionLostDescription")}
              </div>
              {connectionFailed ? (
                <div className="mb-4 max-w-md text-center text-xs text-amber-700 dark:text-amber-300">
                  {t("connectionRejectedHint")}
                </div>
              ) : null}
              {canControl && (
                <Button
                  type="button"
                  variant="default"
                  onClick={onReconnect}
                  data-lcd-primary
                  data-terminal-primary-action
                >
                  <RefreshIcon size={16} />
                  {t("reconnect")}
                </Button>
              )}
            </div>
          )}
          {!compact &&
          canControl &&
          connectionStatus === "connected" &&
          terminalReady &&
          !terminalWritable ? (
            <div
              className="absolute right-4 top-4 z-10 rounded-lg border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-xs font-medium text-amber-700 shadow-sm backdrop-blur dark:text-amber-200"
              data-terminal-notice
            >
              {t("terminalReadOnlyNotice", { defaultValue: "Terminal is connected read-only." })}
              <button type="button" className="ml-2 underline" onClick={onTakeover}>
                {t("takeControl")}
              </button>
            </div>
          ) : null}
        </>
      ) : fallbackTransitioning ? (
        // 切换进行中（含手动点击与后端自动切换）：成员会短暂停止，展示过程态而不闪出「智能体未运行 / 启动智能体」。
        <ActorFallbackTransitionPanel
          label={fallbackSwitchingText || t("fallback.switching")}
          compact={compact}
        />
      ) : (
        // Stopped agent
        <div
          className={classNames(
            compact
              ? "flex flex-col items-center h-full p-3 overflow-y-auto"
              : "flex flex-col items-center h-full p-8 overflow-y-auto",
            "text-[var(--color-text-tertiary)]",
          )}
        >
          <div className="flex flex-col items-center flex-shrink-0">
            {retired ? (
              <>
                <div className="mb-4">
                  <TerminalIcon size={48} />
                </div>
                <div className="text-sm text-center max-w-md mb-4" role="status">
                  {t("common:daemonErrors.runtime_retired")}
                </div>
              </>
            ) : sessionNotice ? (
              <div className="mb-4">{sessionNotice}</div>
            ) : (
              <>
                <div className="mb-4">
                  <TerminalIcon size={48} />
                </div>
                <div className="text-lg font-medium mb-2">{t("agentNotRunning")}</div>
                <div className="text-sm text-center max-w-md mb-4">
                  {t("agentStoppedDescription")}
                </div>
              </>
            )}
            {canControl && !retired ? (
              <Button
                type="button"
                variant="default"
                onClick={onLaunch}
                disabled={isBusy}
                aria-label={t("launchAgentLabel")}
                data-lcd-primary
                data-terminal-primary-action
              >
                <PlayIcon size={16} />
                <span>{isBusy ? t("launching") : t("launchAgent")}</span>
              </Button>
            ) : null}
          </div>
          {stoppedTerminalLoading || stoppedTerminalOutputText ? (
            <div className="mt-6 w-full max-w-xl flex-shrink-0 text-sm text-[var(--color-text-secondary)]">
              {stoppedTerminalLoading ? (
                t("loadingLastTerminalOutput")
              ) : (
                <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words text-left font-mono text-xs leading-relaxed">
                  {stoppedTerminalOutputText}
                </pre>
              )}
            </div>
          ) : (
            <div className="mt-3 text-xs text-[var(--color-text-tertiary)]">
              {t("noRecentTerminalOutput")}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
