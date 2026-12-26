import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { NativeSessionTerminal } from "../../features/voice/NativeSessionTerminal";
import { useChatObscuringViewOnPhone } from "../../hooks/useChatObscuringView";
import { useCopyFeedback } from "../../hooks/useCopyFeedback";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useGroupStore, useUIStore } from "../../stores";
import type { Actor, GroupDoc } from "../../types";
import { normalizeAvatarBadge } from "../../utils/actorAvatarBadge";
import { ActorAvatar } from "../ActorAvatar";
import { TerminalIcon } from "../Icons";
import { Button } from "../ui/button";
import { ModalFrame } from "./ModalFrame";

export interface WorkspaceTrustDialogProps {
  groupId: string;
  groupDoc: GroupDoc | null;
  actors: Actor[];
  isDark: boolean;
  readOnly?: boolean;
}

function resolveActorWorkspacePath(actor: Actor, groupDoc: GroupDoc | null): string {
  const scopes = Array.isArray(groupDoc?.scopes) ? groupDoc.scopes : [];
  if (scopes.length === 0) return "";
  const preferredKey = String(actor.default_scope_key || groupDoc?.active_scope_key || "").trim();
  const matched = preferredKey
    ? scopes.find((scope) => String(scope.scope_key || "").trim() === preferredKey)
    : undefined;
  return String((matched ?? scopes[0])?.url || "").trim();
}

function confirmationToken(groupId: string, actor: Actor): string {
  return `${groupId}:${actor.id}`;
}

/**
 * 原地目录信任 / 初始设置确认弹窗：
 * 当当前工作组中有成员因首次访问未信任目录而停在受保护确认终端时，
 * 无需打断或切离当前聊天视图，在原地弹出极简确认框内嵌实时交互终端；
 * 信任状态仍由 Claude / 对应运行时自身进程落盘，确认后弹窗自动关闭并无缝接管。
 */
export function WorkspaceTrustDialog({
  groupId,
  groupDoc,
  actors,
  isDark,
  readOnly = false,
}: WorkspaceTrustDialogProps) {
  const { t } = useTranslation(["modals", "common"]);
  const copyWithFeedback = useCopyFeedback();
  const [dismissedKeys, setDismissedKeys] = useState<ReadonlySet<string>>(() => new Set());

  const activeTab = useUIStore((state) => state.activeTab);
  const workView = useUIStore((state) =>
    groupId ? (state.chatSessions[groupId]?.workView ?? "messages") : "messages",
  );
  const revealTerminal = useUIStore((state) => state.revealTerminal);

  const pendingActors = useMemo(() => {
    if (readOnly || !groupId) return [];
    return actors.filter(
      (actor) =>
        actor.runtime_confirmation_required === true &&
        actor.runtime_retired !== true &&
        !actor.internal_kind,
    );
  }, [actors, groupId, readOnly]);

  // 一旦某个成员退出待确认状态（确认完毕或已停止），清理其延后记录，保证未来新一次确认仍可弹出。
  useEffect(() => {
    setDismissedKeys((prev) => {
      if (prev.size === 0) return prev;
      const activeTokens = new Set(pendingActors.map((actor) => confirmationToken(groupId, actor)));
      let changed = false;
      const next = new Set<string>();
      for (const token of prev) {
        if (activeTokens.has(token)) {
          next.add(token);
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [groupId, pendingActors]);

  const visiblePending = useMemo(
    () => pendingActors.filter((actor) => !dismissedKeys.has(confirmationToken(groupId, actor))),
    [dismissedKeys, groupId, pendingActors],
  );
  const currentActor = visiblePending[0] ?? null;

  // 若用户已直接打开该成员的终端视图（桌面终端模式或手机成员终端 Tab），退让不弹出，避免双 WS 抢控制权。
  const viewingTerminalSurface =
    Boolean(currentActor) && (workView === "terminals" || activeTab === currentActor?.id);
  const isOpen = Boolean(currentActor) && !viewingTerminalSurface;

  useChatObscuringViewOnPhone(isOpen);

  const handleDismiss = useCallback(() => {
    if (!currentActor) return;
    const token = confirmationToken(groupId, currentActor);
    setDismissedKeys((prev) => {
      const next = new Set(prev);
      next.add(token);
      return next;
    });
  }, [currentActor, groupId]);

  // 终端聚焦时按 Esc 应发给内部 TUI，不误关确认弹窗。
  const handleEscape = useCallback(() => {
    if (typeof document !== "undefined" && document.activeElement?.closest(".xterm")) {
      return;
    }
    handleDismiss();
  }, [handleDismiss]);

  const { modalRef } = useModalA11y(isOpen, handleEscape);

  const actorId = currentActor?.id ?? "";
  const buildWebSocketUrl = useCallback(
    (query: string) => {
      const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
      const base = `${protocol}//${window.location.host}/api/v1/groups/${encodeURIComponent(groupId)}/actors/${encodeURIComponent(actorId)}/term`;
      return query ? `${base}?${query}` : base;
    },
    [actorId, groupId],
  );

  const handleOpenInTerminal = useCallback(() => {
    if (!currentActor) return;
    handleDismiss();
    revealTerminal(groupId, currentActor.id);
  }, [currentActor, groupId, handleDismiss, revealTerminal]);

  const handleStatusChange = useCallback(() => {
    if (!groupId) return;
    void useGroupStore.getState().refreshActors(groupId);
  }, [groupId]);

  if (!isOpen || !currentActor) return null;

  const isHermesSetup = currentActor.runtime === "hermes";
  const actorLabel = currentActor.title || currentActor.id;
  const workspacePath = resolveActorWorkspacePath(currentActor, groupDoc);
  const badge = normalizeAvatarBadge(currentActor.avatar_badge);

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={handleDismiss}
      titleId="workspace-trust-dialog-title"
      title={
        <div className="flex min-w-0 items-center gap-2.5">
          <ActorAvatar
            avatarUrl={currentActor.avatar_url || undefined}
            avatarBadge={badge || undefined}
            runtime={currentActor.runtime || undefined}
            title={actorLabel}
            isDark={isDark}
            sizeClassName="h-6 w-6"
            textClassName="text-xs"
          />
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="truncate text-base font-semibold text-[var(--color-text-primary)]">
                {isHermesSetup
                  ? t("modals:workspaceTrust.setupTitle", { name: actorLabel })
                  : t("modals:workspaceTrust.title", { name: actorLabel })}
              </span>
              {visiblePending.length > 1 ? (
                <span className="shrink-0 rounded-full border border-[var(--glass-border-subtle)] px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-[var(--color-text-muted)]">
                  1 / {visiblePending.length}
                </span>
              ) : null}
            </div>
          </div>
        </div>
      }
      closeAriaLabel={t("common:close")}
      panelClassName="w-full h-full sm:h-auto sm:max-w-2xl sm:mt-10 sm:max-h-[calc(100dvh-5rem)]"
      modalRef={modalRef}
      footerActions={
        <div className="flex w-full flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            <span
              aria-hidden="true"
              className="inline-block h-2 w-2 shrink-0 rounded-full bg-amber-500 animate-pulse motion-reduce:animate-none"
            />
            <span>{t("modals:workspaceTrust.waitingAutoClose")}</span>
          </div>
          <div className="flex items-center justify-end gap-2">
            <Button type="button" variant="outline" size="sm" onClick={handleOpenInTerminal}>
              <TerminalIcon size={14} aria-hidden="true" />
              <span>{t("modals:workspaceTrust.openTerminal")}</span>
            </Button>
            <Button type="button" variant="secondary" size="sm" onClick={handleDismiss}>
              {t("modals:workspaceTrust.later")}
            </Button>
          </div>
        </div>
      }
    >
      <div className="flex min-h-0 flex-1 flex-col bg-[var(--color-bg-primary)]">
        <div className="shrink-0 space-y-2 border-b border-[var(--glass-border-subtle)] px-5 py-3.5 sm:px-6">
          {workspacePath ? (
            <div className="flex items-center justify-between gap-2 rounded-lg border border-[var(--glass-border-subtle)] bg-black/[0.025] px-3 py-1.5 dark:bg-white/[0.03]">
              <span
                title={workspacePath}
                data-workspace-trust-path
                className="min-w-0 flex-1 truncate font-mono text-xs text-[var(--color-text-primary)]"
              >
                {workspacePath}
              </span>
              <button
                type="button"
                onClick={() =>
                  void copyWithFeedback(workspacePath, {
                    successMessage: t("common:copied"),
                    errorMessage: t("common:copyFailed"),
                  })
                }
                className="shrink-0 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:text-[var(--color-text-primary)]"
              >
                {t("common:copy")}
              </button>
            </div>
          ) : null}
          <p className="text-xs leading-5 text-[var(--color-text-secondary)]">
            {isHermesSetup
              ? t("modals:workspaceTrust.setupDescription")
              : t("modals:workspaceTrust.description")}
          </p>
        </div>

        <div
          data-workspace-trust-terminal={currentActor.id}
          className="h-[min(420px,52vh)] min-h-[260px] flex-1 overflow-hidden"
        >
          <NativeSessionTerminal
            generation={currentActor.id}
            scopeId={groupId}
            isVisible={isOpen}
            isRunning
            runtime={currentActor.runtime}
            buildWebSocketUrl={buildWebSocketUrl}
            onStatusChange={handleStatusChange}
            disconnectedTitle={t("modals:workspaceTrust.terminalClosed")}
            lifecycleHint={t("modals:workspaceTrust.terminalHint")}
            rejectedHint={t("modals:workspaceTrust.terminalClosedHint")}
            reconnectHint={t("modals:workspaceTrust.terminalClosedHint")}
            renderFooter={() => null}
          />
        </div>
      </div>
    </ModalFrame>
  );
}
