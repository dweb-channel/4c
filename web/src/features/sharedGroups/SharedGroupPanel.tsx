import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { Textarea } from "../../components/ui/textarea";
import { SelectMenu } from "../../components/ui/select-menu";
import { invalidateGroupsRead } from "../../services/api/base";
import { hasComposerDraft, useComposerStore } from "../../stores/useComposerStore";
import { useGroupStore } from "../../stores/useGroupStore";
import { copyTextToClipboard } from "../../utils/copy";
import { SharedWorkspace } from "./SharedWorkspace";
import {
  KEY_LIFETIMES,
  KEY_USES,
  readSharedStatus,
  sharedAction,
  type SharedGroupSummary,
  type SharedKey,
} from "./sharedGroupApi";

async function refreshSharing(groupId: string) {
  invalidateGroupsRead();
  await useGroupStore.getState().refreshGroups();
  const { selectedGroupId, loadGroup } = useGroupStore.getState();
  if (selectedGroupId === groupId) await loadGroup(groupId);
}

function clearLocalSharing(groupId: string) {
  const { groupDoc, setGroupDoc } = useGroupStore.getState();
  if (groupDoc?.group_id === groupId && groupDoc.shared_group) {
    const local = { ...groupDoc };
    delete local.shared_group;
    setGroupDoc(local);
  }
  const composer = useComposerStore.getState();
  // Never silently retarget a draft that was addressed to another person.
  if (
    composer.activeGroupId === groupId &&
    !hasComposerDraft(composer) &&
    (!composer.destGroupId || composer.destGroupId === groupId) &&
    composer.toText.startsWith("user:")
  ) {
    composer.setToText("");
  }
}

/**
 * Share this Group with other people's CCCC, and hand out join keys
 * (CCCC_SHARED_GROUP_V1 §5). Plaintext stays in the open panel only.
 */
export function SharedGroupPanel({ groupId }: { groupId: string }) {
  const { t } = useTranslation("layout");
  const [summary, setSummary] = useState<SharedGroupSummary | null>(null);
  const [keys, setKeys] = useState<SharedKey[]>([]);
  const [name, setName] = useState("");
  const [lifetime, setLifetime] = useState<number>(86400);
  const [uses, setUses] = useState(1);
  const [keyOutput, setKeyOutput] = useState<
    | { action: "invite" | "copy_key"; id: string; text: string; copied: boolean }
    | { action: "reset_key"; id: string }
    | null
  >(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [projectActive, setProjectActive] = useState(false);
  const workspaceChanged = useCallback((active: boolean) => {
    setProjectActive(active);
    // The invitation suffix is only valid for the currently shared project.
    setKeyOutput((current) =>
      current &&
      "text" in current &&
      current.text &&
      current.text.includes("#workspace=") !== active
        ? null
        : current,
    );
  }, []);
  const keyField = useRef<HTMLTextAreaElement>(null);
  const revision = useRef(0);
  const invalidateReads = useCallback(() => {
    revision.current++;
  }, []);

  const showLocalGroup = useCallback(() => {
    setSummary({ group_id: groupId, shared: false });
    setKeys([]);
    setProjectActive(false);
    setKeyOutput(null);
    setLifetime(86400);
    setUses(1);
    clearLocalSharing(groupId);
  }, [groupId]);

  const load = useCallback(async () => {
    const request = ++revision.current;
    const status = await readSharedStatus(groupId);
    if (request !== revision.current) return;
    if (!status.ok) {
      setError(status.error.message);
      return;
    }
    const current = status.result.groups.find((group) => group.group_id === groupId);
    if (!current) return;
    if (!current.shared) {
      showLocalGroup();
      return;
    }
    setSummary(current);
    // The panel may learn about departure before the composer receives the Group update.
    if (current.read_only) {
      const { groupDoc, setGroupDoc } = useGroupStore.getState();
      const shared = groupDoc?.shared_group;
      if (groupDoc?.group_id === current.group_id && shared && !shared.read_only) {
        setGroupDoc({ ...groupDoc, shared_group: { ...shared, read_only: true } });
      }
    }
    if (current.owner && !current.read_only) {
      const listed = await sharedAction<{ keys: SharedKey[] }>("keys", { group_id: groupId });
      if (request === revision.current && listed.ok) {
        const next = listed.result.keys;
        setKeys(next);
        setKeyOutput((output) => {
          if (!output?.id) return output;
          const key = next.find((item) => item.key_id === output.id);
          return key && !key.revoked && (!key.copy_status || key.copy_status === "ready")
            ? output
            : null;
        });
      }
    } else {
      setKeyOutput(null);
      setKeys([]);
    }
  }, [groupId, showLocalGroup]);

  useEffect(() => {
    void load();
    return invalidateReads;
  }, [load, invalidateReads]);

  useEffect(() => {
    if (busy) return;
    const timer = window.setInterval(() => void load(), 5000);
    return () => window.clearInterval(timer);
  }, [busy, load]);

  const run = async (action: string, body: Record<string, unknown>) => {
    invalidateReads();
    const request = revision.current;
    const reset = action === "reset_key";
    const retrieving = action === "copy_key" || reset;
    if (retrieving || action === "invite") setKeyOutput(null);
    setBusy(true);
    setError("");
    try {
      const result = await sharedAction<{
        key?: string;
        key_id?: string;
        group_id?: string;
        shared?: boolean;
      }>(action, { group_id: groupId, ...body });
      if ((retrieving || action === "invite") && request !== revision.current) return;
      if (!result.ok) {
        const unsupported =
          result.error.code === "unknown_op" ||
          result.error.message === "Unknown shared Group action";
        if (retrieving) {
          // A service error may contain credential material. Never echo it.
          setError(
            t(
              unsupported
                ? "shared.updateToCopy"
                : reset
                  ? "shared.resetFailed"
                  : "shared.copyFailed",
            ),
          );
          if (!unsupported) await load();
          return;
        }
        setError(
          action === "stop_sharing" && unsupported
            ? t("shared.stopUnsupported")
            : result.error.message,
        );
        return;
      }
      if (retrieving || action === "invite") {
        const { key, key_id: id = "" } = result.result ?? {};
        if (
          typeof key !== "string" ||
          !key.trim() ||
          (retrieving &&
            (typeof id !== "string" ||
              !id.trim() ||
              (reset ? id === body.key_id : id !== body.key_id)))
        ) {
          setError(t(reset ? "shared.resetFailed" : "shared.copyFailed"));
          return;
        }
        if (reset) {
          // Rotation never writes to the clipboard or keeps the returned secret.
          setKeyOutput({ id, action: "reset_key" });
          setKeys((old) => old.filter((item) => item.key_id !== body.key_id));
          await load();
          return;
        }
        const copied = await copyTextToClipboard(key, keyField.current);
        if (request !== revision.current) return;
        setKeyOutput({ id, text: copied && action === "copy_key" ? "" : key, copied, action });
        if (action === "invite") await load();
      } else if (action === "stop_sharing") {
        // Never fall back to dissolve: older services would freeze the owner's copy too.
        if (result.result?.group_id !== groupId || result.result.shared !== false) {
          setError(t("shared.stopUnconfirmed"));
          return;
        }
        showLocalGroup();
        await refreshSharing(groupId);
      } else {
        if (action === "revoke" && keyOutput?.id === body.key_id) setKeyOutput(null);
        await load();
        if (action === "share") await refreshSharing(groupId);
      }
    } finally {
      setBusy(false);
    }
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
      {!summary.read_only && (
        <SharedWorkspace
          groupId={groupId}
          owner={!!summary.owner}
          disabled={busy}
          onActiveChange={workspaceChanged}
          onBusyChange={setBusy}
        />
      )}
      {summary.owner && !summary.read_only && (
        <section aria-labelledby="shared-invite" className="space-y-2">
          <h3 id="shared-invite" className="text-sm font-semibold">
            {t("shared.invite")}
          </h3>
          <p className="text-xs text-[var(--color-text-secondary)]">
            {t(projectActive ? "workspace.inviteHint" : "shared.inviteHint")}
          </p>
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
              onClick={() => void run("invite", { expires_in_seconds: lifetime, max_uses: uses })}
            >
              {t("shared.createKey")}
            </Button>
          </div>
          {keyOutput && keyOutput.action !== "reset_key" && (
            <div className="space-y-1">
              {keyOutput.text && (
                <Textarea
                  ref={keyField}
                  readOnly
                  aria-label={t("shared.copyKey")}
                  value={keyOutput.text}
                  onFocus={(event) => event.currentTarget.select()}
                  rows={3}
                  className="font-mono text-xs"
                />
              )}
              <div className="flex items-center gap-2">
                {keyOutput.text && (
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={busy}
                    onClick={async () => {
                      const copied = await copyTextToClipboard(keyOutput.text, keyField.current);
                      setKeyOutput((current) =>
                        current === keyOutput
                          ? {
                              ...current,
                              copied,
                              text: copied && current.action !== "invite" ? "" : current.text,
                            }
                          : current,
                      );
                    }}
                  >
                    {t("shared.copyKey")}
                  </Button>
                )}
                <span role="status" className="text-xs text-[var(--color-text-secondary)]">
                  {t(keyOutput.copied ? "shared.copied" : "shared.copyManual")}
                </span>
              </div>
            </div>
          )}
          {keys.some((key) => !key.revoked && key.copy_status === "legacy") && (
            <p className="text-xs text-[var(--color-text-secondary)]">
              {t("shared.legacyCopyHint")}
            </p>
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
                  {key.revoked || key.copy_status === "revoked" ? (
                    <span className="text-[var(--color-text-muted)]">{t("shared.revoked")}</span>
                  ) : (
                    <div className="flex flex-wrap items-center gap-1">
                      {key.copy_status === "ready" || key.copy_status === "legacy" ? (
                        <>
                          {keyOutput?.action === "reset_key" && keyOutput.id === key.key_id && (
                            <span role="status" className="text-[var(--color-text-secondary)]">
                              {t("shared.resetDone")}
                            </span>
                          )}
                          <Button
                            size="sm"
                            variant="secondary"
                            disabled={busy || key.copy_status !== "ready"}
                            onClick={() => void run("copy_key", { key_id: key.key_id })}
                          >
                            {t("shared.copy")}
                          </Button>
                          {key.copy_status === "legacy" && (
                            <Button
                              size="sm"
                              variant="secondary"
                              disabled={busy}
                              onClick={() => {
                                if (window.confirm(t("shared.resetConfirm"))) {
                                  void run("reset_key", { key_id: key.key_id, confirm: true });
                                }
                              }}
                            >
                              {t("shared.reset")}
                            </Button>
                          )}
                        </>
                      ) : (
                        <span className="text-[var(--color-text-muted)]">
                          {t(
                            key.copy_status === "expired"
                              ? "shared.expired"
                              : key.copy_status === "exhausted"
                                ? "shared.exhausted"
                                : "shared.updateToCopy",
                          )}
                        </span>
                      )}
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={busy}
                        onClick={() => void run("revoke", { key_id: key.key_id })}
                      >
                        {t("shared.revoke")}
                      </Button>
                    </div>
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
              const prompt = t(summary.owner ? "shared.stopSharingConfirm" : "shared.leaveConfirm");
              if (window.confirm(prompt)) void run(summary.owner ? "stop_sharing" : "leave", {});
            }}
          >
            {t(summary.owner ? "shared.stopSharing" : "shared.leave")}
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
