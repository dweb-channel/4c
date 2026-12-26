import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { Button } from "../../components/ui/button";
import type { ChetLiveTurn } from "../../services/api/chet";
import type { ChetBriefing } from "../../services/api/chetPersonal";
import { classNames } from "../../utils/classNames";
import type { VoiceConversationTurn } from "../codexVoice/codexVoiceProtocol";
import { ChetBriefingLines } from "./ChetBriefingLines";
import { useChetName } from "./chetScope";
import type { ChetRequestItem, ChetTimelineItem, ChetTranscriptItem } from "./chetTimeline";
import { answerGroupId, liveTurnOwnerInputId } from "./chetTimeline";
import {
  ChetBlock,
  RequestEntry,
  Time,
  TranscriptEntry,
  VoiceMark,
  VoiceRun,
  type ChetRequestActions,
  type OpenGroupMessage,
} from "./ChetTimelineRows";

export type { ChetRequestActions };

type TimelineRow =
  | { kind: "entry"; item: ChetRequestItem | ChetTranscriptItem }
  | { kind: "voice"; turns: ChetTranscriptItem[] }
  | { kind: "briefing"; briefing: ChetBriefing };

/** Groups each run of Chet's adjacent voice turns from one call into a single row. */
function timelineRows(items: readonly ChetTimelineItem[]): TimelineRow[] {
  const rows: TimelineRow[] = [];
  for (const item of items) {
    const previous = rows[rows.length - 1];
    if (item.kind !== "transcript" || item.role !== "assistant") {
      rows.push({ kind: "entry", item });
    } else if (previous?.kind === "voice" && previous.turns[0].callId === item.callId) {
      previous.turns.push(item);
    } else {
      rows.push({ kind: "voice", turns: [item] });
    }
  }
  return rows;
}

const rowTime = (row: TimelineRow) =>
  Date.parse(
    row.kind === "entry"
      ? row.item.createdAt
      : row.kind === "voice"
        ? row.turns[0].createdAt
        : row.briefing.created_at,
  );

/** Puts each report after the last entry older than it; one older than the loaded page waits. */
function withBriefings(
  rows: readonly TimelineRow[],
  briefings: readonly ChetBriefing[],
  hasOlder: boolean,
): TimelineRow[] {
  const all = [...rows];
  for (const briefing of briefings) {
    const row: TimelineRow = { kind: "briefing", briefing };
    const at = rowTime(row);
    let place = all.length;
    while (place > 0 && !(rowTime(all[place - 1]) <= at)) place -= 1;
    if (place > 0 || !hasOlder) all.splice(place, 0, row);
  }
  return all;
}

const NO_BRIEFINGS: readonly ChetBriefing[] = [];

/**
 * 与工作组消息流共享同一套 `.chat-reading-width` + `.lcd-row` 设计语言的 Chet 对话时间线。
 * 保留自动贴底跟随与向上加载历史时的阅读锚点稳定。
 */
export function ChetTimeline({
  items,
  briefings = NO_BRIEFINGS,
  liveTurns,
  liveCallId = null,
  liveTurn = null,
  loaded,
  hasOlder,
  loadingOlder,
  onLoadOlder,
  isDark,
  actions,
  notices,
  onOpenGroup,
  onOpenGroupMessage,
  onBringToTerminal,
}: {
  items: readonly ChetTimelineItem[];
  briefings?: readonly ChetBriefing[];
  liveTurns: readonly VoiceConversationTurn[];
  liveCallId?: string | null;
  liveTurn?: ChetLiveTurn | null;
  loaded: boolean;
  hasOlder: boolean;
  loadingOlder: boolean;
  onLoadOlder(): void | Promise<void>;
  isDark: boolean;
  actions: ChetRequestActions;
  notices?: ReactNode;
  onOpenGroup?: (groupId: string) => void;
  onOpenGroupMessage?: OpenGroupMessage;
  onBringToTerminal?: (command: string, groupId: string | null) => void;
}) {
  const { t } = useTranslation("modals");
  const chetName = useChetName();
  const [turnChoices, setTurnChoices] = useState<ReadonlyMap<string, boolean>>(() => new Map());
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const followRef = useRef(true);
  const anchorRef = useRef<{
    height: number;
    top: number;
    firstId: string | undefined;
    knownIds: Set<string>;
  } | null>(null);
  const firstId = items[0]?.id;
  const liveOwnerId = liveTurnOwnerInputId(items, liveTurn);
  const contentKey = `${items.length}:${items[items.length - 1]?.id || ""}:${
    items[items.length - 1]?.kind === "request"
      ? (items[items.length - 1] as ChetRequestItem).state
      : ""
  }:${liveTurn ? `${liveTurn.turn_id}:${liveTurn.revision}` : ""}:${liveTurns.map((turn) => turn.text.length).join(",")}:${briefings[briefings.length - 1]?.id || ""}`;

  useLayoutEffect(() => {
    const element = scrollRef.current;
    if (!element) return;
    const anchor = anchorRef.current;
    if (anchor) {
      const firstIndex = items.findIndex((item) => item.id === anchor.firstId);
      if (
        firstIndex > 0 &&
        items.slice(0, firstIndex).some((item) => !anchor.knownIds.has(item.id))
      ) {
        element.scrollTop = anchor.top + (element.scrollHeight - anchor.height);
        anchorRef.current = null;
      } else {
        anchor.height = element.scrollHeight;
        anchor.top = element.scrollTop;
        for (const item of items) anchor.knownIds.add(item.id);
      }
      return;
    }
    if (followRef.current) element.scrollTop = element.scrollHeight;
  }, [contentKey, firstId, items]);

  useLayoutEffect(() => {
    const element = scrollRef.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (anchorRef.current || !followRef.current) return;
      element.scrollTop = element.scrollHeight;
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const loadOlder = () => {
    const element = scrollRef.current;
    const anchor = element
      ? {
          height: element.scrollHeight,
          top: element.scrollTop,
          firstId,
          knownIds: new Set(items.map((item) => item.id)),
        }
      : null;
    anchorRef.current = anchor;
    const clearUnapplied = () =>
      requestAnimationFrame(() => {
        if (anchorRef.current === anchor) anchorRef.current = null;
      });
    try {
      void Promise.resolve(onLoadOlder()).then(clearUnapplied, clearUnapplied);
    } catch (error) {
      anchorRef.current = null;
      throw error;
    }
  };

  const empty = loaded && !items.length && !liveTurns.length && !briefings.length;
  const rows = loaded ? withBriefings(timelineRows(items), briefings, hasOlder) : [];
  let speakingRow = -1;
  let latestSeq = -Infinity;
  rows.forEach((row, index) => {
    if (!liveCallId || row.kind !== "voice" || row.turns[0].callId !== liveCallId) return;
    for (const turn of row.turns) {
      if (turn.seq >= latestSeq) {
        latestSeq = turn.seq;
        speakingRow = index;
      }
    }
  });

  return (
    <div
      ref={scrollRef}
      className="min-h-0 flex-1 overflow-y-auto px-3 pt-4 pb-5 sm:px-6"
      style={{ position: "relative" }}
      data-chet-timeline
      data-message-column
      onScroll={(event) => {
        const element = event.currentTarget;
        followRef.current = element.scrollHeight - element.clientHeight - element.scrollTop < 80;
        if (anchorRef.current) anchorRef.current.top = element.scrollTop;
      }}
    >
      <div className="chat-reading-width flex flex-col gap-3">
        {notices}
        {hasOlder ? (
          <div className="flex justify-center">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              disabled={loadingOlder}
              onClick={loadOlder}
            >
              {t("chet.loadOlder")}
            </Button>
          </div>
        ) : null}
        {!loaded ? (
          <p className="py-10 text-center text-sm text-[var(--color-text-muted)]" role="status">
            {t("chet.loading")}
          </p>
        ) : null}
        {empty ? (
          <div className="py-12 text-center">
            <p className="text-base font-semibold text-[var(--color-text-primary)]">
              {t("chet.emptyTitle", { name: chetName })}
            </p>
            <p className="mx-auto mt-2 max-w-md text-sm leading-6 text-balance text-[var(--color-text-muted)]">
              {t("chet.emptyHint")}
            </p>
          </div>
        ) : null}
        {rows.map((row, index) => {
          if (row.kind === "briefing") {
            const { briefing } = row;
            return (
              <ChetBlock
                key={briefing.id}
                meta={
                  <>
                    <span className="lcd-row-name">{chetName}</span>
                    <span className="text-[var(--color-text-tertiary)]">
                      {t("chet.personal.briefing")}
                    </span>
                    <Time value={briefing.created_at} />
                  </>
                }
              >
                <ChetBriefingLines briefing={briefing} onOpenGroup={onOpenGroup} />
              </ChetBlock>
            );
          }
          if (row.kind === "voice") {
            let chosen: boolean | undefined;
            for (const turn of row.turns) chosen = turnChoices.get(turn.id) ?? chosen;
            const expanded = chosen ?? index === speakingRow;
            const toggle = () =>
              setTurnChoices((previous) => {
                const next = new Map(previous);
                for (const turn of row.turns) next.set(turn.id, !expanded);
                return next;
              });
            return (
              <VoiceRun
                key={row.turns[0].id}
                turns={row.turns}
                expanded={expanded}
                onToggle={toggle}
              />
            );
          }
          const item = row.item;
          return item.kind === "request" ? (
            <RequestEntry
              key={item.id}
              item={item}
              isDark={isDark}
              actions={actions}
              liveTurn={item.id === liveOwnerId ? liveTurn : null}
              onOpenGroup={onOpenGroup}
              onOpenGroupMessage={onOpenGroupMessage}
              onBringToTerminal={
                onBringToTerminal
                  ? (command) => onBringToTerminal(command, answerGroupId(items, item, hasOlder))
                  : undefined
              }
            />
          ) : (
            <TranscriptEntry
              key={item.id}
              role={item.role}
              text={item.text}
              note={
                !item.complete
                  ? t(item.final ? "chet.transcriptIncomplete" : "chet.transcriptUnfinished")
                  : undefined
              }
              meta={
                <>
                  <span
                    className={classNames(
                      "lcd-row-name font-semibold",
                      item.role === "user" && "text-[var(--color-text-primary)]",
                    )}
                  >
                    {item.role === "user" ? t("chet.you") : t("chet.realtimeVoice")}
                  </span>
                  <VoiceMark label={t("chet.sourceTranscript")} />
                  <Time value={item.createdAt} />
                </>
              }
            />
          );
        })}
        {liveTurns.map((turn) => (
          <TranscriptEntry
            key={`live:${turn.id}`}
            role={turn.role}
            text={turn.text}
            meta={
              <>
                <span
                  className={classNames(
                    "lcd-row-name font-semibold",
                    turn.role === "user" && "text-[var(--color-text-primary)]",
                  )}
                >
                  {turn.role === "user" ? t("chet.you") : t("chet.realtimeVoice")}
                </span>
                <VoiceMark label={t("chet.sourceTranscript")} />
              </>
            }
          />
        ))}
      </div>
    </div>
  );
}
