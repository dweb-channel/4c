import "@xterm/xterm/css/xterm.css";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Actor, AgentState, isWebModelRuntime } from "../types";
import type { DotsActorState, GrokActorState } from "../services/api";
import { useGroupStore, useModalStore, useUIStore } from "../stores";
import { useActorDisplayState } from "../hooks/useActorDisplayState";
import { useStartupInputWaiting } from "../hooks/useStartupInputWaiting";
import { formatFullTime } from "../utils/time";
import { getEffectiveActorRunner } from "../utils/headlessRuntimeSupport";
import { actorSessionReplacement, actorSupportsNewSession } from "./AgentTab.model";
import { SessionReplacedMark } from "./agentTerminal/SessionReplacedMark";
import {
  deriveAgentStatusPresentation,
  hasAgentSessionNotice,
} from "./agentTerminal/agentStatusPresentation";
import { useAgentFallbackSwitch } from "./agentTerminal/useAgentFallbackSwitch";
import { useAgentTerminalLifecycle } from "./agentTerminal/useAgentTerminalLifecycle";
import { AgentSessionNotice, AgentTabStatusBanners } from "./agentTerminal/AgentTabSessionNotices";
import { AgentTabHeader } from "./agentTerminal/AgentTabHeader";
import { AgentTabViewport } from "./agentTerminal/AgentTabViewport";
import { AgentTabActionBar } from "./agentTerminal/AgentTabActionBar";

interface AgentTabProps {
  actor: Actor;
  groupId: string;
  termEpoch?: number;
  agentState: AgentState | null;
  isVisible: boolean;
  density?: "compact" | "full";
  onMaximize?: () => void;
  onRestoreLayout?: () => void;
  restoreLayout?: 2 | 4;
  navigation?: ReactNode;
  onPage?: (direction: -1 | 1) => void;
  readOnly?: boolean;
  actorStatusProvisional: boolean;
  onQuit: () => void;
  onLaunch: () => void;
  onRelaunch: () => void;
  onNewSession: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onInbox: () => void;
  busy: string;
  isDark: boolean;
  isSmallScreen: boolean;
  /** Called when the component detects actor status may have changed (e.g., process exited) */
  onStatusChange?: () => void;
}

export function AgentTab({
  actor,
  groupId,
  termEpoch = 0,
  isVisible,
  density = "full",
  onMaximize,
  onRestoreLayout,
  restoreLayout,
  navigation,
  onPage,
  readOnly,
  actorStatusProvisional,
  onQuit,
  onLaunch,
  onRelaunch,
  onNewSession,
  onEdit,
  onRemove,
  onInbox,
  busy,
  isDark,
  isSmallScreen,
  onStatusChange,
}: AgentTabProps) {
  const { t, i18n } = useTranslation("actors");
  const compact = density === "compact";
  // Derived state (must be defined before refs that use them)
  const { isRunning, workingState } = useActorDisplayState({
    groupId,
    actor,
    actorStatusProvisional,
  });
  const startupWaiting = useStartupInputWaiting(groupId, actor);
  const effectiveRunner = getEffectiveActorRunner(actor);
  const isHeadless = effectiveRunner === "headless";
  const isWebModel = isWebModelRuntime(actor.runtime);
  const isDots = actor.runtime === "chatgpt_dots";
  const isGrok = actor.runtime === "grok_web_model";
  const isEventActor = isDots || isGrok;
  const isNativeSession = Boolean(actor.external_session_id);
  const accessOnly = isWebModel || isNativeSession;
  const lifecycleActive = accessOnly ? Boolean(actor.enabled) : isRunning;
  const stoppedTerminal = !isNativeSession && !isHeadless && !isRunning;

  const groupState = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? state.groupDoc.state : undefined,
  );
  const openActorEditor = useModalStore((state) => state.openActorEditor);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const settingsOpen = useModalStore((state) => state.modals.settings);
  const canAccessGlobalSettings = useUIStore((state) => state.canAccessGlobalSettings !== false);
  const canInspectBrowserDelivery = useUIStore(
    (state) => state.isWebAdmin === true && !state.webReadOnly,
  );
  const actorBusy = useUIStore(
    (state) => (state.actorBusy[JSON.stringify([groupId, actor.id])] || 0) > 0,
  );
  const isBusy = actorBusy || busy.includes(actor.id);
  const canControl = !readOnly;

  const [eventSnapshot, setEventSnapshot] = useState<{
    groupId: string;
    actorId: string;
    runtime: Actor["runtime"];
    state: DotsActorState | GrokActorState | null;
  } | null>(null);
  const currentActorRef = useRef({ groupId, actorId: actor.id, runtime: actor.runtime });
  currentActorRef.current = { groupId, actorId: actor.id, runtime: actor.runtime };
  const receiveEventState = useCallback(
    (state: DotsActorState | GrokActorState | null) => {
      if (
        currentActorRef.current.groupId !== groupId ||
        currentActorRef.current.actorId !== actor.id ||
        currentActorRef.current.runtime !== actor.runtime
      ) {
        return;
      }
      if (state && (state.group_id !== groupId || state.actor_id !== actor.id)) return;
      setEventSnapshot({ groupId, actorId: actor.id, runtime: actor.runtime, state });
    },
    [groupId, actor.id, actor.runtime],
  );
  const eventVisit =
    eventSnapshot?.groupId === groupId &&
    eventSnapshot.actorId === actor.id &&
    eventSnapshot.runtime === actor.runtime;
  // GrokActorPanel does not read Bot state in a read-only exhibit.
  const canReadEventState = canAccessGlobalSettings && !(isGrok && readOnly);
  const eventState = eventVisit && canReadEventState ? eventSnapshot.state : null;
  const eventStartKey = isNativeSession || eventState?.connected ? "dotsResume" : "dotsEnable";
  // A retired runtime no longer starts; the owner may still run until the user stops it.
  const retired = actor.runtime_retired === true;
  const canStartNewSession =
    !accessOnly && !retired && actorSupportsNewSession(actor.runtime, actor.runtime_mode);

  const fallback = useAgentFallbackSwitch({
    actor,
    groupId,
    isVisible,
    isNativeSession,
    isWebModel,
    locale: i18n?.resolvedLanguage || i18n?.language,
    t,
  });

  const terminal = useAgentTerminalLifecycle({
    actor,
    groupId,
    termEpoch,
    isVisible,
    isRunning,
    isHeadless,
    isBusy,
    fallbackTransitioning: fallback.fallbackTransitioning,
    canControl,
    isSmallScreen,
    workingState,
    onStatusChange,
  });

  const presentation = deriveAgentStatusPresentation({
    actor,
    t,
    groupState,
    isRunning,
    workingState,
    isHeadless,
    isWebModel,
    isDots,
    isEventActor,
    isNativeSession,
    canReadEventState,
    eventState,
    eventVisit,
    startupWaiting,
    fallbackTransitioning: fallback.fallbackTransitioning,
    connectionStatus: terminal.connectionStatus,
    terminalReady: terminal.terminalReady,
    terminalWritable: terminal.terminalWritable,
  });

  const sessionReplacement = actorSessionReplacement(actor);
  const sessionReplacedMark = sessionReplacement ? (
    <SessionReplacedMark
      summary={t("runtimeSessionReplaced", { time: formatFullTime(sessionReplacement.at) })}
      reasons={
        sessionReplacement.reasons.length
          ? t("runtimeSessionReplacedReasons", {
              reasons: sessionReplacement.reasons
                .map((reason) => t(`runtimeSessionReplacedReason.${reason}`))
                .join(t("runtimeSessionReplacedReasonSeparator")),
            })
          : ""
      }
    />
  ) : null;

  const sessionNotice = hasAgentSessionNotice(actor) ? <AgentSessionNotice actor={actor} /> : null;
  const unreadCount = actor.unread_count ?? 0;

  const handleNewSession = () => {
    if (!window.confirm(t("newSessionConfirm"))) return;
    onNewSession();
  };

  return (
    <div className="@container/actor-view flex min-h-0 min-w-0 flex-col h-full">
      <AgentTabHeader
        actor={actor}
        groupId={groupId}
        isDark={isDark}
        isVisible={isVisible}
        compact={compact}
        navigation={navigation}
        onPage={onPage}
        onMaximize={onMaximize}
        onRestoreLayout={onRestoreLayout}
        restoreLayout={restoreLayout}
        rtLabel={presentation.rtInfo?.label}
        runtimeStatusText={presentation.runtimeStatusText}
        runtimeStatusDetail={presentation.runtimeStatusDetail}
        reportedStartupWait={presentation.reportedStartupWait}
        compactStatusText={presentation.compactStatusText}
        compactIdentityTitle={presentation.compactIdentityTitle}
        lcdStatusShape={presentation.lcdStatusShape}
        lcdStatusText={presentation.lcdStatusText}
        sessionReplacedMark={sessionReplacedMark}
        isEventActor={isEventActor}
        isNativeSession={isNativeSession}
        isWebModel={isWebModel}
        isHeadless={isHeadless}
        accessOnly={accessOnly}
        retired={retired}
        canControl={canControl}
        lifecycleActive={lifecycleActive}
        isBusy={isBusy}
        fallbackTransitioning={fallback.fallbackTransitioning}
        fallbackHeaderStatus={fallback.fallbackHeaderStatus}
        fallbackProfileName={fallback.fallbackProfileName}
        fallbackSwitchingText={fallback.fallbackSwitchingText}
        fallbackMenuAction={fallback.fallbackMenuAction}
        terminalReady={terminal.terminalReady}
        terminalWritable={terminal.terminalWritable}
        connectionStatus={terminal.connectionStatus}
        connectionFailed={terminal.connectionFailed}
        canStartNewSession={canStartNewSession}
        dotsConnected={isNativeSession || Boolean(eventState?.connected)}
        unreadCount={unreadCount}
        onFallbackSwitch={(active) => void fallback.handleFallbackSwitch(active)}
        onInterrupt={terminal.sendInterrupt}
        onLaunch={onLaunch}
        onReconnect={terminal.requestReconnect}
        onTakeover={terminal.requestTakeover}
        onNewSession={handleNewSession}
        onRestart={onRelaunch}
        onStop={onQuit}
        onEdit={onEdit}
        onInbox={onInbox}
        onRemove={onRemove}
      />

      <AgentTabStatusBanners
        actor={actor}
        groupId={groupId}
        readOnly={readOnly}
        canControl={canControl}
        isRunning={isRunning}
        fallbackError={fallback.fallbackError}
        autoFallbackErrorMessage={fallback.autoFallbackErrorMessage}
        onClearFallbackError={() => fallback.setFallbackError(null)}
        onDismissAutoError={fallback.setDismissedAutoError}
        onLaunch={onLaunch}
        onFallbackSwitch={(active) => void fallback.handleFallbackSwitch(active)}
      />

      <AgentTabViewport
        actor={actor}
        groupId={groupId}
        isDark={isDark}
        isVisible={isVisible}
        settingsOpen={settingsOpen}
        compact={compact}
        readOnly={readOnly}
        canControl={canControl}
        canAccessGlobalSettings={canAccessGlobalSettings}
        canInspectBrowserDelivery={canInspectBrowserDelivery}
        isNativeSession={isNativeSession}
        isHeadless={isHeadless}
        isWebModel={isWebModel}
        isDots={isDots}
        isGrok={isGrok}
        isRunning={isRunning}
        isBusy={isBusy}
        retired={retired}
        fallbackTransitioning={fallback.fallbackTransitioning}
        fallbackSwitchingText={fallback.fallbackSwitchingText}
        runtimeStatusText={presentation.runtimeStatusText}
        sessionNotice={sessionNotice}
        termRef={terminal.termRef}
        terminalReady={terminal.terminalReady}
        terminalWritable={terminal.terminalWritable}
        connectionStatus={terminal.connectionStatus}
        connectionFailed={terminal.connectionFailed}
        stoppedTerminalLoading={terminal.stoppedTerminalLoading}
        stoppedTerminalOutputText={terminal.stoppedTerminalOutputText}
        hasMaximize={Boolean(onMaximize)}
        onReceiveEventState={receiveEventState}
        onOpenChatGptEditor={() => openActorEditor(actor, "chatgpt")}
        onOpenChatGptConnectorSettings={
          canControl && canAccessGlobalSettings
            ? () =>
                openSettingsTarget({
                  scope: "global",
                  tab: "webModels",
                  webModelProvider: "chatgpt_web",
                  webModelSection: "connector",
                })
            : undefined
        }
        onOpenGrokSettings={
          canControl && canAccessGlobalSettings
            ? () =>
                openSettingsTarget({
                  scope: "global",
                  tab: "webModels",
                  webModelProvider: "grok_web",
                })
            : undefined
        }
        onOpenChatGptLoginSettings={
          canControl && canInspectBrowserDelivery
            ? () =>
                openSettingsTarget({
                  scope: "global",
                  tab: "webModels",
                  webModelProvider: "chatgpt_web",
                  webModelSection: "login",
                })
            : undefined
        }
        onReconnect={terminal.requestReconnect}
        onTakeover={terminal.requestTakeover}
        onLaunch={onLaunch}
      />

      {/* Action Buttons - 网格多窗格与单窗格底部统一展示控制条，紧凑态使用轻薄尺寸。 */}
      {canControl ? (
        <AgentTabActionBar
          actor={actor}
          groupId={groupId}
          compact={compact}
          isSmallScreen={isSmallScreen}
          lifecycleActive={lifecycleActive}
          accessOnly={accessOnly}
          stoppedTerminal={stoppedTerminal}
          retired={retired}
          fallbackTransitioning={fallback.fallbackTransitioning}
          canStartNewSession={canStartNewSession}
          eventStartKey={eventStartKey}
          isBusy={isBusy}
          connectionStatus={terminal.connectionStatus}
          terminalWritable={terminal.terminalWritable}
          unreadCount={unreadCount}
          onQuit={onQuit}
          onInterrupt={terminal.sendInterrupt}
          onRelaunch={onRelaunch}
          onNewSession={handleNewSession}
          onEdit={onEdit}
          onLaunch={onLaunch}
          onInbox={onInbox}
          onRemove={onRemove}
          onStatusChange={onStatusChange}
        />
      ) : null}
    </div>
  );
}
