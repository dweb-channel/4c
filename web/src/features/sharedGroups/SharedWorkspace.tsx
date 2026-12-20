import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDown, FolderGit2, GitBranch, LoaderCircle } from "lucide-react";
import { Button } from "../../components/ui/button";
import { SelectMenu } from "../../components/ui/select-menu";
import { fetchActors, updateActor } from "../../services/api/actors";
import { attachScope, fetchGroup } from "../../services/api/groups";
import "../../components/workspace/workspaceDiff.css";
import { useGroupStore } from "../../stores/useGroupStore";
import { isWebModelRuntime, type Actor, type GroupDoc } from "../../types";
import { WorkspaceConfirm, WorkspacePath } from "./WorkspaceControls";
import {
  sharedAction,
  workspaceProblem,
  type WorkspaceReview,
  type WorkspaceState,
} from "./sharedGroupApi";

// Paths belong to the host, which may be running a different OS from the browser.
function isLocalDirectory(path: string) {
  return path.startsWith("/") || /^(?:\\\\\?\\)?[A-Za-z]:[\\/]/.test(path);
}

type Action = "bind" | "start" | "stop" | "watch" | "pause" | "fetch" | "review" | "publish";

export function SharedWorkspace({
  groupId,
  owner,
  disabled,
  onActiveChange,
  onBusyChange,
}: {
  groupId: string;
  owner: boolean;
  disabled: boolean;
  onActiveChange: (active: boolean) => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { t } = useTranslation("layout");
  const [state, setState] = useState<WorkspaceState>();
  const [pending, setPending] = useState<Action>();
  const [error, setError] = useState("");
  const [savedPath, setSavedPath] = useState("");
  const [published, setPublished] = useState("");
  const [review, setReview] = useState<WorkspaceReview>();
  const [actor, setActor] = useState("");
  const [otherActors, setOtherActors] = useState<Actor[]>([]);
  const actors = useGroupStore((s) => (s.selectedGroupId === groupId ? s.actors : null));
  const [expandedBranch, setExpandedBranch] = useState("");
  const [otherScopes, setOtherScopes] = useState<GroupDoc["scopes"]>([]);
  const localScopes = useGroupStore((s) =>
    s.groupDoc?.group_id === groupId ? s.groupDoc.scopes : undefined,
  );
  const version = useRef(0);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    if (pending) return;
    let stopped = false;
    let timer: number | undefined;
    const request = ++version.current;
    async function refresh() {
      const result = await sharedAction<WorkspaceState>("workspace_status", { group_id: groupId });
      if (stopped || request !== version.current) return;
      if (!result.ok) {
        if (
          result.error.code === "unknown_op" ||
          result.error.message === "Unknown shared Group action"
        )
          return;
        setError(result.error.message);
        return;
      }
      const next = result.result;
      if (typeof next.available !== "boolean") return;
      setState(next);
      if (!next.active) {
        setReview(undefined);
        setPublished("");
        setSavedPath("");
      }
      onActiveChange(next.active);
      if (next.active) timer = window.setTimeout(refresh, 5000);
    }
    void refresh();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [groupId, pending, retry, onActiveChange]);

  useEffect(() => {
    if (!state?.active || actors) return;
    const controller = new AbortController();
    void fetchActors(groupId, false, { signal: controller.signal }).then(async (res) => {
      if (controller.signal.aborted || !res.ok) return;
      if (res.result.actors.some((a) => a.default_scope_key)) {
        const group = await fetchGroup(groupId, { signal: controller.signal });
        if (controller.signal.aborted) return;
        if (group.ok && group.result.group?.group_id === groupId)
          setOtherScopes(group.result.group.scopes);
      }
      setOtherActors(res.result.actors);
    });
    return () => controller.abort();
  }, [actors, groupId, state?.active]);

  async function bindDirectory(agent: Actor, path: string) {
    if (
      agent.external_session_id ||
      !isLocalDirectory(path) ||
      !state?.watching?.includes(agent.id) ||
      state.paths?.[agent.id] !== path
    )
      return;
    const attached = await attachScope(groupId, path, { activate: false });
    if (!attached.ok) return setError(attached.error.message);
    const { scope, scope_key: key, group_id } = attached.result;
    if (group_id !== groupId || !key || scope?.scope_key !== key || scope.url !== path) {
      return setError(t("workspace.scopeMismatch"));
    }
    const updated = await updateActor(groupId, agent.id, undefined, undefined, undefined, {
      defaultScopeKey: key,
    });
    if (!updated.ok) return setError(updated.error.message);
    const result = updated.result.actor;
    if (result && (result.id !== agent.id || result.default_scope_key !== key))
      return setError(t("workspace.bindFailed"));
    const addScope = (scopes: GroupDoc["scopes"] = []) => [
      ...scopes.filter((s) => s.scope_key !== key),
      scope,
    ];
    const update = (list: Actor[]) =>
      list.map((a) => (a.id === agent.id ? { ...a, default_scope_key: key } : a));
    const current = useGroupStore.getState();
    if (current.groupDoc?.group_id === groupId)
      current.setGroupDoc({ ...current.groupDoc, scopes: addScope(current.groupDoc.scopes) });
    if (current.selectedGroupId === groupId) current.setActors(update(current.actors));
    else {
      setOtherScopes(addScope);
      setOtherActors(update);
    }
  }

  async function run(action: Action, args: Record<string, string> = {}) {
    version.current++;
    setError("");
    setPublished("");
    setSavedPath("");
    if (action === "pause" || action === "watch") setActor(args.actor);
    if (action === "review") setReview(undefined);
    setPending(action);
    onBusyChange(true);
    try {
      if (action === "bind") {
        if (selectedActor && draftPath) await bindDirectory(selectedActor, draftPath);
        return;
      }
      const result = await sharedAction<WorkspaceState>("workspace_" + action, {
        group_id: groupId,
        ...args,
      });
      if (!result.ok) {
        setError(result.error.message);
        if (action === "publish") setReview(undefined);
        return;
      }
      const next = result.result;
      if (typeof next.active === "boolean") {
        setState(next);
        onActiveChange(next.active);
      }
      if (next.error && !(action === "fetch" && next.path)) {
        setError(next.error);
        if (action === "publish") setReview(undefined);
        return;
      }
      if (action === "review") {
        const snapshot = next.review;
        if (snapshot?.branch === args.branch && snapshot.at && snapshot.expected)
          setReview(snapshot);
        else setError(t("workspace.reviewFailed"));
      } else if (action === "fetch") {
        if (next.path) setSavedPath(next.path);
        else setError(t("workspace.fetchFailed"));
      } else {
        setReview(undefined);
        if (action === "publish" && next.main) setPublished(next.main);
      }
    } finally {
      setPending(undefined);
      onBusyChange(false);
    }
  }

  const canManage = owner && state?.owner;
  const busy = disabled || !!pending;
  const active = !!state?.active;
  const watching = state?.watching ?? [];
  const options = (actors ?? otherActors)
    .filter((a) => !a.internal_kind)
    .map((a) => ({ value: a.id, label: a.title || a.id }));
  for (const id of watching)
    if (!options.some((o) => o.value === id)) options.push({ value: id, label: id });
  const selected =
    options.find((o) => o.value === actor)?.value ?? watching[0] ?? options[0]?.value;
  const selectedActor = (actors ?? otherActors).find((a) => a.id === selected && !a.internal_kind);
  const syncing = watching.includes(selected);
  const branches = [
    ...new Set([
      "main",
      ...Object.keys(state?.branches ?? {}),
      ...Object.keys(state?.updates ?? {}),
    ]),
  ];
  const failure = error || state?.error;
  const problem = failure ? workspaceProblem(failure) : undefined;
  const location = state?.source || state?.path;
  const draftPath = syncing && state?.paths?.[selected];
  const bound =
    !!selectedActor?.default_scope_key &&
    (localScopes ?? otherScopes)?.some(
      (scope) => scope.scope_key === selectedActor.default_scope_key && scope.url === draftPath,
    );
  const stale =
    review &&
    ((state?.main && review.expected !== state.main) ||
      (state?.branches && review.at !== state.branches[review.branch]));
  if (!failure && !active && !(canManage && state?.available)) return null;

  return (
    <section
      aria-labelledby="shared-workspace"
      className="min-w-0 space-y-2 border-t border-[var(--glass-border-subtle)] pt-3 text-sm"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h3 id="shared-workspace" className="mr-auto flex items-center gap-2 font-semibold">
          <FolderGit2 aria-hidden="true" size={16} />
          {t(active ? "workspace.title" : "workspace.project")}
        </h3>
        {canManage && (active || state.available) && (
          <WorkspaceConfirm
            key={active ? "stop" : state.source || "start"}
            action={active ? "stop" : "start"}
            disabled={busy}
            onConfirm={() => void run(active ? "stop" : "start")}
          />
        )}
      </div>
      {location && location !== draftPath && location !== savedPath && (
        <WorkspacePath key={location} path={location} />
      )}
      {pending && (
        <p
          role="status"
          className="flex items-center gap-2 text-xs text-[var(--color-text-secondary)]"
        >
          <LoaderCircle aria-hidden="true" size={14} className="motion-safe:animate-spin" />
          {t(`workspace.busy.${pending}`)}
        </p>
      )}
      {failure && (
        <div className="flex flex-wrap items-center gap-2">
          <p role="alert" className="min-w-0 flex-1 break-words text-xs text-[var(--destructive)]">
            {problem ? t(problem) : failure}
          </p>
          <Button
            size="sm"
            variant="ghost"
            disabled={busy}
            onClick={() => {
              setError("");
              setRetry((n) => n + 1);
            }}
          >
            {t("workspace.refresh")}
          </Button>
        </div>
      )}
      {savedPath && (
        <div role="status">
          <WorkspacePath key={savedPath} path={savedPath} label={t("workspace.saved")} />
        </div>
      )}
      {active && !failure && published && published === state?.main && (
        <p role="status" className="text-xs text-[var(--color-text-secondary)]">
          {t("workspace.published")}
        </p>
      )}
      {active && state?.available && (
        <>
          {options.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <SelectMenu
                ariaLabel={t("workspace.agent")}
                className="min-w-24 flex-1"
                value={selected}
                options={options}
                disabled={busy}
                onChange={setActor}
              />
              <Button
                size="sm"
                variant="secondary"
                disabled={busy || (!syncing && !!failure)}
                onClick={() => void run(syncing ? "pause" : "watch", { actor: selected })}
              >
                {t(syncing ? "workspace.pause" : "workspace.watch")}
              </Button>
            </div>
          )}
          {draftPath && (
            <div className="flex flex-wrap items-center gap-x-2">
              <div className="min-w-0 flex-1 basis-48">
                <WorkspacePath key={draftPath} path={draftPath} label={t("workspace.syncPath")} />
              </div>
              {bound || selectedActor?.external_session_id ? (
                <span role="status" className="text-xs text-[var(--color-text-muted)]">
                  {t(bound ? "workspace.bound" : "workspace.external")}
                </span>
              ) : (
                selectedActor &&
                isLocalDirectory(draftPath) && (
                  <WorkspaceConfirm
                    action="bind"
                    key={selected + draftPath}
                    disabled={busy}
                    message={t(
                      isWebModelRuntime(selectedActor.runtime)
                        ? "workspace.bindWebConfirm"
                        : "workspace.bindConfirm",
                      { name: selectedActor.title || selected },
                    )}
                    onConfirm={() => void run("bind")}
                  />
                )
              )}
            </div>
          )}
          <ul className="space-y-1">
            {branches.map((branch) => {
              const update = state.updates?.[branch];
              const expanded = expandedBranch === branch;
              const revision =
                branch === "main" ? state.main : (state.branches?.[branch] ?? update?.revision);
              return (
                <li key={branch} className="flex flex-wrap items-center gap-1">
                  <div className="mr-auto flex min-w-0 items-center gap-1.5">
                    <GitBranch
                      aria-hidden="true"
                      size={14}
                      className="shrink-0 text-[var(--color-text-muted)]"
                    />
                    <span className="break-all">{branch}</span>
                    {revision && (
                      <code title={revision} className="text-xs text-[var(--color-text-muted)]">
                        {revision.slice(0, 8)}
                      </code>
                    )}
                  </div>
                  {branch === "main" && state.update_available && (
                    <span
                      role="status"
                      className="text-xs font-medium text-[var(--color-text-secondary)]"
                    >
                      {t("workspace.newVersion")}
                    </span>
                  )}
                  {update && update.file_count > 0 && (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      className="gap-1 px-1.5"
                      aria-expanded={expanded}
                      onClick={() => setExpandedBranch(expanded ? "" : branch)}
                    >
                      {t("workspace.files", { count: update.file_count })}
                      <ChevronDown
                        size={12}
                        aria-hidden="true"
                        className={expanded ? "rotate-180" : ""}
                      />
                    </Button>
                  )}
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={busy}
                    onClick={() => void run("fetch", { branch })}
                  >
                    {t("workspace.fetch")}
                  </Button>
                  {canManage && branch !== "main" && (
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={busy}
                      onClick={() => void run("review", { branch })}
                    >
                      {t("workspace.review")}
                    </Button>
                  )}
                  {expanded && update && (
                    <div className="min-w-0 basis-full pl-5 text-xs text-[var(--color-text-secondary)]">
                      <ul className="max-h-36 overflow-auto overscroll-contain break-all font-mono">
                        {update.files.map((file) => (
                          <li key={file}>{file}</li>
                        ))}
                      </ul>
                      {update.file_count > update.files.length && (
                        <p>
                          {t("workspace.omitted", {
                            count: update.file_count - update.files.length,
                          })}
                        </p>
                      )}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
          {canManage && review && (
            <div className="space-y-2 motion-safe:animate-fade-in">
              <h4 className="break-all font-medium">{review.branch} → main</h4>
              <ul className="max-h-28 overflow-auto break-all font-mono text-xs text-[var(--color-text-secondary)]">
                {review.files.map((file) => (
                  <li key={file}>{file}</li>
                ))}
              </ul>
              {review.diff && (
                <pre
                  tabIndex={0}
                  className="workspace-diff max-h-72 overflow-auto overscroll-contain rounded-lg bg-[var(--diff-background-color)] py-2 text-xs leading-5 text-[var(--diff-text-color)]"
                >
                  <code className="block min-w-max">
                    {review.diff.split("\n").map((line, index) => {
                      const style =
                        line.startsWith("+++ ") || line.startsWith("--- ")
                          ? "font-semibold"
                          : line.startsWith("+")
                            ? "bg-[var(--diff-code-insert-background-color)]"
                            : line.startsWith("-")
                              ? "bg-[var(--diff-code-delete-background-color)]"
                              : "";
                      return (
                        <span className={`block px-3 ${style}`} key={index}>
                          {line || " "}
                        </span>
                      );
                    })}
                  </code>
                </pre>
              )}
              {review.truncated && <p className="text-xs">{t("workspace.truncated")}</p>}
              {!review.files.length && <p className="text-xs">{t("workspace.empty")}</p>}
              {stale && (
                <p role="alert" className="text-xs">
                  {t("workspace.stale")}
                </p>
              )}
              <WorkspaceConfirm
                action="publish"
                key={review.branch + review.at + review.expected}
                disabled={busy || !!failure || !!stale || !review.files.length}
                onClose={() => setReview(undefined)}
                onConfirm={() => {
                  const { branch, at, expected } = review;
                  void run("publish", { branch, at, expected });
                }}
              />
            </div>
          )}
        </>
      )}
    </section>
  );
}
