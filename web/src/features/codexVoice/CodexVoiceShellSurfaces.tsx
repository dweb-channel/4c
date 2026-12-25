import type { ReactElement } from "react";
import { useModalStore } from "../../stores";
import { chetDim } from "../chet/chetLifecycle";
import type { CodexVoiceShellState } from "./useCodexVoiceShell";
import { VoiceCallPanel } from "./VoiceCallPanel";

/** Audio playback element and mobile realtime voice sheet (Chet lives in the main workspace). */
export function CodexVoiceOverlays({
  voice,
  isDark,
  isSmallScreen,
}: {
  voice: CodexVoiceShellState;
  isDark: boolean;
  isSmallScreen: boolean;
}) {
  return (
    <>
      <audio ref={voice.controller.audioRef} autoPlay playsInline className="hidden" />
      {isSmallScreen ? (
        <CodexVoiceCallSurface voice={voice} isDark={isDark} presentation="sheet" />
      ) : null}
    </>
  );
}

export function CodexVoiceCallSurface({
  voice,
  isDark,
  presentation,
  children,
}: {
  voice: CodexVoiceShellState;
  isDark: boolean;
  presentation: "anchored" | "sheet";
  children?: ReactElement;
}) {
  const settingsOpen = useModalStore((state) => state.modals.settings);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  return (
    <VoiceCallPanel
      open={voice.callPanelOpen && !settingsOpen}
      onClose={voice.closeCallPanel}
      controller={voice.controller}
      presentation={presentation}
      isDark={isDark}
      chetDim={chetDim(voice.chet.lifecycle)}
      onStart={() => {
        if (!voice.controller.isEngaged) void voice.controller.start();
      }}
      onOpenMessage={voice.openCallMessage}
      onOpenSource={voice.openSourceMessage}
      onOpenChet={() => voice.openDetails()}
      onOpenVoiceSettings={() =>
        openSettingsTarget({ scope: "global", tab: "voice", voiceSection: "realtime" })
      }
    >
      {children}
    </VoiceCallPanel>
  );
}
