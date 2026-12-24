import { useEffect } from "react";
import { CodexVoiceAnalystModal } from "../../components/modals/CodexVoiceAnalystModal";
import type { FurtherChet as Chet } from "../../services/api/chets";
import { useChetsStore } from "../../stores/useChetsStore";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { chetDim } from "./chetLifecycle";
import { ChetScopeContext } from "./chetScope";
import { useChetAttention } from "./useChetAttention";
import { useChetSession } from "./useChetSession";

/** One of the Chets the user added: its session on this page, and the panel when it is open. */
export function FurtherChet({
  chet: further,
  voice,
  isOpen,
  isDark,
  isSmallScreen,
  onOpenGroupTerminal,
}: {
  chet: Chet;
  voice: CodexVoiceShellState;
  isOpen: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
}) {
  const { controller, analystSettings, setAnalystSettingsActive, chet } = useChetSession({
    enabled: true,
    open: isOpen,
    further,
  });
  const report = useChetsStore((state) => state.report);
  const attention = useChetAttention(
    controller,
    Boolean(chet.status?.start_problem || chet.status?.restart_required),
    false,
  );
  // Deleted in another browser: the list drops it here, and with it this panel.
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
      <CodexVoiceAnalystModal
        isOpen={isOpen}
        isDark={isDark}
        isSmallScreen={isSmallScreen}
        controller={controller}
        chet={chet}
        settingsForm={analystSettings}
        onSettingsActiveChange={setAnalystSettingsActive}
        voice={voice}
        onClose={voice.closeDetails}
        onOpenSource={voice.openSourceMessage}
        onOpenGroupTerminal={onOpenGroupTerminal}
      />
    </ChetScopeContext.Provider>
  );
}
