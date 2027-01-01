import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { X } from "lucide-react";
import { Dialog, DialogContent, DialogTitle, DialogDescription } from "../../components/ui/dialog";
import { sendMessage } from "../../services/api/context";
import { useGroupStore, useUIStore } from "../../stores";
import type { Actor, ChatMessageData, LedgerEvent } from "../../types";
import { lastReportMarker } from "./liveActivity";
import { actorGenerationIdentity } from "../../utils/actorIdentity";

export function UnpublishedReport({
  groupId,
  actors,
  messages,
  memberId,
}: {
  groupId: string;
  actors: Actor[];
  messages: LedgerEvent[];
  memberId?: string;
}) {
  const { t } = useTranslation("chat");
  const allowed = useUIStore((s) => s.isWebAdmin === true && !s.webReadOnly);
  const markers = useGroupStore(
    useShallow((state) => {
      const events = state.chatByGroup[groupId]?.rawHeadlessEventsByActorId;
      if (!allowed || !events || groupId !== state.selectedGroupId) return [];
      return actors.flatMap((actor) => {
        if (memberId && actor.id !== memberId) return [];
        const current = state.actors.find((a) => a.id === actor.id);
        if (!current || actorGenerationIdentity(current) !== actorGenerationIdentity(actor))
          return [];
        const marker = lastReportMarker(events[actor.id], current);
        return marker && marker.group_id === groupId ? [marker] : [];
      });
    }),
  );
  const [dismissed, setDismissed] = useState<Set<string>>(() => new Set());
  const [preview, setPreview] = useState("");
  const [pending, setPending] = useState("");
  const submitting = useRef(false);
  const report = markers.find(
    (m) =>
      !dismissed.has(m.id!) &&
      !messages.some((msg) => {
        const data = msg.data as ChatMessageData | undefined;
        if (msg.by === "user" && data?.client_id === "report-request:" + m.id) return true;
        return (
          msg.kind === "chat.message" &&
          msg.by === m.actor_id &&
          Date.parse(msg.ts || "") >= Date.parse(m.ts || "") &&
          Array.isArray(data?.to) &&
          data.to.some((id) => id === "user" || id === "@user" || id === "@all")
        );
      }),
  );
  const actor = report && actors.find((a) => a.id === report.actor_id);
  if (!actor || !report?.id) return null;
  const id = report.id;
  const candidate = report.data?.cancelled_schedule_draft ?? report.data?.cancelled_command_draft;
  const draft = typeof candidate === "string" && candidate.trim() ? candidate : null;
  const name = actor.title || actor.id;
  const dismiss = () => setDismissed((old) => new Set(old).add(id));
  const request = async () => {
    const state = useGroupStore.getState();
    const current = state.actors.find((a) => a.id === actor.id);
    const ui = useUIStore.getState();
    if (
      submitting.current ||
      !ui.isWebAdmin ||
      ui.webReadOnly ||
      state.selectedGroupId !== groupId ||
      !current ||
      lastReportMarker(state.chatByGroup[groupId]?.rawHeadlessEventsByActorId[current.id], current)
        ?.id !== id
    )
      return;
    submitting.current = true;
    setPending(id);
    try {
      const response = await sendMessage(
        groupId,
        draft ? t("turnActivity.resumeText") : t("turnActivity.requestText"),
        [actor.id],
        undefined,
        "send",
        "report-request:" + id,
      );
      if (!response.ok) throw new Error();
      dismiss();
    } catch {
      if (useGroupStore.getState().selectedGroupId === groupId)
        ui.showError(t("turnActivity.requestFailed"));
    } finally {
      submitting.current = false;
      setPending("");
    }
  };
  return (
    <div
      className="chat-reading-width flex min-w-0 flex-wrap items-center justify-end gap-x-2 gap-y-0.5 px-3 pb-2 text-xs text-[var(--color-text-secondary)]"
      data-unpublished-report={actor.id}
    >
      <span className="min-w-0 flex-[1_1_9rem] [overflow-wrap:anywhere]" role="status">
        {draft
          ? t("turnActivity.unsentDraft", { actor: name })
          : t("turnActivity.unpublished", { actor: name })}
      </span>
      <div className="flex max-w-full shrink-0 flex-wrap items-center justify-end gap-1.5">
        {draft && (
          <>
            <button
              type="button"
              className="touch-target-sm shrink-0 rounded px-1 py-1.5 font-medium text-[var(--color-text-primary)] hover:underline"
              onClick={() => setPreview(id)}
            >
              {t("turnActivity.viewDraft")}
            </button>
            {preview === id && (
              <Dialog
                open
                onOpenChange={(open) => {
                  if (!open) setPreview("");
                }}
              >
                <DialogContent className="max-h-[90dvh] max-w-xl gap-3 overflow-y-auto p-5">
                  <DialogTitle className="pr-8 [overflow-wrap:anywhere]">
                    {t("turnActivity.draftTitle", { actor: name })}
                  </DialogTitle>
                  <DialogDescription className="text-[var(--color-text-secondary)]">
                    {t("turnActivity.draftHint")}
                  </DialogDescription>
                  <div
                    data-schedule-draft
                    className="max-h-[55dvh] min-w-0 select-text overflow-y-auto overscroll-contain text-sm leading-relaxed whitespace-pre-wrap [overflow-wrap:anywhere]"
                  >
                    {draft}
                  </div>
                </DialogContent>
              </Dialog>
            )}
          </>
        )}
        <button
          type="button"
          disabled={!!pending}
          onClick={() => void request()}
          className="shrink-0 rounded-md bg-[var(--glass-tab-bg)] px-2 py-1.5 font-medium text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg-hover)]"
        >
          {t(pending === id ? "common:loading" : "turnActivity.request")}
        </button>
        <button
          type="button"
          aria-label={t("common:close")}
          onClick={dismiss}
          className="inline-flex shrink-0 items-center justify-center p-1"
        >
          <X size={14} />
        </button>
      </div>
    </div>
  );
}
