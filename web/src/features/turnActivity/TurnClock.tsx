import { useLayoutEffect, useState, type ReactNode } from "react";
import { LiveElapsedTimer, type LiveElapsedTimerProps } from "../../components/LiveElapsedTimer";
import type { InlineLiveActorTurn } from "../../pages/chat/inlineLiveTurnModel";
import { createScope, type Scope, TurnContext, useLastActivity } from "./liveActivity";

export function LiveTurnScope({ groupId, turns, stop, children }: Scope & { children: ReactNode }) {
  const [store] = useState(createScope);
  useLayoutEffect(() => {
    store.setState({ groupId, turns, stop });
  }, [groupId, turns, stop, store]);
  return <TurnContext.Provider value={store}>{children}</TurnContext.Provider>;
}

export function TurnClock({
  turn,
  ...props
}: LiveElapsedTimerProps & { turn: InlineLiveActorTurn }) {
  const activityAtMs = useLastActivity(turn);
  const tool = turn.activeTool;
  const waitingOnTimer =
    !!tool && /^(?:run\s+)?schedule(?:\s|$)/i.test((tool.toolName || tool.summary).trim());
  const waitingOnTool = !!tool && !waitingOnTimer;
  return (
    <LiveElapsedTimer
      {...props}
      activityAtMs={activityAtMs}
      waitingOnTimer={waitingOnTimer}
      waitingOnTool={waitingOnTool}
    />
  );
}
