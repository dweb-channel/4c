import { useEffect, type ReactNode } from "react";
import type { FurtherChet as Chet } from "../../services/api/chets";
import { useChetsStore } from "../../stores/useChetsStore";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { ChetWorkspace } from "./ChetWorkspace";
import { chetDim } from "./chetLifecycle";
import { ChetScopeContext } from "./chetScope";
import { useChetAttention } from "./useChetAttention";
import { useChetSession } from "./useChetSession";

/** Admin-created Chet: stays mounted to sync status and sidebar controls, rendering in the main workspace when active. */
export function FurtherChet({
  chet: further,
  voice,
  isOpen,
  isDark,
  isSmallScreen,
  onOpenSidebar,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onOpenGroupTerminal,
}: {
  chet: Chet;
  voice: CodexVoiceShellState;
  isOpen: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  voiceMenuKey?: ReactNode;
  voiceStatusBar?: ReactNode;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
}) {
  const {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    attachedGroupContext,
    dismissGroupContext,
  } = useChetSession({ enabled: true, open: isOpen, further });
  const report = useChetsStore((state) => state.report);
  const attention = useChetAttention(
    controller,
    Boolean(chet.status?.start_problem || chet.status?.restart_required),
    false,
  );
  // Deleted in another browser: the list drops it here, and with it this workspace.
  const refresh = useChetsStore((state) => state.refresh);
  const { statusError } = chet;
  useEffect(() => {
    if (statusError?.code === "chet_not_found") void refresh();
  }, [refresh, statusError]);
  const working = chet.working || controller.analystWorking;
  const dim = chetDim(chet.lifecycle);
  const { unread } = chet;
  const { id } = further;
  useEffect(
    () => report(id, { working, attention, unread, dim }),
    [attention, dim, id, report, unread, working],
  );
  return (
    <ChetScopeContext.Provider value={further}>
      <ChetWorkspace
        isActive={isOpen}
        isDark={isDark}
        isSmallScreen={isSmallScreen}
        controller={controller}
        chet={chet}
        settingsForm={analystSettings}
        onSettingsActiveChange={setAnalystSettingsActive}
        attachedGroupContext={attachedGroupContext}
        onDismissGroupContext={dismissGroupContext}
        onOpenSidebar={onOpenSidebar}
        chetAttention={chetAttention}
        voiceMenuKey={voiceMenuKey}
        voiceStatusBar={voiceStatusBar}
        onLeave={() => voice.closeDetails()}
        onOpenSource={voice.openSourceMessage}
        onOpenGroupTerminal={onOpenGroupTerminal}
      />
    </ChetScopeContext.Provider>
  );
}
