import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { Textarea } from "../../components/ui/textarea";
import { SelectMenu } from "../../components/ui/select-menu";
import { useGroupStore } from "../../stores/useGroupStore";
import { copyTextToClipboard } from "../../utils/copy";
import {
  KEY_LIFETIMES,
  KEY_USES,
  readSharedStatus,
  sharedAction,
  type SharedGroupSummary,
  type SharedKey,
} from "./sharedGroupApi";

/**
 * Share this Group with other people's CCCC, and hand out join keys
 * (CCCC_SHARED_GROUP_V1 §5). A new key is shown once, in this open panel only.
 */
export function SharedGroupPanel({ groupId }: { groupId: string }) {
  const { t } = useTranslation("layout");
  const [summary, setSummary] = useState<SharedGroupSummary | null>(null);
  const [keys, setKeys] = useState<SharedKey[]>([]);
  const [name, setName] = useState("");
  const [lifetime, setLifetime] = useState<number>(86400);
  const [uses, setUses] = useState<number>(0);
  const [newKey, setNewKey] = useState("");
  const [copied, setCopied] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const keyField = useRef<HTMLTextAreaElement>(null);

  const load = useCallback(async () => {
    const status = await readSharedStatus(groupId);
    if (!status.ok) {
      setError(status.error.message);
      return;
    }
    const current = status.result.groups[0] ?? { group_id: groupId, shared: false };
    setSummary(current);
    // The panel may learn about departure before the composer receives the Group update.
    if (current.read_only) {
      const { groupDoc, setGroupDoc } = useGroupStore.getState();
      const shared = groupDoc?.shared_group;
      if (groupDoc?.group_id === current.group_id && shared && !shared.read_only) {
        setGroupDoc({ ...groupDoc, shared_group: { ...shared, read_only: true } });
      }
    }
    if (current.shared && current.owner) {
      const listed = await sharedAction<{ keys: SharedKey[] }>("keys", { group_id: groupId });
      if (listed.ok) setKeys(listed.result.keys);
    }
  }, [groupId]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 5000);
    return () => window.clearInterval(timer);
  }, [load]);

  const run = async (action: string, body: Record<string, unknown>) => {
    setBusy(true);
    setError("");
    const result = await sharedAction<{ key?: string }>(action, { group_id: groupId, ...body });
    setBusy(false);
    if (!result.ok) {
      setError(result.error.message);
      return null;
    }
    await load();
    return result.result;
  };

  if (!summary) {
    return <p className="text-sm text-[var(--color-text-secondary)]">{t("shared.loading")}</p>;
  }

  if (!summary.shared) {
    return (
      <div className="space-y-3">
        <p className="text-sm text-[var(--color-text-secondary)]">{t("shared.intro")}</p>
        <label className="block text-xs font-medium text-[var(--color-text-muted)]">
          {t("shared.yourName")}
          <Input
            className="mt-1"
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("shared.yourNamePlaceholder")}
          />
        </label>
        <Button disabled={busy} onClick={() => void run("share", { name })}>
          {t("shared.share")}
        </Button>
        {error && (
          <p role="alert" className="text-sm text-[var(--destructive)]">
            {error}
          </p>
        )}
      </div>
    );
  }

  const members = summary.members ?? [];
  return (
    <div className="space-y-4">
      {summary.read_only && (
        <p role="status" className="text-sm text-[var(--color-text-secondary)]">
          {t(
            summary.dissolved
              ? "shared.dissolved"
              : summary.leaving
                ? "shared.leaving"
                : "shared.removed",
          )}
        </p>
      )}
      <section aria-labelledby="shared-members" className="space-y-2">
        <h3 id="shared-members" className="text-sm font-semibold">
          {t("shared.members", { count: members.filter((member) => !member.removed).length })}
        </h3>
        <ul className="space-y-1">
          {members.map((member) => (
            <li key={member.handle} className="flex items-center gap-2 text-sm">
              <span className={member.removed ? "line-through opacity-60" : ""}>{member.name}</span>
              <span className="text-xs text-[var(--color-text-muted)]">user:{member.handle}</span>
              {member.owner && (
                <span className="rounded bg-[var(--glass-tab-bg)] px-1.5 text-xs">
                  {t("shared.owner")}
                </span>
              )}
              {member.handle === summary.handle && (
                <span className="text-xs text-[var(--color-text-muted)]">{t("shared.you")}</span>
              )}
              {summary.owner && !summary.read_only && !member.owner && !member.removed && (
                <Button
                  size="sm"
                  variant="ghost"
                  className="ml-auto"
                  disabled={busy}
                  onClick={() => {
                    if (window.confirm(t("shared.removeConfirm", { name: member.name })))
                      void run("remove_member", { handle: member.handle });
                  }}
                >
                  {t("shared.remove")}
                </Button>
              )}
            </li>
          ))}
        </ul>
      </section>
      {summary.owner && !summary.read_only && (
        <section aria-labelledby="shared-invite" className="space-y-2">
          <h3 id="shared-invite" className="text-sm font-semibold">
            {t("shared.invite")}
          </h3>
          <p className="text-xs text-[var(--color-text-secondary)]">{t("shared.inviteHint")}</p>
          <div className="flex flex-wrap gap-2">
            <SelectMenu
              value={lifetime}
              options={KEY_LIFETIMES.map((seconds) => ({
                value: seconds,
                label: t(`shared.lifetime.${seconds}`),
              }))}
              onChange={setLifetime}
              ariaLabel={t("shared.lifetimeLabel")}
            />
            <SelectMenu
              value={uses}
              options={KEY_USES.map((count) => ({
                value: count,
                label: count ? t("shared.uses", { count }) : t("shared.usesUnlimited"),
              }))}
              onChange={setUses}
              ariaLabel={t("shared.usesLabel")}
            />
            <Button
              disabled={busy}
              onClick={async () => {
                const created = await run("invite", {
                  expires_in_seconds: lifetime,
                  max_uses: uses || null,
                });
                if (created?.key) {
                  setNewKey(created.key);
                  setCopied(await copyTextToClipboard(created.key, keyField.current));
                }
              }}
            >
              {t("shared.createKey")}
            </Button>
          </div>
          {newKey && (
            <div className="space-y-1">
              <Textarea
                ref={keyField}
                readOnly
                value={newKey}
                rows={3}
                className="font-mono text-xs"
              />
              <div className="flex items-center gap-2">
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={async () =>
                    setCopied(await copyTextToClipboard(newKey, keyField.current))
                  }
                >
                  {t("shared.copyKey")}
                </Button>
                <span role="status" className="text-xs text-[var(--color-text-muted)]">
                  {copied ? t("shared.copied") : t("shared.keyOnce")}
                </span>
              </div>
            </div>
          )}
          {keys.length > 0 && (
            <ul className="space-y-1">
              {keys.map((key) => (
                <li key={key.key_id} className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="font-mono">{key.key_id.slice(4, 12)}</span>
                  <span>
                    {key.max_uses
                      ? t("shared.usedOf", { used: key.uses, count: key.max_uses })
                      : t("shared.used", { count: key.uses })}
                  </span>
                  <span>
                    {key.expires_at === "never"
                      ? t("shared.neverExpires")
                      : t("shared.expires", { at: new Date(key.expires_at).toLocaleString() })}
                  </span>
                  {key.revoked ? (
                    <span className="text-[var(--color-text-muted)]">{t("shared.revoked")}</span>
                  ) : (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={busy}
                      onClick={() => void run("revoke", { key_id: key.key_id })}
                    >
                      {t("shared.revoke")}
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
      {!summary.read_only && (
        <section className="border-t border-[var(--glass-border-subtle)] pt-3">
          <Button
            size="sm"
            variant="destructive"
            disabled={busy}
            onClick={() => {
              const action = summary.owner ? "dissolve" : "leave";
              if (window.confirm(t(`shared.${action}Confirm`))) void run(action, {});
            }}
          >
            {t(summary.owner ? "shared.dissolve" : "shared.leave")}
          </Button>
        </section>
      )}
      {error && (
        <p role="alert" className="text-sm text-[var(--destructive)]">
          {error}
        </p>
      )}
    </div>
  );
}
