import { useEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { CodexVoiceAnalystSettingsFields } from "./CodexVoiceAnalystSettings";
import { CodexVoiceAudioSettings } from "./CodexVoiceAudioSettings";
import { CodexVoicePreferenceFields } from "./CodexVoicePreferenceFields";
import { useVoicePreferences } from "./useVoicePreferences";
import { PillTabs } from "../../components/ui/pill-tabs";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

type SettingsSection = "audio" | "notifications" | "analyst";
type Props = {
  active: boolean;
  analystRequest?: number;
  initialFocusRef?: RefObject<HTMLElement | null>;
  controller: CodexVoiceSessionController;
  analystSettings: import("./useCodexVoiceShell").CodexVoiceShellState["analystSettings"];
  onAnalystSettingsActive: (active: boolean) => void;
  onProfileEditingChange?: (editing: boolean) => void;
};

// The shared editor uses the existing call controller. Analyst drafts live
// above the settings surface and survive closing or changing settings tabs.
export function CodexVoiceSettingsPanel({
  active,
  analystRequest = 0,
  initialFocusRef,
  controller,
  analystSettings,
  onAnalystSettingsActive,
  onProfileEditingChange,
}: Props) {
  const { t } = useTranslation("modals");
  const [section, setSection] = useState<SettingsSection>("audio");
  const preferences = useVoicePreferences(active);
  const consumedAnalystRequest = useRef(0);
  useEffect(() => {
    if (!active || !analystRequest || consumedAnalystRequest.current === analystRequest) return;
    consumedAnalystRequest.current = analystRequest;
    setSection("analyst");
    const frame = requestAnimationFrame(() => {
      const tab = document.getElementById("codex-voice-settings-tab-analyst");
      if (tab instanceof HTMLElement && initialFocusRef) initialFocusRef.current = tab;
      tab?.scrollIntoView({ block: "nearest" });
      tab?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [active, analystRequest, initialFocusRef]);
  useEffect(() => {
    onAnalystSettingsActive(active && section === "analyst");
    return () => onAnalystSettingsActive(false);
  }, [active, section, onAnalystSettingsActive]);
  return (
    <section className="@container/voice-settings min-w-0" data-codex-voice-settings-panel="true">
      <PillTabs
        ariaLabel={t("codexVoiceSettings")}
        idBase="codex-voice-settings"
        value={section}
        onChange={setSection}
        items={[
          {
            id: "audio",
            label: t("codexVoiceSettingsVoiceAudio"),
            panelClassName: "space-y-5",
            content: (
              <>
                <CodexVoiceAudioSettings controller={controller} />
                <CodexVoicePreferenceFields preferences={preferences} section="audio" />
              </>
            ),
          },
          {
            id: "notifications",
            label: t("voicePreferences.notifications"),
            content: (
              <CodexVoicePreferenceFields preferences={preferences} section="notifications" />
            ),
          },
          {
            id: "analyst",
            label: t("chet.runtime"),
            content: (
              <CodexVoiceAnalystSettingsFields
                form={analystSettings}
                controller={controller}
                onProfileEditingChange={onProfileEditingChange}
              />
            ),
          },
        ]}
      />
    </section>
  );
}
