import type { RefObject } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../ui/button";
import { Input } from "../../ui/input";
import { DotsActorPanel } from "../../webModel/DotsActorPanel";
import { GrokActorSetup } from "../../webModel/GrokActorSetup";
import { WebModelActorSetup } from "../../webModel/WebModelActorSetup";

export function StagingGrokUrlField({
  value,
  disabled,
  onChange,
  onOpenSharedSettings,
}: {
  value: string;
  disabled: boolean;
  onChange: (value: string) => void;
  onOpenSharedSettings: () => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <div className="space-y-2">
      <label className="block text-sm" htmlFor="edit-grok-bot-url">
        {t("settings:grokActor.url")}
      </label>
      <Input
        id="edit-grok-bot-url"
        type="url"
        required
        value={value}
        onChange={(e) => onChange(e.target.value)}
        disabled={disabled}
        placeholder="https://grok.com/bot/…"
        aria-describedby="edit-grok-bot-url-hint"
      />
      <p id="edit-grok-bot-url-hint" className="text-xs text-[var(--color-text-muted)]">
        {t("settings:grokActor.runtimeSaveHint")}
      </p>
      <Button type="button" variant="outline" onClick={onOpenSharedSettings}>
        {t("settings:grokActor.shared")}
      </Button>
    </div>
  );
}

export function EditWebModelConversationSection({
  conversationRef,
  conversationRuntime,
  groupId,
  actorId,
  isDark,
  isVisible,
  isRunning,
  canAccessGlobalSettings,
  saving,
  grokBotUrl,
  onOpenSharedSettings,
  onGrokDraftChange,
  onEnabledChange,
  onUnresolvedChange,
  onBusyChange,
}: {
  conversationRef: RefObject<HTMLDivElement | null>;
  conversationRuntime: string;
  groupId: string;
  actorId: string;
  isDark: boolean;
  isVisible: boolean;
  isRunning: boolean;
  canAccessGlobalSettings: boolean;
  saving: boolean;
  grokBotUrl: string | undefined;
  onOpenSharedSettings: () => void;
  onGrokDraftChange: (value: string | undefined) => void;
  onEnabledChange: (enabled: boolean | undefined) => void;
  onUnresolvedChange: (unresolved: boolean) => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <div
      ref={conversationRef}
      tabIndex={-1}
      className="scroll-mt-4 outline-none"
      aria-label={t(
        conversationRuntime === "grok_web_model"
          ? "settings:grokActor.title"
          : conversationRuntime === "chatgpt_dots"
            ? "settings:dotsActor.title"
            : "settings:webModelActor.title",
      )}
    >
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        {t("settings:webModelActor.immediateHint")}
      </p>
      {conversationRuntime === "chatgpt_dots" ? (
        <DotsActorPanel
          key={`${groupId}/${actorId}/dots`}
          groupId={groupId}
          actorId={actorId}
          isVisible={isVisible}
          isRunning={isRunning}
          canAccessConnection={canAccessGlobalSettings}
          setup
          onOpenSharedSettings={onOpenSharedSettings}
          onBusyChange={onBusyChange}
          saving={saving}
        />
      ) : conversationRuntime === "grok_web_model" ? (
        <GrokActorSetup
          key={`${groupId}/${actorId}/grok`}
          canAccessConnection={canAccessGlobalSettings}
          groupId={groupId}
          actorId={actorId}
          isDark={isDark}
          isVisible={isVisible}
          onOpenSharedSettings={onOpenSharedSettings}
          draftUrl={grokBotUrl}
          onDraftChange={onGrokDraftChange}
          onEnabledChange={onEnabledChange}
          onUnresolvedChange={onUnresolvedChange}
          onBusyChange={onBusyChange}
          saving={saving}
        />
      ) : (
        <WebModelActorSetup
          key={`${groupId}/${actorId}`}
          groupId={groupId}
          actorId={actorId}
          isDark={isDark}
          isVisible={isVisible}
          canAccessConnection={canAccessGlobalSettings}
          onOpenSharedSettings={onOpenSharedSettings}
          onBusyChange={onBusyChange}
          saving={saving}
        />
      )}
    </div>
  );
}
