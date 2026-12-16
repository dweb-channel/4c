import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { Textarea } from "../../components/ui/textarea";
import { attachScope } from "../../services/api/groups";
import { readSharedStatus, sharedAction } from "./sharedGroupApi";

const KEY_PREFIX = "cccc-group:";

/**
 * Join someone else's shared Group with the key they sent (CCCC_SHARED_GROUP_V1 §5).
 * The daemon keeps trying until the owner answers, so this only follows its progress.
 * Each computer works in its own checkout (§1), so the replica gets the project
 * directory chosen here; without one, this member's agents cannot start.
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
  const [groupId, setGroupId] = useState("");
  const [progress, setProgress] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!groupId) return;
    let stopped = false;
    const check = async () => {
      const status = await readSharedStatus();
      if (stopped || !status.ok) return;
      if (status.result.groups.some((group) => group.group_id === groupId)) {
        stopped = true;
        const path = dir.trim();
        if (path) {
          const attached = await attachScope(groupId, path, { activate: true });
          if (!attached.ok) {
            setProgress("");
            setError(t("joinShared.attachFailed", { reason: attached.error.message }));
            return;
          }
        }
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
  }, [dir, groupId, onJoined, t]);

  const trimmed = key.trim();
  const valid = trimmed.startsWith(KEY_PREFIX) && trimmed.length > KEY_PREFIX.length;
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
          disabled={Boolean(groupId)}
        />
      </label>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {t("joinShared.yourName")}
        <Input
          className="mt-1"
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder={t("joinShared.yourNamePlaceholder")}
          disabled={Boolean(groupId)}
        />
      </label>
      <label className="block text-xs font-medium text-[var(--color-text-muted)]">
        {t("joinShared.directory")}
        <Input
          className="mt-1 font-mono text-xs"
          value={dir}
          onChange={(event) => setDir(event.target.value)}
          placeholder={t("joinShared.directoryPlaceholder")}
          disabled={Boolean(groupId)}
        />
        <span className="mt-1 block font-normal">{t("joinShared.directoryHint")}</span>
      </label>
      <div className="flex items-center gap-2">
        <Button
          disabled={!valid || busy || Boolean(groupId)}
          onClick={async () => {
            setBusy(true);
            setError("");
            const result = await sharedAction<{ group_id: string }>("join", { key: trimmed, name });
            setBusy(false);
            if (!result.ok) {
              setError(result.error.message);
              return;
            }
            setKey("");
            setProgress(t("joinShared.waiting"));
            setGroupId(result.result.group_id);
          }}
        >
          {t("joinShared.join")}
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
      {progress && (
        <p role="status" className="text-sm text-[var(--color-text-secondary)]">
          {progress}
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-[var(--destructive)]">
          {error}
        </p>
      )}
    </div>
  );
}
