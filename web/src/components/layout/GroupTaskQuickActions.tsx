import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { parseQuestion } from "../../features/pendingReplies/model";
import {
  moveCoordinationTask,
  sendMessage,
  updateCoordinationTask,
} from "../../services/api/context";
import { fetchTaskById } from "../../services/api/tasks";
import { useGroupStore, useUIStore } from "../../stores";
import type { ChatMessageData, LedgerEvent, Task } from "../../types";
import { newClientId } from "../../utils/clientId";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { PendingReplySlot } from "../messageBubble/PendingReplySlot";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { SmoothDisclosure } from "../ui/SmoothDisclosure";

const SHOWN_STEPS = 3;
const UNDO_MS = 8000;

type QuickMoveTarget = "active" | "done" | "planned" | "archived";

/** Moves the task as it stands now; clears waiting_on="user" when deciding to defer, drop, or finish. */
async function decideTaskStatus(
  groupId: string,
  taskId: string,
  status: QuickMoveTarget,
): Promise<{
  response: Awaited<ReturnType<typeof moveCoordinationTask>>;
  clearedUserWait: boolean;
  previousStatus: "active" | "planned";
}> {
  const read = await fetchTaskById(groupId, taskId);
  if (!read.ok) return { response: read, clearedUserWait: false, previousStatus: "active" };
  const current = read.result.task;
  const rev = current.rev;
  const previousStatus: "active" | "planned" = current.status === "planned" ? "planned" : "active";
  if (status !== "active" && current.waiting_on === "user") {
    const response = await updateCoordinationTask(
      groupId,
      taskId,
      { status, waiting_on: "none" },
      rev,
    );
    return { response, clearedUserWait: true, previousStatus };
  }
  const response = await moveCoordinationTask(groupId, taskId, status, rev);
  return { response, clearedUserWait: false, previousStatus };
}

/** Undoes a quick move, restoring previous status and waiting_on="user" if the move cleared it. */
async function undoTaskMove(
  groupId: string,
  taskId: string,
  previousStatus: "active" | "planned",
  restoreUserWait: boolean,
) {
  const read = await fetchTaskById(groupId, taskId);
  if (!read.ok) return read;
  const rev = read.result.task.rev;
  if (restoreUserWait) {
    return updateCoordinationTask(
      groupId,
      taskId,
      { status: previousStatus, waiting_on: "user" },
      rev,
    );
  }
  return moveCoordinationTask(groupId, taskId, previousStatus, rev);
}

/** What is left of one open task, and quick decisions the user can make without leaving the list. */
export function GroupTaskQuickActions({
  groupId,
  taskId,
  status = "active",
  tasksKey,
  open = true,
  assignee,
  assigneeLabel,
  waitingForUser = false,
  pendingEvent,
  onReply,
  onDetails,
}: {
  groupId: string;
  taskId: string;
  status?: string;
  /** Changes whenever the task list does, so the steps shown keep up with it. */
  tasksKey: unknown;
  /** False while folding away, so closing does not trigger another fetch. */
  open?: boolean;
  assignee?: string;
  assigneeLabel?: string;
  waitingForUser?: boolean;
  /** Open request_reply message linked to this task via task_ref, if any. */
  pendingEvent?: LedgerEvent | null;
  onReply?: () => void;
  onDetails?: () => void;
}) {
  const { t } = useTranslation(["chat", "common"]);
  const actors = useGroupStore((state) => state.actors);
  const showError = useUIStore((state) => state.showError);
  const showNotice = useUIStore((state) => state.showNotice);
  const [task, setTask] = useState<Task | null>(null);
  const [moving, setMoving] = useState(false);
  const [approvingOpen, setApprovingOpen] = useState(false);
  const [approveText, setApproveText] = useState("");
  const [sendingApprove, setSendingApprove] = useState(false);
  const approveInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    const request = new AbortController();
    fetchTaskById(groupId, taskId, request.signal).then(
      (response) => {
        if (!request.signal.aborted && response.ok) setTask(response.result.task);
      },
      () => {},
    );
    return () => request.abort();
  }, [groupId, open, taskId, tasksKey]);

  useEffect(() => {
    if (!open) setApprovingOpen(false);
  }, [open]);

  useEffect(() => {
    if (!approvingOpen) return;
    const input = approveInputRef.current;
    if (!input) return;
    input.focus();
    input.select();
  }, [approvingOpen]);

  const move = async (targetStatus: QuickMoveTarget) => {
    setMoving(true);
    try {
      const { response, clearedUserWait, previousStatus } = await decideTaskStatus(
        groupId,
        taskId,
        targetStatus,
      );
      if (!response.ok) {
        showError(formatDaemonError(response.error, t("tasksPanel.moveFailed")));
        return;
      }
      const messageKey =
        targetStatus === "active"
          ? "tasksPanel.movedActive"
          : targetStatus === "done"
            ? "tasksPanel.movedDone"
            : targetStatus === "archived"
              ? "tasksPanel.movedArchived"
              : "tasksPanel.movedPlanned";
      showNotice({
        message: t(messageKey, { task: taskId }),
        actionLabel: t("tasksPanel.undo"),
        durationMs: UNDO_MS,
        onAction: () => {
          void undoTaskMove(groupId, taskId, previousStatus, clearedUserWait).then((undone) => {
            if (!undone.ok) showError(formatDaemonError(undone.error, t("tasksPanel.moveFailed")));
          });
        },
      });
    } catch {
      showError(t("tasksPanel.moveFailed"));
    } finally {
      setMoving(false);
    }
  };

  const openApproveBox = () => {
    setApproveText(t("tasksPanel.approveDefault"));
    setApprovingOpen(true);
  };

  const submitApprove = async () => {
    const text = approveText.trim();
    if (!text || sendingApprove) return;
    setSendingApprove(true);
    try {
      const targetActor =
        assignee && actors.some((actor) => actor.id === assignee) ? assignee : "@foreman";
      const sent = await sendMessage(
        groupId,
        text,
        [targetActor],
        undefined,
        "send",
        newClientId(),
        [{ kind: "task_ref", task_id: taskId }],
      );
      if (!sent.ok) {
        showError(formatDaemonError(sent.error, t("tasksPanel.approveSendFailed")));
        return;
      }
      setApprovingOpen(false);
      // 先发消息再清 waiting_on，避免并发冲突导致消息丢失或重复发送。
      const latest = await fetchTaskById(groupId, taskId);
      if (latest.ok && latest.result.task.waiting_on === "user") {
        const cleared = await updateCoordinationTask(
          groupId,
          taskId,
          { waiting_on: "none" },
          latest.result.task.rev,
        );
        if (!cleared.ok) {
          showError(formatDaemonError(cleared.error, t("tasksPanel.approveClearWaitFailed")));
          return;
        }
      }
      const targetName = targetActor === "@foreman" ? "@foreman" : assigneeLabel || targetActor;
      showNotice({ message: t("tasksPanel.approveSent", { target: targetName, task: taskId }) });
    } catch {
      showError(t("tasksPanel.approveSendFailed"));
    } finally {
      setSendingApprove(false);
    }
  };

  const handleApproveKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setApprovingOpen(false);
      return;
    }
    if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      void submitApprove();
    }
  };

  const left = (task?.checklist ?? []).filter((step) => step.status !== "done");
  const effectiveWaiting = waitingForUser || task?.waiting_on === "user";
  const showInlineApproveTrigger = effectiveWaiting && !pendingEvent;
  const pendingData = pendingEvent?.data as ChatMessageData | undefined;
  const pendingPromptText = pendingEvent
    ? String(parseQuestion(pendingData?.question)?.prompt || pendingData?.text || "").trim()
    : "";

  return (
    <div className="px-2.5 pb-2.5 pt-1 text-xs" data-task-quick-actions={taskId}>
      {left.length ? (
        <div className="mb-2 leading-[1.125rem] text-[var(--color-text-secondary)]">
          <div className="text-[var(--color-text-tertiary)]">{t("tasksPanel.left")}</div>
          <ul className="mt-0.5 space-y-0.5">
            {left.slice(0, SHOWN_STEPS).map((step) => (
              <li key={step.id} className="flex gap-1.5" title={step.text}>
                <span aria-hidden="true" className="text-[var(--color-text-tertiary)]">
                  ·
                </span>
                <span className="line-clamp-2 min-w-0">{step.text}</span>
              </li>
            ))}
          </ul>
          {left.length > SHOWN_STEPS ? (
            <div className="mt-0.5 text-[var(--color-text-tertiary)]">
              {t("tasksPanel.moreLeft", { count: left.length - SHOWN_STEPS })}
            </div>
          ) : null}
        </div>
      ) : null}

      {pendingEvent ? (
        <div
          data-task-linked-pending={pendingEvent.id}
          className="mb-2.5 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]/70 p-2"
        >
          {pendingPromptText ? (
            <p
              title={pendingPromptText}
              className="mb-1.5 line-clamp-2 font-medium leading-[1.125rem] text-[var(--color-text-primary)]"
            >
              {pendingPromptText}
            </p>
          ) : null}
          <PendingReplySlot
            event={pendingEvent}
            groupId={groupId}
            compact
            onUseComposer={onReply}
          />
        </div>
      ) : null}

      {showInlineApproveTrigger ? (
        <SmoothDisclosure open={approvingOpen}>
          {approvingOpen ? (
            <div
              data-task-quick-approve={taskId}
              className="mb-2 rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] p-2"
            >
              <Input
                ref={approveInputRef}
                value={approveText}
                disabled={sendingApprove}
                onChange={(event) => setApproveText(event.target.value)}
                onKeyDown={handleApproveKeyDown}
                placeholder={t("tasksPanel.approvePlaceholder")}
                aria-label={t("tasksPanel.approve")}
                className="h-8 text-xs"
              />
              <div className="mt-1.5 flex items-center justify-between gap-1">
                {onReply ? (
                  <button
                    type="button"
                    disabled={sendingApprove}
                    onClick={() => {
                      setApprovingOpen(false);
                      onReply();
                    }}
                    className="text-[11px] text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                  >
                    {t("tasksPanel.fullReply")}
                  </button>
                ) : (
                  <span />
                )}
                <div className="flex items-center gap-1">
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-7 px-2 text-xs"
                    disabled={sendingApprove}
                    onClick={() => setApprovingOpen(false)}
                  >
                    {t("common:cancel")}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    className="h-7 px-2.5 text-xs"
                    disabled={sendingApprove || !approveText.trim()}
                    onClick={() => void submitApprove()}
                  >
                    {t("tasksPanel.sendDecision")}
                  </Button>
                </div>
              </div>
            </div>
          ) : null}
        </SmoothDisclosure>
      ) : null}

      <div className="-mx-1.5 flex flex-wrap items-center gap-0.5">
        {showInlineApproveTrigger ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="mx-1.5"
            disabled={moving || sendingApprove}
            aria-expanded={approvingOpen}
            onClick={() => (approvingOpen ? setApprovingOpen(false) : openApproveBox())}
          >
            {t("tasksPanel.approve")}
          </Button>
        ) : onReply ? (
          <Button type="button" variant="outline" size="sm" className="mx-1.5" onClick={onReply}>
            {t("tasksPanel.reply")}
          </Button>
        ) : null}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="px-2"
          disabled={moving || sendingApprove}
          onClick={() => void move("done")}
        >
          {t("tasksPanel.markDone")}
        </Button>
        {status === "planned" ? (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="px-2"
            disabled={moving || sendingApprove}
            onClick={() => void move("active")}
          >
            {t("tasksPanel.startTask")}
          </Button>
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="px-2"
            disabled={moving || sendingApprove}
            onClick={() => void move("planned")}
          >
            {t("tasksPanel.setAside")}
          </Button>
        )}
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="px-2"
          disabled={moving || sendingApprove}
          onClick={() => void move("archived")}
        >
          {t("tasksPanel.dropTask")}
        </Button>
        {onDetails ? (
          <Button type="button" variant="ghost" size="sm" className="px-2" onClick={onDetails}>
            {t("tasksPanel.details")}
          </Button>
        ) : null}
      </div>
    </div>
  );
}
