import {
  memo,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { Hourglass, Mail, PencilLine } from "lucide-react";

import { ActorAvatar } from "../../components/ActorAvatar";
import { AvatarPresenceFrame } from "../../components/AvatarPresenceFrame";
import {
  EditIcon,
  PlayIcon,
  PlusIcon,
  RefreshIcon,
  SettingsIcon,
  StopIcon,
  TerminalIcon,
  TrashIcon,
  WorkMessagesIcon,
} from "../../components/Icons";
import { useGroupMenu, type GroupMenuActionItem } from "../../components/layout/useGroupMenu";
import { ScrollFade } from "../../components/ScrollFade";
import { MemberUsagePopover } from "../../components/usage/MemberUsagePopover";
import { useVoiceCallMarks } from "../../features/codexVoice/useVoiceCallTargetMarks";
import { VoiceCallTargetBadge } from "../../features/codexVoice/voiceCallMark";
import { GROUP_TERMINAL_TAB } from "../../features/groupTerminal/groupTerminalAccess";
import { GroupCloneTopTab } from "../../features/groupClones/GroupCloneTopTab";
import type { GroupCloneSummary } from "../../services/api/groupClones";
import { useActorDisplayState } from "../../hooks/useActorDisplayState";
import { useStartupInputWaiting } from "../../hooks/useStartupInputWaiting";
import { useGroupStore } from "../../stores";
import { usePublishLiveWorkPhases } from "../../stores/useLiveWorkPhaseStore";
import { isRetiredRuntime, type Actor } from "../../types";
import { classNames } from "../../utils/classNames";
import { actorHasTerminalPane, hasManagedRuntimeOutput } from "../../utils/headlessRuntimeSupport";
import { manualStartHintShown } from "../../utils/manualStartHint";
import { nativeSessionStatusKey } from "../../utils/nativeSessionStatus";
import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";
import { getRuntimeRingTone, type RuntimeRingTone } from "../../utils/runtimeRingTone";
import {
  getTerminalProgramReport,
  terminalProgramStatusLabelKey,
} from "../../utils/terminalProgramStatus";
import { UNOBSERVABLE_WORKING_STATE } from "../../utils/terminalWorkingState";
import { webModelDeliveryAttention } from "../../utils/webModelDeliveryStatus";
import type { LiveWorkCard } from "./liveWorkCards";
import { buildRuntimeDockItems, type RuntimeDockItem } from "./runtimeDockItems";

function getRuntimeStatusLabel(
  isRunning: boolean,
  workingState: string,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  if (workingState === UNOBSERVABLE_WORKING_STATE)
    return t("statusUnknown", { defaultValue: "Unknown" });
  if (!isRunning) return t("stopped", { defaultValue: "Stopped" });
  if (workingState === "working") return t("working", { defaultValue: "Working" });
  if (workingState === "waiting") return t("waiting", { defaultValue: "Waiting" });
  if (workingState === "stuck") return t("stuck", { defaultValue: "Stuck" });
  if (workingState === "error") return t("error", { defaultValue: "Error" });
  return t("running", { defaultValue: "Running" });
}

function getLiveWorkBadgeLabel(
  card: LiveWorkCard,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  if (card.phase === "failed") return t("liveWorkPhaseFailed", { defaultValue: "Failed" });
  if (card.phase === "pending") return t("liveWorkPhaseQueued", { defaultValue: "Queued" });
  if (card.phase === "streaming") return t("liveWorkPhaseWorking", { defaultValue: "Working" });
  if (card.phase === "completed") return t("liveWorkPhaseCompleted", { defaultValue: "Recent" });
  return t("liveWorkPhaseWorking", { defaultValue: "Working" });
}

function resolveLiveSyncState(
  actorId: string,
  liveTurnSync?: { activeActorIds: ReadonlySet<string>; settledActorIds: ReadonlySet<string> },
): "active" | "settled" | null {
  if (!liveTurnSync) return null;
  if (liveTurnSync.settledActorIds.has(actorId)) return "settled";
  if (liveTurnSync.activeActorIds.has(actorId)) return "active";
  return null;
}

/** 顶部成员 Tab 右键菜单、双击原地改名与选中态 `⋯` 快捷操作回调。 */
export interface ActorTabActions {
  busy?: string;
  onEdit?: (actor: Actor) => void;
  onRename?: (actor: Actor, title: string) => Promise<boolean> | boolean;
  onToggleEnabled?: (actor: Actor, isRunning?: boolean) => void;
  onRelaunch?: (actor: Actor) => void;
  onRemove?: (actor: Actor) => void;
}

function GroupTopMemberTabView({
  groupId,
  item,
  isDark,
  readOnly = false,
  actorStatusProvisional,
  messagesActive,
  activeMode,
  liveSyncState = null,
  embedded = false,
  actorActions,
  skipScrollIntoViewRef,
  onSelect,
}: {
  groupId: string;
  item: RuntimeDockItem;
  isDark: boolean;
  readOnly?: boolean;
  actorStatusProvisional: boolean;
  messagesActive: boolean;
  /** primary: 当前单页选中或分屏焦点；visible: 分屏同屏显示中；none: 未在当前屏 */
  activeMode: "primary" | "visible" | "none";
  /** 与聊天流 InlineLiveTurn 生命周期同步，避免回复落盘后绿点滞留。 */
  liveSyncState?: "active" | "settled" | null;
  embedded?: boolean;
  actorActions?: ActorTabActions;
  /** 用户直接点击 Tab 本身时跳过 scrollIntoView，避免鼠标底下的整排 Tab 突然跳动。 */
  skipScrollIntoViewRef: { current: string | null };
  onSelect: (actorId: string) => void;
}) {
  const { t } = useTranslation(["chat", "actors", "common"]);
  const statusId = useId();
  const rowRef = useRef<HTMLDivElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const renameCommitRef = useRef(false);
  const renameComposingRef = useRef(false);
  const [renaming, setRenaming] = useState(false);
  const [renameDraft, setRenameDraft] = useState("");
  const [renameSaving, setRenameSaving] = useState(false);
  const { isRunning, workingState } = useActorDisplayState({
    groupId,
    actor: item.actor,
    actorStatusProvisional,
  });
  const retired = Boolean(item.actor.runtime_retired) || isRetiredRuntime(item.actor.runtime);
  const isBusy = Boolean(actorActions?.busy && actorActions.busy.includes(item.actorId));
  const canRename = !readOnly && Boolean(actorActions?.onRename) && !isBusy;

  const startRename = useCallback(() => {
    if (!canRename) return;
    renameCommitRef.current = false;
    renameComposingRef.current = false;
    setRenameDraft(item.actorLabel);
    setRenaming(true);
  }, [canRename, item.actorLabel]);

  const cancelRename = useCallback(() => {
    renameCommitRef.current = true;
    setRenaming(false);
    setRenameDraft("");
  }, []);

  const commitRename = useCallback(async () => {
    if (renameCommitRef.current || !actorActions?.onRename) return;
    renameCommitRef.current = true;
    const trimmed = renameDraft.trim();
    if (!trimmed || trimmed === item.actorLabel) {
      setRenaming(false);
      setRenameDraft("");
      return;
    }
    setRenameSaving(true);
    try {
      await actorActions.onRename(item.actor, trimmed);
    } finally {
      setRenameSaving(false);
      setRenaming(false);
      setRenameDraft("");
    }
  }, [actorActions, item.actor, item.actorLabel, renameDraft]);

  useEffect(() => {
    if (!renaming) return;
    const input = renameInputRef.current;
    if (!input) return;
    input.focus();
    input.select();
  }, [renaming]);

  useEffect(() => {
    setRenaming(false);
    setRenameDraft("");
  }, [groupId, item.actorId]);

  const menuActions = useMemo<GroupMenuActionItem[]>(() => {
    if (readOnly || !actorActions) return [];
    const actions: GroupMenuActionItem[] = [];
    if (actorActions.onRename) {
      actions.push({
        label: t("common:rename"),
        icon: <PencilLine size={14} strokeWidth={1.65} />,
        disabled: isBusy,
        section: "edit",
        itemKey: "rename-actor",
        // 等待菜单收起并归还焦点后再开启内联输入框，避免 focus-restore 触发输入框提前失焦。
        onClick: () => {
          if (typeof window !== "undefined" && typeof window.requestAnimationFrame === "function") {
            window.requestAnimationFrame(() => startRename());
          } else {
            startRename();
          }
        },
      });
    }
    if (actorActions.onEdit) {
      actions.push({
        label: t("common:edit"),
        icon: <EditIcon size={14} strokeWidth={1.65} />,
        disabled: isBusy,
        section: "edit",
        itemKey: "edit-actor",
        onClick: () => actorActions.onEdit?.(item.actor),
      });
    }
    if (actorActions.onToggleEnabled) {
      if (isRunning) {
        actions.push({
          label: t("actors:quit"),
          icon: <StopIcon size={14} strokeWidth={1.65} />,
          disabled: isBusy,
          section: "run",
          itemKey: "stop-actor",
          onClick: () => actorActions.onToggleEnabled?.(item.actor, true),
        });
      } else if (!retired && !item.actor.fallback_switching) {
        actions.push({
          label: t("actors:launch"),
          icon: <PlayIcon size={14} strokeWidth={1.65} />,
          disabled: isBusy,
          section: "run",
          itemKey: "launch-actor",
          onClick: () => actorActions.onToggleEnabled?.(item.actor, false),
        });
      }
    }
    if (actorActions.onRelaunch && isRunning && !retired) {
      actions.push({
        label: t("actors:relaunch"),
        icon: <RefreshIcon size={14} strokeWidth={1.65} />,
        disabled: isBusy,
        section: "run",
        itemKey: "relaunch-actor",
        onClick: () => actorActions.onRelaunch?.(item.actor),
      });
    }
    if (actorActions.onRemove) {
      actions.push({
        label: t("common:remove"),
        icon: <TrashIcon size={14} strokeWidth={1.65} />,
        disabled: isBusy,
        tone: "danger",
        section: "danger",
        itemKey: "remove-actor",
        onClick: () => actorActions.onRemove?.(item.actor),
      });
    }
    return actions;
  }, [actorActions, isBusy, isRunning, item.actor, readOnly, retired, startRename, t]);
  const menuLabel = `${item.actorLabel} · ${t("actors:editAgentConfig", { defaultValue: "Actions" })}`;
  const groupState = useGroupStore((state) =>
    state.groupDoc?.group_id === groupId ? state.groupDoc.state : undefined,
  );
  const startupWaiting = useStartupInputWaiting(groupId, item.actor);
  const inVoiceCall = useVoiceCallMarks(groupId, item.actorId);
  const inVoiceCallLabel = inVoiceCall ? t("chat:voiceCall.inCall") : "";
  const baseRingTone = getRuntimeRingTone(item, isRunning, workingState, startupWaiting);
  const ringTone: RuntimeRingTone =
    liveSyncState === "settled" && baseRingTone === "active"
      ? "idle"
      : liveSyncState === "active" && isRunning && baseRingTone === "idle"
        ? "active"
        : baseRingTone;
  const working =
    ringTone === "active" &&
    (Boolean(item.actor.fallback_switching) ||
      liveSyncState === "active" ||
      workingState === "working" ||
      item.liveWorkCard?.phase === "streaming");
  const isStopped = ringTone === "stopped";
  const isAttention = ringTone === "attention";

  const useRuntimeStatus =
    hasManagedRuntimeOutput(item.actor) ||
    workingState === "error" ||
    workingState === UNOBSERVABLE_WORKING_STATE;
  const nativeStatusKey = item.actor.external_session_id
    ? nativeSessionStatusKey(item.actor, groupState)
    : null;
  const confirmationKeys = runtimeConfirmationKeys(
    item.actor.runtime,
    item.actor.runtime_confirmation_pause_reason,
  );
  const terminalReport = getTerminalProgramReport(item.actor);
  const statusLabel = (() => {
    if (item.actor.fallback_switching) return t("actors:fallback.switching");
    if (item.actor.runtime_retired) return t("actors:runtimeDetection.retired");
    if (item.actor.runtime_confirmation_required) return t(`actors:${confirmationKeys.pending}`);
    if (startupWaiting) {
      const wait = t("actors:runtimeStartupInputPending");
      return terminalReport?.state === "blocked"
        ? `${wait}\n${t(`actors:${terminalProgramStatusLabelKey(terminalReport)}`)}`
        : wait;
    }
    if (item.actor.runtime_confirmation_paused === true)
      return t(`actors:${confirmationKeys.paused}`);
    if (manualStartHintShown(item.actor, isRunning)) return t("actors:runtimeManualStartRequired");
    const deliveryAttention = webModelDeliveryAttention(item.actor, isRunning);
    if (deliveryAttention) return t(`chat:webModelDelivery.activity.${deliveryAttention}`);
    if (nativeStatusKey) {
      return t(nativeStatusKey.includes(":") ? nativeStatusKey : `actors:${nativeStatusKey}`);
    }
    if (terminalReport) return t(`actors:${terminalProgramStatusLabelKey(terminalReport)}`);
    if (liveSyncState === "settled") {
      return getRuntimeStatusLabel(isRunning, "idle", (key, options) =>
        t(key === "error" ? "common:error" : `actors:${key}`, options),
      );
    }
    if (item.liveWorkCard && !useRuntimeStatus) {
      return getLiveWorkBadgeLabel(item.liveWorkCard, (key, options) => t(`chat:${key}`, options));
    }
    return getRuntimeStatusLabel(isRunning, workingState, (key, options) =>
      t(key === "error" ? "common:error" : `actors:${key}`, options),
    );
  })();

  const observationError = String(item.actor.runtime_observation_error || "").trim();
  const queuedCount = Math.max(0, Number(item.webModelQueuedCount || 0));
  const queuedLabel =
    queuedCount > 0
      ? t("chat:runtimeDockQueuedForNextTurn", {
          count: queuedCount,
          defaultValue: `${queuedCount} queued for next turn`,
        })
      : "";
  const mailCount = item.unreadCount;
  const mailLabel =
    mailCount > 0
      ? t("chat:runtimeDockUnreadMailNoAge", {
          count: mailCount,
          defaultValue: `${mailCount} unread mail`,
        })
      : "";

  const tooltip = [
    item.actorLabel,
    statusLabel,
    inVoiceCallLabel,
    queuedLabel,
    mailLabel,
    observationError,
  ]
    .filter(Boolean)
    .join(" · ");

  // 仅在外部触发跳转（例如点击消息头像）且该 Tab 确实不在可见区域时滚入视口；
  // 用户直接点击顶栏 Tab 时不自动改 scrollLeft，避免鼠标底下的 Tab 栏横向跳动。
  useEffect(() => {
    if (activeMode !== "primary") return;
    if (skipScrollIntoViewRef.current === item.actorId) {
      skipScrollIntoViewRef.current = null;
      return;
    }
    rowRef.current?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
  }, [activeMode, item.actorId, skipScrollIntoViewRef]);

  const statusShortLine = statusLabel.split("\n")[0] || "";
  const menuHeader = (
    <div className="flex items-center gap-2.5">
      <ActorAvatar
        avatarUrl={item.actor.avatar_url || undefined}
        avatarBadge={item.actor.avatar_badge || undefined}
        chetId={item.actor.chet?.id}
        chetWorking={working}
        chetState={isStopped ? "sleep" : working ? "work" : "idle"}
        runtime={item.runtime}
        title={item.actorLabel}
        isDark={isDark}
        sizeClassName="h-7 w-7"
        textClassName="text-xs"
        className={classNames(
          "shrink-0",
          item.actor.chet
            ? "rounded-full"
            : "rounded-lg ring-1 ring-black/[0.06] dark:ring-white/[0.08]",
          isStopped && "opacity-60 grayscale-[35%]",
        )}
      />
      <div className="min-w-0 flex-1">
        <div className="truncate text-[13px] font-semibold leading-tight text-[var(--color-text-primary)]">
          {item.actorLabel}
        </div>
        <div className="mt-1 flex items-center gap-1.5 text-[11px] leading-none text-[var(--color-text-tertiary)]">
          <span
            aria-hidden="true"
            className={classNames(
              "h-1.5 w-1.5 shrink-0 rounded-full",
              isAttention
                ? "bg-amber-500 dark:bg-amber-400"
                : isStopped
                  ? "bg-[var(--color-text-tertiary)]/55"
                  : working
                    ? "bg-emerald-500 animate-pulse dark:bg-emerald-400"
                    : "bg-emerald-500/80 dark:bg-emerald-400/80",
            )}
          />
          <span className="truncate">{statusShortLine}</span>
          {item.runtime ? (
            <>
              <span aria-hidden="true" className="opacity-50">
                ·
              </span>
              <span className="truncate font-mono text-[10.5px] opacity-85">{item.runtime}</span>
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
  const menu = useGroupMenu(menuLabel, menuActions, {
    header: menuHeader,
    panelClassName: "w-[224px]",
  });

  const selected = activeMode !== "none";

  const avatarVisual = (
    <AvatarPresenceFrame
      tone={isAttention ? "attention" : working ? "working" : null}
      sizeClassName="h-[24px] w-[24px]"
      ringDataAttrs={
        isAttention || working
          ? { "data-member-tab-dot": isAttention ? "attention" : "working" }
          : undefined
      }
    >
      <ActorAvatar
        avatarUrl={item.actor.avatar_url || undefined}
        avatarBadge={item.actor.avatar_badge || undefined}
        chetId={item.actor.chet?.id}
        chetWorking={working}
        chetState={isStopped ? "sleep" : working ? "work" : "idle"}
        runtime={item.runtime}
        title={item.actorLabel}
        isDark={isDark}
        sizeClassName="h-[18px] w-[18px]"
        textClassName="text-[10px]"
        className={classNames("rounded-full", isStopped && "opacity-50 grayscale-[40%]")}
      />
      {inVoiceCall ? (
        <VoiceCallTargetBadge
          small
          label={inVoiceCallLabel}
          className="pointer-events-none absolute -bottom-0.5 -left-0.5 z-10"
        />
      ) : null}
    </AvatarPresenceFrame>
  );

  return (
    <>
      <div
        ref={rowRef}
        className={classNames(
          "group/member-tab relative inline-flex shrink-0 items-center rounded-full font-medium transition-colors",
          embedded ? "h-[1.95rem]" : "h-8 pointer-coarse:h-10",
          activeMode === "primary"
            ? "bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)] shadow-[var(--glass-tab-shadow-active)] ring-1 ring-[var(--glass-border-subtle)]"
            : activeMode === "visible"
              ? "bg-[var(--glass-tab-bg)]/70 text-[var(--color-text-primary)]"
              : isStopped
                ? "text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg)]/60 hover:text-[var(--color-text-secondary)]"
                : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)]/60 hover:text-[var(--color-text-primary)]",
        )}
        onContextMenu={!renaming && menu.available ? menu.onContextMenu : undefined}
      >
        {renaming ? (
          <div
            data-group-tab-member={item.actorId}
            data-group-tab-renaming="true"
            className="inline-flex h-full !min-w-0 shrink-0 items-center gap-1.5 rounded-full pl-1.5 pr-1 sm:pl-2"
          >
            {avatarVisual}
            <input
              ref={renameInputRef}
              type="text"
              value={renameDraft}
              maxLength={60}
              disabled={renameSaving}
              aria-label={t("common:rename")}
              data-group-tab-member-rename-input={item.actorId}
              onChange={(event) => setRenameDraft(event.target.value)}
              onCompositionStart={() => {
                renameComposingRef.current = true;
              }}
              onCompositionEnd={() => {
                renameComposingRef.current = false;
              }}
              onBlur={() => {
                void commitRename();
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  if (renameComposingRef.current || event.nativeEvent.isComposing) return;
                  event.preventDefault();
                  void commitRename();
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  cancelRename();
                }
              }}
              className={classNames(
                "h-6 w-[7.5rem] rounded-md border border-[var(--color-border-secondary)] bg-[var(--color-bg-primary)] px-1.5 text-xs font-medium text-[var(--color-text-primary)] outline-none transition-colors focus:border-[var(--color-text-secondary)]",
                renameSaving && "opacity-60",
              )}
            />
          </div>
        ) : (
          <MemberUsagePopover
            label={tooltip}
            usage={item.actor.usage_limits}
            suppressed={menu.open}
          >
            {(getReferenceProps, setReference) => (
              <button
                ref={(node) => {
                  buttonRef.current = node;
                  setReference(node);
                }}
                type="button"
                role="tab"
                aria-selected={selected}
                data-group-tab-member={item.actorId}
                data-group-tab-active={activeMode !== "none" ? activeMode : undefined}
                data-tone={ringTone}
                className="inline-flex h-full !min-w-0 shrink-0 items-center gap-1.5 rounded-full px-2 text-xs focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)] sm:px-2.5"
                {...getReferenceProps({
                  onClick: () => {
                    skipScrollIntoViewRef.current = item.actorId;
                    onSelect(item.actorId);
                  },
                  onDoubleClick: canRename
                    ? (event) => {
                        event.preventDefault();
                        startRename();
                      }
                    : undefined,
                  onContextMenu: menu.available ? menu.onContextMenu : undefined,
                  onKeyDown: menu.available
                    ? (event) => {
                        menu.onKeyDown(event);
                      }
                    : undefined,
                  "aria-label": messagesActive
                    ? item.actorLabel
                    : item.runner === "headless"
                      ? t("chat:runtimeDockOpenLiveWork", {
                          name: item.actorLabel,
                          defaultValue: `Open live work for ${item.actorLabel}`,
                        })
                      : t("chat:runtimeDockOpenTerminal", {
                          name: item.actorLabel,
                          defaultValue: `Open terminal for ${item.actorLabel}`,
                        }),
                  "aria-describedby": statusId,
                })}
              >
                {avatarVisual}
                <span className="max-w-[7.5rem] truncate leading-normal">{item.actorLabel}</span>
                {mailCount > 0 ? (
                  <span
                    aria-hidden="true"
                    data-tab-badge="mail"
                    className={classNames(
                      "inline-flex h-4 items-center gap-0.5 rounded-full px-1 text-[10px] font-semibold leading-none tabular-nums",
                      isDark ? "bg-amber-950/90 text-amber-200" : "bg-amber-100 text-amber-900",
                    )}
                  >
                    <Mail className="h-2.5 w-2.5 shrink-0" strokeWidth={2} />
                    {mailCount > 99 ? "99+" : mailCount}
                  </span>
                ) : null}
                {queuedCount > 0 ? (
                  <span
                    aria-hidden="true"
                    data-tab-badge="queue"
                    className="inline-flex h-4 items-center gap-0.5 rounded-full bg-[var(--glass-tab-bg)] px-1 text-[10px] font-semibold leading-none tabular-nums text-[var(--color-text-secondary)]"
                  >
                    <Hourglass className="h-2.5 w-2.5 shrink-0" strokeWidth={2} />
                    {queuedCount > 99 ? "99+" : queuedCount}
                  </span>
                ) : null}
                <span id={statusId} className="sr-only">
                  {tooltip}
                </span>
              </button>
            )}
          </MemberUsagePopover>
        )}
      </div>
      {menu.menu}
    </>
  );
}

const GroupTopMemberTab = memo(
  GroupTopMemberTabView,
  (prev, next) =>
    prev.groupId === next.groupId &&
    prev.item.actor === next.item.actor &&
    prev.item.liveWorkCard === next.item.liveWorkCard &&
    prev.item.actorId === next.item.actorId &&
    prev.item.actorLabel === next.item.actorLabel &&
    prev.item.runtime === next.item.runtime &&
    prev.item.runner === next.item.runner &&
    prev.item.webModelQueuedCount === next.item.webModelQueuedCount &&
    prev.item.unreadCount === next.item.unreadCount &&
    prev.isDark === next.isDark &&
    prev.readOnly === next.readOnly &&
    prev.actorStatusProvisional === next.actorStatusProvisional &&
    prev.messagesActive === next.messagesActive &&
    prev.activeMode === next.activeMode &&
    prev.liveSyncState === next.liveSyncState &&
    prev.embedded === next.embedded &&
    prev.actorActions === next.actorActions &&
    prev.skipScrollIntoViewRef === next.skipScrollIntoViewRef &&
    prev.onSelect === next.onSelect,
);

export interface GroupTopTabsBarProps {
  groupId: string;
  actors: Actor[];
  liveWorkCards: LiveWorkCard[];
  /** 与聊天流实时回合同步（启动/收口同帧生效）。 */
  liveTurnSync?: { activeActorIds: ReadonlySet<string>; settledActorIds: ReadonlySet<string> };
  isDark: boolean;
  readOnly?: boolean;
  actorStatusProvisional: boolean;
  /** 当前是否处于消息视图（false 表示处于 TUI 终端视图）。 */
  messagesActive: boolean;
  /** 当前选中的成员 ID；为 null 表示停留在「消息」群聊 Tab（或工作组共享终端）。 */
  activeMemberId: string | null;
  /** 终端视图下当前页正在展示的窗格 ID 列表（成员 ID 或 GROUP_TERMINAL_TAB）。 */
  shownPaneIds: readonly string[];
  /** 终端视图下主高亮的窗格 ID（单页模式即为当前窗格；分屏模式为最近选中/聚焦窗格）。 */
  primaryPaneId: string | null;
  unreadCount: number;
  terminal: { running: boolean } | null;
  pager?: ReactNode;
  /** 当直接嵌入主顶栏时去掉自身底边框与外侧水平留白，并填满主顶栏高度。 */
  embedded?: boolean;
  onSelectMessages: () => void;
  onSelectActor: (actorId: string) => void;
  /** 切换当前成员的「对话 ↔ TUI」模式，或在「消息」Tab 下打开/切回工作组共享终端。 */
  onToggleTuiMode: () => void;
  actorActions?: ActorTabActions;
  onAddAgent?: () => void;
  /** 当前工作组下的独立分身 Tab 列表。 */
  clones?: readonly GroupCloneSummary[];
  activeCloneId?: string | null;
  unreadCloneIds?: ReadonlySet<string>;
  onSelectClone?: (cloneId: string) => void;
  onRenameClone?: (cloneId: string, title: string) => void;
  onRequestCloseClone?: (clone: GroupCloneSummary) => void;
}

/**
 * 工作组顶部独立细标签栏（位于主顶栏下方）：
 * 左侧固定「消息」Tab，中间横向可滚动展示成员 Tab（点击进入该成员对话或切 TUI），
 * 「TUI / 对话」切换按钮 `>_` 与添加成员 `+` 紧跟最后一个成员（成员放不下时仍完整可见），
 * 最右侧为按需出现的分屏翻页控件。
 */
export function GroupTopTabsBar({
  groupId,
  actors,
  liveWorkCards,
  liveTurnSync,
  isDark,
  readOnly,
  actorStatusProvisional,
  messagesActive,
  activeMemberId,
  shownPaneIds,
  primaryPaneId,
  unreadCount,
  terminal,
  pager,
  embedded = false,
  onSelectMessages,
  onSelectActor,
  onToggleTuiMode,
  actorActions,
  onAddAgent,
  clones = [],
  activeCloneId = null,
  unreadCloneIds,
  onSelectClone,
  onRenameClone,
  onRequestCloseClone,
}: GroupTopTabsBarProps) {
  const { t } = useTranslation(["chat", "actors"]);
  const tablistRef = useRef<HTMLDivElement | null>(null);
  const skipScrollIntoViewRef = useRef<string | null>(null);

  const items = useMemo(
    () => buildRuntimeDockItems({ actors, liveWorkCards }),
    [actors, liveWorkCards],
  );
  // 保持向侧栏成员状态线同步实时工作阶段。
  usePublishLiveWorkPhases(groupId, items);

  const shownSet = useMemo(() => new Set(shownPaneIds), [shownPaneIds]);
  const isTerminalView = !messagesActive;
  const isCloneView = Boolean(activeCloneId);
  const isMessagesTabActive = messagesActive && !activeMemberId && !isCloneView;
  const activeMemberActor = useMemo(
    () => (activeMemberId ? (actors.find((actor) => actor.id === activeMemberId) ?? null) : null),
    [activeMemberId, actors],
  );
  const activeMemberHasTerminal = activeMemberActor
    ? actorHasTerminalPane(activeMemberActor)
    : false;
  // 仅当当前成员本身拥有终端窗格（或正处于终端视图需返回）时，`>_` 才作为成员「对话 ↔ 终端」切换键；
  // 选中结构化 / ACP 成员时不再打开结构化输出页，有工作组终端则直达工作组共享终端。
  const isMemberTuiToggle = activeMemberId !== null && (isTerminalView || activeMemberHasTerminal);
  const terminalActiveMode: "primary" | "visible" | "none" = isMemberTuiToggle
    ? isTerminalView
      ? "primary"
      : "none"
    : isTerminalView && shownSet.has(GROUP_TERMINAL_TAB)
      ? primaryPaneId === GROUP_TERMINAL_TAB || shownPaneIds.length === 1
        ? "primary"
        : "visible"
      : "none";

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    const tabs = Array.from(
      tablistRef.current?.querySelectorAll<HTMLButtonElement>('[role="tab"]:not(:disabled)') ?? [],
    );
    if (tabs.length <= 1) return;
    const current = tabs.indexOf(document.activeElement as HTMLButtonElement);
    if (current < 0) return;
    event.preventDefault();
    const next =
      event.key === "Home"
        ? 0
        : event.key === "End"
          ? tabs.length - 1
          : (current + (event.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length;
    tabs[next]?.focus();
  };

  const hasTuiMember = items.some(({ actor }) => actorHasTerminalPane(actor));
  const showTuiToggle = isMemberTuiToggle ? true : Boolean(terminal);
  const hasTrailingSection =
    items.length > 0 || showTuiToggle || (!readOnly && Boolean(onAddAgent));
  const terminalLabel = isMemberTuiToggle
    ? t(isTerminalView ? "workView.switchToChat" : "workView.switchToTui")
    : terminal
      ? t(terminal.running ? "groupTerminal.dockRunning" : "groupTerminal.dockClosed")
      : "";

  return (
    <div
      ref={tablistRef}
      role="tablist"
      aria-label={t("workView.label")}
      onKeyDown={handleKeyDown}
      data-group-top-tabs
      data-group-top-tabs-embedded={embedded ? "true" : undefined}
      className={classNames(
        "flex items-center gap-1",
        embedded
          ? "h-full min-w-0 max-w-full flex-1 pr-1"
          : "h-9 min-w-0 max-w-full shrink-0 border-b border-[var(--glass-border-subtle)] px-2 sm:px-3 pointer-coarse:h-11",
      )}
    >
      <button
        type="button"
        role="tab"
        aria-selected={isMessagesTabActive}
        aria-label={t("workView.messages")}
        title={t("workView.messages")}
        data-group-tab="messages"
        onClick={onSelectMessages}
        className={classNames(
          "relative inline-flex !min-w-8 shrink-0 items-center justify-center gap-1.5 rounded-full px-2.5 text-xs font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)]",
          embedded ? "h-[1.95rem]" : "h-8 pointer-coarse:h-10",
          isMessagesTabActive
            ? "bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)] shadow-[var(--glass-tab-shadow-active)] ring-1 ring-[var(--glass-border-subtle)]"
            : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)]/60 hover:text-[var(--color-text-primary)]",
        )}
      >
        <WorkMessagesIcon size={15} strokeWidth={1.6} aria-hidden="true" />
        <span
          className={
            embedded
              ? "hidden leading-none @min-[26rem]/group-work-header:inline"
              : "hidden leading-none sm:inline"
          }
        >
          {t("workView.messages")}
        </span>
        {unreadCount > 0 ? (
          <span
            aria-label={t("workView.unread", { count: unreadCount })}
            className="rounded-full bg-[var(--color-accent-primary)]/15 px-1.5 py-0.5 text-[10px] font-semibold leading-none tabular-nums text-[var(--color-accent-primary)]"
          >
            {unreadCount > 99 ? "99+" : unreadCount}
          </span>
        ) : null}
      </button>

      {hasTrailingSection ? (
        <span
          aria-hidden="true"
          data-top-tabs-divider=""
          className="mx-0.5 h-3.5 w-px shrink-0 bg-[var(--glass-border-subtle)]"
        />
      ) : null}

      <ScrollFade
        className={classNames("min-w-0 flex-1", embedded && "h-full")}
        innerClassName={classNames(
          "flex w-full items-center gap-0.5 scrollbar-hide",
          embedded && "h-full",
        )}
        fadeWidth={28}
      >
        {items.map((item) => {
          const activeMode: "primary" | "visible" | "none" = isCloneView
            ? "none"
            : isTerminalView
              ? shownSet.has(item.actorId)
                ? primaryPaneId === item.actorId || shownPaneIds.length === 1
                  ? "primary"
                  : "visible"
                : "none"
              : activeMemberId === item.actorId
                ? "primary"
                : "none";
          return (
            <GroupTopMemberTab
              key={item.actorId}
              groupId={groupId}
              item={item}
              isDark={isDark}
              readOnly={readOnly}
              actorStatusProvisional={actorStatusProvisional}
              messagesActive={messagesActive}
              activeMode={activeMode}
              liveSyncState={resolveLiveSyncState(item.actorId, liveTurnSync)}
              embedded={embedded}
              actorActions={actorActions}
              skipScrollIntoViewRef={skipScrollIntoViewRef}
              onSelect={onSelectActor}
            />
          );
        })}

        {clones.length > 0 && onSelectClone && onRenameClone && onRequestCloseClone ? (
          <>
            {items.length > 0 ? (
              <span
                aria-hidden="true"
                data-top-tabs-divider=""
                className="mx-1 h-3.5 w-px shrink-0 bg-[var(--glass-border-subtle)]"
              />
            ) : null}
            {clones.map((clone) => (
              <GroupCloneTopTab
                key={clone.id}
                clone={clone}
                sourceChetId={
                  actors.find((actor) => actor.id === clone.source.actor_id)?.chet?.id ?? null
                }
                isActive={activeCloneId === clone.id}
                unread={Boolean(unreadCloneIds?.has(clone.id))}
                isDark={isDark}
                readOnly={readOnly}
                embedded={embedded}
                onSelect={onSelectClone}
                onRename={onRenameClone}
                onRequestClose={onRequestCloseClone}
              />
            ))}
          </>
        ) : null}
      </ScrollFade>

      <div className={classNames("flex shrink-0 items-center gap-1", embedded && "h-full")}>
        {!readOnly && !isCloneView && activeMemberActor && actorActions?.onEdit ? (
          <button
            type="button"
            disabled={Boolean(
              actorActions.busy && actorActions.busy.includes(activeMemberActor.id),
            )}
            onClick={() => actorActions.onEdit?.(activeMemberActor)}
            data-group-tab-member-settings={activeMemberActor.id}
            aria-label={`${String(activeMemberActor.title || activeMemberActor.id)} · ${t("actors:memberSettings", { defaultValue: "Member settings" })}`}
            title={t("actors:memberSettings", { defaultValue: "Member settings" })}
            className="inline-flex h-7 shrink-0 items-center justify-center gap-1.5 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-2 text-xs font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-border-secondary)] hover:bg-[var(--glass-tab-bg-hover)] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)] disabled:cursor-not-allowed disabled:opacity-50 pointer-coarse:h-9"
          >
            <SettingsIcon size={14} strokeWidth={1.7} aria-hidden="true" />
            <span className="hidden leading-none sm:inline">
              {t("actors:memberSettings", { defaultValue: "Member settings" })}
            </span>
          </button>
        ) : null}

        {!readOnly && onAddAgent ? (
          <button
            type="button"
            onClick={onAddAgent}
            data-group-tab-add
            aria-label={t("addAgent", { defaultValue: "Add an agent" })}
            title={t("addAgent", { defaultValue: "Add an agent" })}
            className="inline-flex h-8 w-8 !min-h-8 !min-w-8 shrink-0 items-center justify-center rounded-md text-[var(--color-text-tertiary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)] sm:h-7 sm:w-7"
          >
            <PlusIcon size={15} strokeWidth={1.8} aria-hidden="true" />
          </button>
        ) : null}

        {/* 仅在成员对话有终端入口时预留同宽槽位。 */}
        {showTuiToggle ? (
          <button
            type="button"
            role={isMemberTuiToggle ? undefined : "tab"}
            aria-selected={isMemberTuiToggle ? undefined : terminalActiveMode !== "none"}
            aria-pressed={isMemberTuiToggle ? isTerminalView : undefined}
            data-group-tui-toggle={
              isMemberTuiToggle ? (isTerminalView ? "tui" : "chat") : undefined
            }
            data-group-terminal-key={
              !isMemberTuiToggle && terminal ? (terminal.running ? "running" : "closed") : undefined
            }
            data-group-tab-active={terminalActiveMode !== "none" ? terminalActiveMode : undefined}
            aria-label={terminalLabel}
            title={terminalLabel}
            onClick={onToggleTuiMode}
            className={classNames(
              "relative inline-flex w-8 !min-w-8 shrink-0 items-center justify-center rounded-lg text-xs font-medium transition-colors focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--color-text-secondary)] sm:w-7",
              embedded ? "h-[1.95rem]" : "h-8 pointer-coarse:h-10",
              terminalActiveMode === "primary"
                ? "bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)] ring-1 ring-[var(--glass-border-subtle)]"
                : terminalActiveMode === "visible"
                  ? "bg-[var(--glass-tab-bg)]/70 text-[var(--color-text-primary)]"
                  : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg)]/60 hover:text-[var(--color-text-primary)]",
            )}
          >
            <TerminalIcon size={14} strokeWidth={1.6} aria-hidden="true" />
            {!isMemberTuiToggle && terminal?.running ? (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute right-1 bottom-1.5 h-1.5 w-1.5 rounded-full bg-emerald-500 ring-1 ring-[var(--color-bg-primary)] dark:bg-emerald-400"
              />
            ) : null}
          </button>
        ) : hasTuiMember ? (
          <span aria-hidden="true" className="inline-block w-7 shrink-0 pointer-coarse:w-9" />
        ) : null}
      </div>

      {pager ? (
        <div className={classNames("ml-auto flex shrink-0 items-center", embedded && "h-full")}>
          {pager}
        </div>
      ) : null}
    </div>
  );
}
