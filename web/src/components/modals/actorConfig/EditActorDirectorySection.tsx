import { useTranslation } from "react-i18next";
import type * as api from "../../../services/api";
import type { GroupDoc } from "../../../types";
import { Button } from "../../ui/button";
import { ActorNotesField } from "../ActorNotesField";
import { ActorWorkingDirectory } from "../ActorWorkingDirectory";

export function EditActorDirectorySection({
  isOpen,
  groupId,
  actorId,
  isNativeActor,
  sourceDirectory,
  scopes,
  attachedScopes,
  activeScopeKey,
  defaultScopeKey,
  savedDefaultScopeKey,
  busy,
  onChangeDefaultScopeKey,
  onScopeAttached,
  onBusyChange,
}: {
  isOpen: boolean;
  groupId: string;
  actorId: string;
  isNativeActor: boolean;
  sourceDirectory: string;
  scopes: NonNullable<GroupDoc["scopes"]>;
  attachedScopes: NonNullable<GroupDoc["scopes"]>;
  activeScopeKey?: string;
  defaultScopeKey: string;
  savedDefaultScopeKey: string;
  busy: string;
  onChangeDefaultScopeKey: (value: string) => void;
  onScopeAttached?: (groupId: string, scope: api.AttachScopeResult["scope"]) => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { t } = useTranslation("actors");

  if (isNativeActor) {
    return (
      <div className="space-y-2 text-xs text-[var(--color-text-muted)]">
        <span className="font-medium">
          {t(sourceDirectory ? "workingDirectory" : "runtimeSwitch.ccccWorkspace")}
        </span>
        <div
          className="break-all rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-3 py-2.5 text-sm text-[var(--color-text-secondary)]"
          aria-readonly="true"
        >
          {sourceDirectory ||
            scopes.find((scope) => scope.scope_key === (savedDefaultScopeKey || activeScopeKey))
              ?.url ||
            t("runtimeSwitch.directoryUnavailable")}
        </div>
        <p>{t("nativeSession.configHint")}</p>
      </div>
    );
  }

  if (!(attachedScopes.length > 0 || defaultScopeKey || groupId)) return null;

  return (
    <ActorWorkingDirectory
      collapsible
      key={`${groupId}/${actorId}/${isOpen}`}
      groupId={groupId}
      scopes={attachedScopes}
      activeScopeKey={activeScopeKey}
      value={defaultScopeKey}
      onChange={onChangeDefaultScopeKey}
      onScopeAttached={onScopeAttached}
      onBusyChange={onBusyChange}
      disabled={busy === "actor-update"}
      hint={defaultScopeKey !== savedDefaultScopeKey ? t("workingDirectoryEditHint") : undefined}
    />
  );
}

export function EditActorNotesSection({
  actorNotes,
  actorNotesBusy,
  actorNotesError,
  busy,
  onChangeActorNotes,
  onRetryActorNotes,
}: {
  actorNotes: string;
  actorNotesBusy: boolean;
  actorNotesError: boolean;
  busy: string;
  onChangeActorNotes: (value: string) => void;
  onRetryActorNotes?: () => void;
}) {
  const { t } = useTranslation("actors");
  return (
    <ActorNotesField
      value={actorNotes}
      onChange={onChangeActorNotes}
      disabled={actorNotesBusy || actorNotesError}
      presetDisabled={actorNotesBusy || actorNotesError || busy === "actor-update"}
    >
      {actorNotesBusy ? (
        <div className="text-[10px] mt-1 text-[var(--color-text-muted)]">
          {t("loadingActorNotes")}
        </div>
      ) : null}
      {actorNotesError ? (
        <div role="alert" className="mt-2 text-xs text-rose-600 dark:text-rose-400">
          {t("actorNotesLoadFailed")}{" "}
          <Button type="button" variant="outline" size="sm" onClick={onRetryActorNotes}>
            {t("common:retry")}
          </Button>
        </div>
      ) : null}
    </ActorNotesField>
  );
}
