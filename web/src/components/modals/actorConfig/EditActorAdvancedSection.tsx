import { useTranslation } from "react-i18next";
import { useGroupStore } from "../../../stores";
import { isWebModelRuntime, type RuntimeMode } from "../../../types";
import { formatCapabilityIdInput } from "../../../utils/capabilityAutoload";
import { runtimeSupportsModeSelection } from "../../../utils/runtimeCapabilities";
import { CapabilityPicker } from "../../CapabilityPicker";
import { Input } from "../../ui/input";
import { AcpRuntimeMode } from "../AcpRuntimeMode";
import { ActorConfigAdvanced } from "../ActorConfigSections";
import { ActorConfigTabs } from "../ActorConfigTabs";
import { ActorSecretManager } from "../ActorSecretManager";
import type { ActorSecretChanges } from "../actorSecretManagerModel";
import { DeepSeekCommandDetails } from "../DeepSeekConnectionFields";
import {
  AdvancedSubsection,
  ManualMcpSetupNotice,
  ProfileToolsTabPanel,
} from "./ActorConfigSharedPieces";
import type { AdvancedTabId, ConfigMode } from "./types";

export function EditActorAdvancedSection({
  isDark,
  runtime,
  runtimeMode,
  editMode,
  command,
  defaultCommand,
  showRuntimeSetup,
  linked,
  pendingConvertToCustom,
  showProfileToCustomSecretsHint,
  secretKeys,
  secretMasks,
  secretChanges,
  secretsBusy,
  secretsRefreshing,
  secretKeysLoadFailed,
  capabilityAutoload,
  capabilitiesPrimed,
  advancedOpen,
  advancedSummary,
  editAdvancedTabIds,
  activeAdvancedTab,
  busy,
  onOpenChange,
  onSelectTab,
  onChangeRuntimeMode,
  onChangeCommand,
  onRefreshSecrets,
  onChangeSecrets,
  onSecretDraftOpenChange,
  onChangeCapabilityAutoloadText,
  onSaveAsProfile,
}: {
  isDark: boolean;
  runtime: string;
  runtimeMode: RuntimeMode;
  editMode: ConfigMode;
  command: string;
  defaultCommand: string;
  showRuntimeSetup: boolean;
  linked: boolean;
  pendingConvertToCustom: boolean;
  showProfileToCustomSecretsHint: boolean;
  secretKeys: string[];
  secretMasks: Record<string, string>;
  secretChanges: ActorSecretChanges;
  secretsBusy: boolean;
  secretsRefreshing: boolean;
  secretKeysLoadFailed: boolean;
  capabilityAutoload: string[];
  capabilitiesPrimed: boolean;
  advancedOpen: boolean;
  advancedSummary: string;
  editAdvancedTabIds: AdvancedTabId[];
  activeAdvancedTab: AdvancedTabId;
  busy: string;
  onOpenChange: (open: boolean) => void;
  onSelectTab: (id: string) => void;
  onChangeRuntimeMode: (mode: RuntimeMode) => void;
  onChangeCommand: (command: string) => void;
  onRefreshSecrets: () => void;
  onChangeSecrets: (changes: ActorSecretChanges) => void;
  onSecretDraftOpenChange: (open: boolean) => void;
  onChangeCapabilityAutoloadText: (value: string) => void;
  onSaveAsProfile: () => void;
}) {
  const { t } = useTranslation("actors");
  const runtimes = useGroupStore((s) => s.runtimes);
  return (
    <ActorConfigAdvanced
      title={t("sectionAdvanced", "Advanced")}
      summary={advancedSummary}
      open={advancedOpen}
      onOpenChange={onOpenChange}
    >
      <ActorConfigTabs
        ariaLabel={t("sectionAdvanced", "Advanced")}
        activeId={activeAdvancedTab}
        onChange={onSelectTab}
        tabs={[
          ...(editAdvancedTabIds.includes("launch")
            ? [
                {
                  id: "launch",
                  label: t("launchSection"),
                  panel: (
                    <div className="space-y-5">
                      {editMode === "custom" && runtimeSupportsModeSelection(runtime, runtimes) ? (
                        <AcpRuntimeMode
                          runtime={runtime}
                          value={runtimeMode}
                          onChange={onChangeRuntimeMode}
                          disabled={busy === "actor-update"}
                        />
                      ) : null}
                      {runtime !== "custom" && !isWebModelRuntime(runtime) ? (
                        <AdvancedSubsection title={t("commandSection")}>
                          <DeepSeekCommandDetails runtime={runtime}>
                            <div>
                              <label className="block text-xs font-medium mb-1.5 text-[var(--color-text-muted)]">
                                {t("command")}
                              </label>
                              <Input
                                className="font-mono"
                                value={command}
                                onChange={(e) => onChangeCommand(e.target.value)}
                                placeholder={defaultCommand || t("enterCommand")}
                              />
                              {defaultCommand.trim() ? (
                                <div className="text-[10px] mt-1.5 text-[var(--color-text-muted)]">
                                  {t("default")}{" "}
                                  <code className="px-1 rounded bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]">
                                    {defaultCommand}
                                  </code>
                                </div>
                              ) : null}
                            </div>
                          </DeepSeekCommandDetails>
                        </AdvancedSubsection>
                      ) : null}
                      {showRuntimeSetup ? (
                        <AdvancedSubsection title={t("runtimeSetupSection", "Connection setup")}>
                          <ManualMcpSetupNotice />
                        </AdvancedSubsection>
                      ) : null}
                      <AdvancedSubsection title={t("secretsSection", "Environment variables")}>
                        {linked && pendingConvertToCustom && showProfileToCustomSecretsHint ? (
                          <p className="mb-3 text-xs text-[var(--color-text-muted)]">
                            {t("runtimeSwitch.profileToCustomSecrets")}
                          </p>
                        ) : null}
                        <ActorSecretManager
                          keys={secretKeys}
                          masks={secretMasks}
                          changes={secretChanges}
                          loading={secretsRefreshing}
                          keysLoadFailed={secretKeysLoadFailed}
                          disabled={secretsBusy || secretsRefreshing || busy === "actor-update"}
                          onRefresh={onRefreshSecrets}
                          onChangesChange={onChangeSecrets}
                          onDraftOpenChange={onSecretDraftOpenChange}
                        />
                      </AdvancedSubsection>
                    </div>
                  ),
                },
              ]
            : []),
          {
            id: "capabilities",
            label: t("capabilitiesSection", "Capabilities"),
            panel: (
              <CapabilityPicker
                isDark={isDark}
                value={capabilityAutoload}
                onChange={(next) => onChangeCapabilityAutoloadText(formatCapabilityIdInput(next))}
                disabled={busy === "actor-update"}
                active={
                  capabilitiesPrimed || (advancedOpen && activeAdvancedTab === "capabilities")
                }
                label={t("autoloadCapabilities")}
                hint={t("autoloadCapabilitiesHint")}
              />
            ),
          },
          ...(editMode === "custom" && runtime !== "acp_plugin"
            ? [
                {
                  id: "profile",
                  label: t("profileToolsSection", "Profile tools"),
                  panel: (
                    <ProfileToolsTabPanel
                      runtime={runtime}
                      saving={busy === "actor-profile-save"}
                      disabled={busy === "actor-profile-save" || busy === "actor-update"}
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
