import { useTranslation } from "react-i18next";
import type { ActorAvatarBadge, SupportedRuntime } from "../../../types";
import { ActorAvatarField } from "../../ActorAvatarField";
import { Button } from "../../ui/button";
import { Input } from "../../ui/input";
import { MODE_CHOICE_GROUP_CLASS, modeChoiceProps } from "../modeChoice";

export function CreateActorIdentitySection({
  previewTitle,
  avatarPreviewUrl,
  previewRuntime,
  isDark,
  disabled,
  resetDisabled,
  actorId,
  suggestedActorId,
  role,
  hasForeman,
  onSelectFile,
  onDraftBadgeChange,
  onResetAvatar,
  onChangeActorId,
  onChangeRole,
}: {
  previewTitle: string;
  avatarPreviewUrl: string | null;
  previewRuntime: SupportedRuntime | null;
  isDark: boolean;
  disabled: boolean;
  resetDisabled: boolean;
  actorId: string;
  suggestedActorId: string;
  role: "peer" | "foreman";
  hasForeman: boolean;
  onSelectFile: (file: File | null) => void;
  onDraftBadgeChange: (badge: ActorAvatarBadge | null, invalid: boolean) => void;
  onResetAvatar: () => void;
  onChangeActorId: (id: string) => void;
  onChangeRole: (role: "peer" | "foreman") => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <div className="min-w-0">
      <ActorAvatarField
        label={null}
        mode="create"
        actorId={previewTitle}
        avatarUrl={undefined}
        previewUrl={avatarPreviewUrl}
        runtime={previewRuntime}
        title={previewTitle}
        isDark={isDark}
        sizeClassName="h-10 w-10"
        disabled={disabled}
        resetDisabled={resetDisabled}
        onSelectFile={onSelectFile}
        onDraftBadgeChange={onDraftBadgeChange}
        onReset={onResetAvatar}
        aside={
          <div className="min-w-0">
            <div className="flex min-w-0 flex-col gap-2.5 sm:flex-row sm:items-end">
              <div className="min-w-0 flex-1">
                <label className="mb-1.5 block text-xs font-medium text-[var(--color-text-muted)]">
                  {t("agentId", { defaultValue: "Agent ID" })}
                </label>
                <Input
                  value={actorId}
                  onChange={(e) => onChangeActorId(e.target.value)}
                  placeholder={suggestedActorId}
                  disabled={disabled}
                />
              </div>
              <div className="shrink-0">
                <label className="mb-1.5 block text-xs font-medium text-[var(--color-text-muted)]">
                  {t("agentRole", { defaultValue: "Agent role" })}
                </label>
                <div className={`${MODE_CHOICE_GROUP_CLASS} grid-cols-2`}>
                  <Button
                    type="button"
                    variant="outline"
                    {...modeChoiceProps(role === "peer")}
                    onClick={() => onChangeRole("peer")}
                    disabled={disabled}
                  >
                    {t("peerRole")}
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    {...modeChoiceProps(role === "foreman")}
                    onClick={() => onChangeRole("foreman")}
                    disabled={disabled || hasForeman}
                    title={
                      hasForeman
                        ? t("foremanAlreadyConfigured", {
                            defaultValue: "Foreman already configured",
                          })
                        : undefined
                    }
                  >
                    {t("foremanRole")}
                  </Button>
                </div>
              </div>
            </div>
            {!hasForeman ? (
              <div className="mt-1.5 text-xs text-[var(--color-text-muted)]">
                {t("firstAgentForeman")}
              </div>
            ) : null}
          </div>
        }
      />
    </div>
  );
}
