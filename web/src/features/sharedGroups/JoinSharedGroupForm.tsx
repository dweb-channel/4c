import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { FolderIcon } from "../../components/Icons";
import { CreateGroupDirectoryBrowser } from "../../components/modals/CreateGroupDirectoryBrowser";
import { driveSuggestions } from "../../components/modals/createGroupDirectoryModel";
import { useWorkspaceDirectoryPicker } from "../../components/modals/settings/useWorkspaceDirectoryPicker";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { Textarea } from "../../components/ui/textarea";
import {
  readSharedStatus,
  sharedAction,
  workspaceProblem,
  type WorkspaceState,
} from "./sharedGroupApi";

const KEY_PREFIX = "cccc-group:";

/**
 * Join someone else's shared Group with the key they sent (CCCC_SHARED_GROUP_V1 §5).
 * The daemon keeps trying until the owner answers, so this only follows its progress.
 * Each computer works in its own checkout (§1). The daemon attaches the directory
 * chosen here once the replica exists, even if this dialog has closed by then.
 */
export function JoinSharedGroupForm({
  onJoined,
  defaultDir = "",
}: {
  onJoined?: (groupId: string) => void;
  defaultDir?: string;
}) {
  const { t } = useTranslation("modals");
  const [key, setKey] = useState("");
  const [name, setName] = useState("");
  const [dir, setDir] = useState(defaultDir);
  const picker = useWorkspaceDirectoryPicker();
  const [groupId, setGroupId] = useState("");
  const [progress, setProgress] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [retryGroup, setRetryGroup] = useState("");
  const { t: layout } = useTranslation("layout");
  const problem = workspaceProblem(error);
  const mounted = useRef(false);
  // The server finishes accepted downloads even after the user has left this tab.
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const trimmed = key.trim();
  const valid = trimmed.startsWith(KEY_PREFIX) && trimmed.length > KEY_PREFIX.length;
  const workspace = valid && /#workspace=[^#\s]+:\d+$/.test(trimmed);

  useEffect(() => {
    if (!groupId) return;
    let stopped = false;
    const check = async () => {
      const status = await readSharedStatus();
      if (stopped || !status.ok) return;
      if (status.result.groups.some((group) => group.group_id === groupId)) {
        stopped = true;
        setProgress(t("joinShared.joined"));
        onJoined?.(groupId);
        return;
      }
      const pending = status.result.joining.find((join) => join.group_id === groupId);
      if (pending?.refused) {
        stopped = true;
        setGroupId("");
        setProgress("");
        setError(pending.error || t("joinShared.refused"));
      } else if (pending?.error) {
        setProgress(t("joinShared.retrying", { reason: pending.error }));
      }
    };
    void check();
    const timer = window.setInterval(() => void check(), 2000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [groupId, onJoined, t]);

  if (retryGroup) {
    return (
      <div className="space-y-3">
        <p className="text-sm" role="status">
          {t(busy ? "joinShared.downloading" : "joinShared.downloadFailed")}
        </p>
        {error && (
          <p role="alert" className="break-words text-sm text-[var(--destructive)]">
            {(workspace || retryGroup) && problem ? layout(problem) : error}
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          <Button
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              setError("");
              const result = await sharedAction<WorkspaceState>("workspace_fetch", {
                group_id: retryGroup,
                branch: "main",
              });
              if (!mounted.current) return;
              setBusy(false);
              if (!result.ok) setError(result.error.message);
              else if (!result.result.path)
                setError(result.result.error || t("joinShared.noDownload"));
              else onJoined?.(retryGroup);
            }}
          >
            {t("common:retry")}
          </Button>
          <Button variant="ghost" disabled={busy} onClick={() => onJoined?.(retryGroup)}>
            {t("joinShared.enterGroup")}
          </Button>
        </div>
      </div>
    );
  }

  if (picker.open) {
    return (
      <div className="space-y-3">
        <div className="text-sm font-medium">{t("joinShared.directory")}</div>
        <CreateGroupDirectoryBrowser
          dirItems={picker.items}
          currentDir={picker.currentDir}
          parentDir={picker.parentDir}
          driveLocations={driveSuggestions(picker.locations)}
          error={picker.error}
          createError={picker.createError}
          onClearCreateError={picker.clearCreateError}
          onRetry={picker.retryPath ? picker.retryCreatedDirectory : () => picker.show(dir || "~")}
          creatingDirectory={picker.busy}
          onFetch={picker.fetchDirectory}
          onCreateDirectory={picker.createDirectory}
        />
        <div className="flex items-center justify-end gap-2">
          {picker.busy && (
            <span role="status" className="mr-auto text-xs">
              {t("common:loading")}
            </span>
          )}
          <Button type="button" variant="secondary" onClick={picker.close}>
            {t("common:cancel")}
          </Button>
          <Button
            type="button"
            disabled={picker.busy || !!picker.error || !picker.currentDir}
            onClick={() => {
              setDir(picker.currentDir);
              picker.close();
            }}
          >
            {t("settings:copyGroups.useFolder")}
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-3">
      <p className="text-sm text-[var(--color-text-secondary)]">{t("joinShared.intro")}</p>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {t("joinShared.key")}
        <Textarea
          className="mt-1 font-mono text-xs"
          rows={3}
          value={key}
          spellCheck={false}
          autoComplete="off"
          onChange={(event) => setKey(event.target.value)}
          placeholder={t("joinShared.keyPlaceholder")}
          disabled={busy || Boolean(groupId)}
        />
      </label>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {t("joinShared.yourName")}
        <Input
          className="mt-1"
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder={t("joinShared.yourNamePlaceholder")}
          disabled={busy || Boolean(groupId)}
        />
      </label>
      <fieldset
        disabled={busy || Boolean(groupId)}
        className="min-w-0 space-y-1 text-xs text-[var(--color-text-muted)]"
      >
        <legend className="font-medium">{t("joinShared.directory")}</legend>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            className="min-w-0 flex-1 justify-start px-3"
            title={dir || undefined}
            onClick={() => void picker.show(dir || "~")}
          >
            <FolderIcon size={16} className="shrink-0" />
            {dir ? (
              <span dir="rtl" className="truncate">
                <bdi dir="ltr">{dir}</bdi>
              </span>
            ) : (
              t("joinShared.chooseDirectory")
            )}
          </Button>
          {dir && (
            <Button type="button" variant="ghost" size="sm" onClick={() => setDir("")}>
              {t("joinShared.clearDirectory")}
            </Button>
          )}
        </div>
        <p>{t(workspace ? "joinShared.workspaceHint" : "joinShared.directoryHint")}</p>
      </fieldset>
      <div className="flex items-center gap-2">
        <Button
          disabled={!valid || busy || Boolean(groupId)}
          onClick={async () => {
            setBusy(true);
            setError("");
            const result = await sharedAction<{
              group_id: string;
              joining?: boolean;
              workspace?: { path?: string; error?: string };
            }>("join", { key: trimmed, name, path: dir.trim() || undefined });
            if (!mounted.current) return;
            setBusy(false);
            if (!result.ok) {
              setError(result.error.message);
              return;
            }
            setKey("");
            if (workspace && result.result.joining === false) {
              const { group_id, workspace: download } = result.result;
              if (download?.error || !download?.path) {
                setRetryGroup(group_id);
                setError(download?.error || t("joinShared.noDownload"));
              } else {
                setProgress(t("joinShared.joined"));
                onJoined?.(group_id);
              }
              return;
            }
            setProgress(t("joinShared.waiting"));
            setGroupId(result.result.group_id);
          }}
        >
          {t(workspace ? "joinShared.joinDownload" : "joinShared.join")}
        </Button>
        {groupId && (
          <Button
            variant="ghost"
            onClick={async () => {
              await sharedAction("cancel_join", { group_id: groupId });
              setGroupId("");
              setProgress("");
            }}
          >
            {t("joinShared.cancel")}
          </Button>
        )}
      </div>
      {busy && workspace && (
        <p role="status" className="text-sm text-[var(--color-text-secondary)]">
          {t("joinShared.downloading")}
        </p>
      )}
      {progress && (
        <p role="status" className="text-sm text-[var(--color-text-secondary)]">
          {progress}
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-[var(--destructive)]">
          {(workspace || retryGroup) && problem ? layout(problem) : error}
        </p>
      )}
    </div>
  );
}
