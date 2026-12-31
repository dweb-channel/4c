import { useEffect, useRef, useState } from "react";
import { GitBranch, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ActorAvatar } from "../../components/ActorAvatar";
import { isGroupCloneWorking, type GroupCloneSummary } from "../../services/api/groupClones";
import { classNames } from "../../utils/classNames";

export interface GroupCloneTopTabProps {
  clone: GroupCloneSummary;
  sourceChetId?: string | null;
  isActive: boolean;
  unread: boolean;
  isDark: boolean;
  readOnly?: boolean;
  embedded?: boolean;
  onSelect: (cloneId: string) => void;
  onRename: (cloneId: string, title: string) => void;
  onRequestClose: (clone: GroupCloneSummary) => void;
}

/**
 * 工作组顶栏中的单个独立分身 Tab：
 * 展示源成员头像与分身角标、并发工作绿点、未读微点、双击行内改名与紧凑关闭按钮。
 */
export function GroupCloneTopTab({
  clone,
  sourceChetId,
  isActive,
  unread,
  isDark,
  readOnly = false,
  embedded = false,
  onSelect,
  onRename,
  onRequestClose,
}: GroupCloneTopTabProps) {
  const { t } = useTranslation("chat");
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement | null>(null);
  const tabRef = useRef<HTMLDivElement | null>(null);
  const composingRef = useRef(false);

  useEffect(() => {
    if (editing) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [editing]);

  useEffect(() => {
    if (!isActive) return;
    tabRef.current?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
  }, [isActive]);

  const working = isGroupCloneWorking(clone);
  const label = clone.title.trim() || t("groupClones.untitled");

  const startRename = () => {
    if (readOnly) return;
    setDraft(clone.title);
    setEditing(true);
  };

  const commitRename = () => {
    const trimmed = draft.trim();
    setEditing(false);
    if (trimmed !== clone.title.trim()) {
      onRename(clone.id, trimmed);
    }
  };

  return (
    <div
      ref={tabRef}
      data-group-clone-tab={clone.id}
      className={classNames(
        "group/member-tab group/clone-tab relative inline-flex shrink-0 items-center rounded-full transition-colors",
        embedded ? "h-[1.95rem]" : "h-8 pointer-coarse:h-10",
        isActive
          ? "bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)] shadow-[var(--glass-tab-shadow-active)] ring-1 ring-[var(--glass-border-subtle)]"
          : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)]/60 hover:text-[var(--color-text-primary)]",
      )}
    >
      {editing ? (
        <input
          ref={inputRef}
          type="text"
          value={draft}
          maxLength={60}
          aria-label={t("groupClones.rename")}
          data-group-clone-rename-input={clone.id}
          onChange={(event) => setDraft(event.target.value)}
          onCompositionStart={() => {
            composingRef.current = true;
          }}
          onCompositionEnd={() => {
            composingRef.current = false;
          }}
          onBlur={commitRename}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              if (composingRef.current || event.nativeEvent.isComposing) return;
              event.preventDefault();
              commitRename();
            } else if (event.key === "Escape") {
              event.preventDefault();
              setEditing(false);
            }
          }}
          className="mx-1.5 h-6 w-28 rounded border border-[var(--color-border-secondary)] bg-[var(--color-bg-primary)] px-1.5 text-xs font-medium text-[var(--color-text-primary)] outline-none"
        />
      ) : (
        <button
          type="button"
          role="tab"
          aria-selected={isActive}
          data-group-tab-clone={clone.id}
          data-group-tab-active={isActive ? "primary" : undefined}
          title={`${label} · ${t("groupClones.fromMember", { name: clone.source.actor_title })}`}
          onClick={() => onSelect(clone.id)}
          onDoubleClick={startRename}
          className={classNames(
            "inline-flex h-full !min-h-0 !min-w-0 max-w-[10.5rem] items-center gap-1.5 rounded-full px-2 text-xs font-medium no-underline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)]",
            !readOnly && (isActive ? "pr-1" : "pointer-fine:pr-1"),
          )}
        >
          <span className="relative inline-flex shrink-0 items-center">
            <ActorAvatar
              avatarUrl={clone.source.avatar_url ?? undefined}
              avatarBadge={clone.source.avatar_badge ?? undefined}
              chetId={sourceChetId}
              chetWorking={working}
              runtime={clone.runtime || clone.source.runtime}
              title={clone.source.actor_title}
              isDark={isDark}
              sizeClassName="h-4 w-4"
            />
            <span
              aria-hidden="true"
              className="absolute -bottom-0.5 -right-0.5 inline-flex h-2.5 w-2.5 items-center justify-center rounded-full bg-[var(--color-bg-primary)] text-[var(--color-text-secondary)] ring-1 ring-[var(--glass-border-subtle)]"
            >
              <GitBranch size={7} strokeWidth={2.4} />
            </span>
          </span>
          {working ? (
            <span
              aria-hidden="true"
              data-group-clone-working={clone.id}
              className="h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-emerald-500 dark:bg-emerald-400"
            />
          ) : null}
          <span className="truncate leading-none">{label}</span>
          {unread ? (
            <span
              aria-hidden="true"
              data-group-clone-unread={clone.id}
              className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-accent-primary)]"
            />
          ) : null}
        </button>
      )}

      {!readOnly && !editing ? (
        <button
          type="button"
          data-group-clone-close={clone.id}
          aria-label={t("groupClones.closeTab", { title: label })}
          title={t("groupClones.closeTab", { title: label })}
          onClick={(event) => {
            event.stopPropagation();
            onRequestClose(clone);
          }}
          className={classNames(
            "relative mr-1 inline-flex h-5 w-5 !min-h-0 !min-w-0 shrink-0 items-center justify-center rounded text-[var(--color-text-tertiary)] transition-opacity after:absolute after:-inset-1.5 after:content-[''] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] focus-visible:opacity-100",
            isActive
              ? "opacity-75 hover:opacity-100"
              : "opacity-0 pointer-coarse:hidden group-hover/clone-tab:opacity-75 group-hover/clone-tab:hover:opacity-100",
          )}
        >
          <X size={12} strokeWidth={2} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}
