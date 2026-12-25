import type { ReactNode } from "react";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { ChetWorkspace } from "./ChetWorkspace";
import { FurtherChet } from "./FurtherChet";

/**
 * Main-area host for all Chets: keeps the default Chet and every added Chet mounted
 * for status syncing and sidebar menu actions, while rendering only the active workspace.
 */
export function ChetWorkspaceHost({
  voice,
  visible,
  isDark,
  isSmallScreen,
  onOpenSidebar,
  chetAttention,
  voiceMenuKey,
  voiceStatusBar,
  onOpenGroupTerminal,
}: {
  voice: CodexVoiceShellState;
  visible: boolean;
  isDark: boolean;
  isSmallScreen: boolean;
  onOpenSidebar: () => void;
  chetAttention?: boolean;
  voiceMenuKey?: ReactNode;
  voiceStatusBar?: ReactNode;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
}) {
  if (!voice?.analystSettings || !Array.isArray(voice.furtherChets)) return null;
  return (
    <>
      <ChetWorkspace
        isActive={visible && voice.detailsOpen}
        isDark={isDark}
        isSmallScreen={isSmallScreen}
        controller={voice.controller}
        chet={voice.chet}
        settingsForm={voice.analystSettings}
        onSettingsActiveChange={voice.setAnalystSettingsActive}
        attachedGroupContext={voice.attachedGroupContext}
        onDismissGroupContext={voice.dismissGroupContext}
        onOpenSidebar={onOpenSidebar}
        chetAttention={chetAttention}
        voiceMenuKey={voiceMenuKey}
        voiceStatusBar={voiceStatusBar}
        onLeave={() => voice.closeDetails()}
        onOpenSource={voice.openSourceMessage}
        onOpenGroupTerminal={onOpenGroupTerminal}
      />
      {voice.furtherChets.map((chet) => (
        <FurtherChet
          key={chet.id}
          chet={chet}
          voice={voice}
          isOpen={visible && voice.openFurtherId === chet.id}
          isDark={isDark}
          isSmallScreen={isSmallScreen}
          onOpenSidebar={onOpenSidebar}
          chetAttention={chetAttention}
          voiceMenuKey={voiceMenuKey}
          voiceStatusBar={voiceStatusBar}
          onOpenGroupTerminal={onOpenGroupTerminal}
        />
      ))}
    </>
  );
}
