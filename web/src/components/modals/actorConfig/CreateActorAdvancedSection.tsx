import { useTranslation } from "react-i18next";
import { useGroupStore } from "../../../stores";
import type { RuntimeMode, SupportedRuntime } from "../../../types";
import { formatCapabilityIdInput, parseCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { runtimeSupportsModeSelection } from "../../../utils/runtimeCapabilities";
import { CapabilityPicker } from "../../CapabilityPicker";
import { Textarea } from "../../ui/textarea";
import { AcpRuntimeMode } from "../AcpRuntimeMode";
import { ActorConfigAdvanced } from "../ActorConfigSections";
import { ActorConfigTabs } from "../ActorConfigTabs";
import { RuntimeCommandControl } from "../RuntimeProfileControls";
import {
  AdvancedSubsection,
  ManualMcpSetupNotice,
  ProfileToolsTabPanel,
} from "./ActorConfigSharedPieces";
import type { AdvancedTabId } from "./types";

export function CreateActorAdvancedSection({
  isDark,
  runtime,
  runtimeMode,
  previewRuntime,
  useProfile,
  command,
  defaultCommand,
  useDefaultCommand,
  showRuntimeSetup,
  secretsSetText,
  secretsPlaceholder,
  capabilityAutoloadText,
  capabilitiesPrimed,
  existingActive,
  advancedOpen,
  advancedSummary,
  createAdvancedTabIds,
  activeAdvancedTab,
  busy,
  deepSeekError,
  onOpenChange,
  onSelectTab,
  onChangeRuntimeMode,
  onChangeCommand,
  onChangeUseDefaultCommand,
  onChangeSecretsSetText,
  onChangeCapabilityAutoloadText,
  onSaveAsProfile,
}: {
  isDark: boolean;
  runtime: SupportedRuntime;
  runtimeMode: RuntimeMode;
  previewRuntime: SupportedRuntime | null;
  useProfile: boolean;
  command: string;
  defaultCommand: string;
  useDefaultCommand: boolean;
  showRuntimeSetup: boolean;
  secretsSetText: string;
  secretsPlaceholder: string;
  capabilityAutoloadText: string;
  capabilitiesPrimed: boolean;
  existingActive: boolean;
  advancedOpen: boolean;
  advancedSummary: string;
  createAdvancedTabIds: AdvancedTabId[];
  activeAdvancedTab: AdvancedTabId | undefined;
  busy: string;
  deepSeekError: string;
  onOpenChange: (open: boolean) => void;
  onSelectTab: (id: string) => void;
  onChangeRuntimeMode: (mode: RuntimeMode) => void;
  onChangeCommand: (command: string) => void;
  onChangeUseDefaultCommand: (value: boolean) => void;
  onChangeSecretsSetText: (value: string) => void;
  onChangeCapabilityAutoloadText: (value: string) => void;
  onSaveAsProfile: () => void;
}) {
  const { t } = useTranslation("actors");
  const runtimes = useGroupStore((s) => s.runtimes);
  return (
    <ActorConfigAdvanced
      title={t("sectionAdvanced")}
      summary={advancedSummary}
      open={advancedOpen}
      onOpenChange={onOpenChange}
    >
      <ActorConfigTabs
        ariaLabel={t("sectionAdvanced")}
        activeId={activeAdvancedTab || ""}
        onChange={onSelectTab}
        tabs={[
          ...(createAdvancedTabIds.includes("launch")
            ? [
                {
                  id: "launch",
                  label: t("launchSection"),
                  panel: (
                    <div className="space-y-5">
                      {!useProfile && runtimeSupportsModeSelection(runtime, runtimes) ? (
                        <AcpRuntimeMode
                          runtime={runtime}
                          value={runtimeMode}
                          onChange={onChangeRuntimeMode}
                          disabled={busy === "actor-add"}
                        />
                      ) : null}
                      {runtime !== "custom" ? (
                        <AdvancedSubsection title={t("commandSection")}>
                          <RuntimeCommandControl
                            runtime={runtime}
                            command={command}
                            defaultCommand={defaultCommand}
                            useDefaultCommand={useDefaultCommand}
                            disabled={busy === "actor-add"}
                            onCommandChange={onChangeCommand}
                            onUseDefaultCommandChange={onChangeUseDefaultCommand}
                          />
                        </AdvancedSubsection>
                      ) : null}
                      {showRuntimeSetup ? (
                        <AdvancedSubsection title={t("runtimeSetupSection")}>
                          <ManualMcpSetupNotice />
                        </AdvancedSubsection>
                      ) : null}
                      <AdvancedSubsection title={t("secretsSection")}>
                        <div>
                          <label className="block text-xs font-medium mb-2 text-[var(--color-text-muted)]">
                            {t("secretsWriteOnly")}
                          </label>
                          <Textarea
                            className="min-h-[96px] font-mono"
                            value={secretsSetText}
                            onChange={(e) => onChangeSecretsSetText(e.target.value)}
                            placeholder={secretsPlaceholder}
                            disabled={busy === "actor-add"}
                          />
                          <div className="text-[10px] mt-1.5 text-[var(--color-text-muted)]">
                            {t("secretsStoredLocally").replace(/<1>|<\/1>/g, "")}
                          </div>
                          <div className="text-[10px] mt-1 text-[var(--color-text-muted)]">
                            {t("secretsFormat").replace(/<1>|<\/1>|<2>|<\/2>/g, "")}
                          </div>
                        </div>
                      </AdvancedSubsection>
                    </div>
                  ),
                },
              ]
            : []),
          ...(previewRuntime
            ? [
                {
                  id: "capabilities",
                  label: t("capabilitiesSection"),
                  panel: (
                    <CapabilityPicker
                      isDark={isDark}
                      value={parseCapabilityIdInput(capabilityAutoloadText)}
                      onChange={(next) =>
                        onChangeCapabilityAutoloadText(formatCapabilityIdInput(next))
                      }
                      disabled={busy === "actor-add"}
                      active={
                        capabilitiesPrimed ||
                        (!existingActive && advancedOpen && activeAdvancedTab === "capabilities")
                      }
                      label={t("autoloadCapabilities")}
                      hint={t("autoloadCapabilitiesHint")}
                    />
                  ),
                },
              ]
            : []),
          ...(!useProfile && runtime !== "acp_plugin"
            ? [
                {
                  id: "profile",
                  label: t("profileToolsSection"),
                  panel: (
                    <ProfileToolsTabPanel
                      runtime={runtime}
                      saving={busy === "actor-profile-save"}
                      disabled={
                        busy === "actor-profile-save" ||
                        busy === "actor-add" ||
                        Boolean(deepSeekError)
                      }
                      onSaveAsProfile={onSaveAsProfile}
                    />
                  ),
                },
              ]
            : []),
        ]}
      />
    </ActorConfigAdvanced>
  );
}
