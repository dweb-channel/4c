import { useTranslation } from "react-i18next";
import type {
  Actor,
  ActorAvatarBadge,
  ActorAvatarBadgeColor,
  SupportedRuntime,
} from "../../../types";
import { ActorAvatarField } from "../../ActorAvatarField";
import { Button } from "../../ui/button";
import { Input } from "../../ui/input";
import { groupRoleBadgeClass, normalizeGroupRole } from "./actorConfigHelpers";

export function EditActorIdentitySection({
  actorId,
  avatarUrl,
  avatarBadge,
  hasCustomAvatar,
  runtime,
  title,
  isDark,
  groupRole,
  savedActor,
  busy,
  avatarBusy,
  switchPending,
  setForemanBlockedReason,
  onChangeTitle,
  onSelectFile,
  onApplyBadge,
  onDraftBadgeChange,
  onResetAvatar,
  onSetForeman,
  onError,
}: {
  actorId: string;
  avatarUrl?: string | null;
  avatarBadge?: ActorAvatarBadge | null;
  hasCustomAvatar: boolean;
  runtime: SupportedRuntime;
  title: string;
  isDark: boolean;
  groupRole?: "foreman" | "peer" | string;
  savedActor?: Actor;
  busy: string;
  avatarBusy: "" | "upload" | "badge" | "clear";
  switchPending: boolean;
  setForemanBlockedReason?: string;
  onChangeTitle: (title: string) => void;
  onSelectFile: (file: File | null) => void;
  onApplyBadge: (payload: { initials: string; color: ActorAvatarBadgeColor }) => void;
  onDraftBadgeChange: (badge: ActorAvatarBadge | null, invalid: boolean) => void;
  onResetAvatar: () => void;
  onSetForeman?: () => Promise<void>;
  onError: (message: string) => void;
}) {
  const { t } = useTranslation("actors");
  const normalizedGroupRole = normalizeGroupRole(groupRole);
  const groupRoleLabel =
    normalizedGroupRole === "foreman"
      ? t("groupRoleForeman", { defaultValue: "Foreman" })
      : t("groupRolePeer", { defaultValue: "Peer" });
  const setForemanBlocked = Boolean(setForemanBlockedReason) || busy === "actor-update";

  return (
    <div className="min-w-0">
      <ActorAvatarField
        label={null}
        mode="edit"
        actorId={actorId}
        avatarUrl={avatarUrl}
        avatarBadge={avatarBadge}
        runtime={runtime}
        title={title || actorId}
        isDark={isDark}
        sizeClassName="h-10 w-10"
        disabled={busy === "actor-update" || avatarBusy !== "" || switchPending}
        resetDisabled={!hasCustomAvatar}
        uploadBusy={avatarBusy === "upload"}
        badgeBusy={avatarBusy === "badge"}
        resetBusy={avatarBusy === "clear"}
        onSelectFile={onSelectFile}
        onApplyBadge={onApplyBadge}
        onDraftBadgeChange={onDraftBadgeChange}
        onReset={onResetAvatar}
        aside={
          <div className="flex min-w-0 flex-col gap-2 sm:flex-row sm:items-end">
            <div className="min-w-0 flex-1">
              <label className="mb-1.5 block text-xs font-medium text-[var(--color-text-muted)]">
                {t("displayName")}
              </label>
              <Input
                value={title}
                onChange={(e) => onChangeTitle(e.target.value)}
                placeholder={actorId}
              />
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-2 sm:min-h-9">
              <span className={groupRoleBadgeClass(normalizedGroupRole)} data-role-badge>
                {groupRoleLabel}
              </span>
              {normalizedGroupRole === "peer" && savedActor && onSetForeman ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  data-set-foreman
                  aria-disabled={setForemanBlocked || undefined}
                  title={setForemanBlockedReason}
                  className="h-7 min-h-7 px-2 text-xs aria-disabled:cursor-not-allowed aria-disabled:opacity-50"
                  onClick={
                    setForemanBlocked
                      ? undefined
                      : () => {
                          onError("");
                          void onSetForeman().catch((error: unknown) =>
                            onError(error instanceof Error ? error.message : t("saveFailed")),
                          );
                        }
                  }
                >
                  {t("setForeman", { defaultValue: "Make Foreman" })}
                </Button>
              ) : null}
            </div>
          </div>
        }
      />
    </div>
  );
}
