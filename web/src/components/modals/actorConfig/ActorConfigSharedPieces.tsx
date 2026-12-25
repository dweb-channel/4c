import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { isWebModelRuntime } from "../../../types";
import { BASIC_MCP_CONFIG_SNIPPET } from "../../../utils/mcpConfigSnippets";
import { Button } from "../../ui/button";
import { SettingsNotice } from "../settings/SettingsKit";

export function AdvancedSubsection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="min-w-0">
      <h4 className="mb-2 text-xs font-semibold uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
        {title}
      </h4>
      {children}
    </section>
  );
}

export function WebModelRuntimeNotice({ runtime }: { runtime: string }) {
  const { t } = useTranslation("actors");
  return (
    <SettingsNotice>
      <div className="font-medium">
        {runtime === "grok_web_model"
          ? "Grok Bot Web Model"
          : runtime === "chatgpt_dots"
            ? "ChatGPT Dots"
            : t("webModelActorBoundConnectorTitle", { defaultValue: "ChatGPT Web Model" })}
      </div>
      <div className="mt-1">
        {runtime === "grok_web_model"
          ? t("settings:grokActor.hint")
          : runtime === "chatgpt_dots"
            ? t("settings:dotsActor.createHint")
            : t("webModelActorBoundConnectorHint", {
                defaultValue:
                  "Use shared login and one connector in global Web Model settings. After saving this Actor, pair its own conversation below.",
              })}
      </div>
    </SettingsNotice>
  );
}

export function ManualMcpSetupNotice() {
  const { t } = useTranslation("actors");
  return (
    <SettingsNotice tone="warning">
      <div className="font-medium">{t("manualMcpRequired")}</div>
      <div className="mt-1">
        {t("configureMcpStdio")}{" "}
        <code className="rounded px-1" data-settings-code>
          cccc
        </code>{" "}
        {t("thatRuns")}{" "}
        <code className="rounded px-1" data-settings-code>
          cccc mcp
        </code>
        .
      </div>
      <pre className="mt-1.5 overflow-x-auto rounded p-2 text-xs whitespace-pre" data-settings-code>
        <code>{BASIC_MCP_CONFIG_SNIPPET}</code>
      </pre>
      <div className="mt-1">{t("restartAfterConfig")}</div>
    </SettingsNotice>
  );
}

/** 新建与编辑弹窗共用的「保存到智能体配置 Profile」工具栏。 */
export function ProfileToolsTabPanel({
  runtime,
  saving,
  disabled,
  onSaveAsProfile,
}: {
  runtime: string;
  saving: boolean;
  disabled: boolean;
  onSaveAsProfile: () => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <div className="flex flex-wrap gap-3">
      {isWebModelRuntime(runtime) && (
        <p className="w-full text-sm text-[var(--color-text-secondary)]">
          {t("webModelProfileHint")}
        </p>
      )}
      <Button type="button" variant="secondary" onClick={onSaveAsProfile} disabled={disabled}>
        {saving ? t("savingProfile") : t("addToActorProfiles")}
      </Button>
    </div>
  );
}
