import type { VoiceTranscriptItem } from "./voiceStreamModel";
import { classNames } from "../../../utils/classNames";
import { stripUncertainSpeakerPrefix } from "./voiceComposerUtils";

export function VoiceFinalTranscriptRows({
  transcriptRows,
  isDark,
  normalizeTranscriptText,
  formatTime,
  formatFullTime,
}: {
  transcriptRows: VoiceTranscriptItem[];
  isDark: boolean;
  normalizeTranscriptText: (value: string) => string;
  formatTime: (value: number) => string;
  formatFullTime: (value: number) => string;
}) {
  return (
    <>
      {" "}
      {transcriptRows.map((item) => {
        const itemText = normalizeTranscriptText(stripUncertainSpeakerPrefix(item.text));
        const timeLabel = formatTime(item.updatedAt);
        const fullTimeLabel = formatFullTime(item.updatedAt);
        const sourceLabel = String(item.sourceLabel || "").trim();
        const sourceDetail = String(item.sourceDetail || "").trim();
        const rawSpeakerLabel = String(item.speakerLabel || "").trim();
        const speakerLabel = /^Speaker\s*\?$/i.test(rawSpeakerLabel) ? "" : rawSpeakerLabel;
        return (
          <div
            key={item.id}
            data-voice-transcript-row
            className={classNames(
              "rounded-xl border px-3.5 py-3 transition-colors",
              isDark
                ? "border-white/[0.08] bg-white/[0.03]"
                : "border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)]",
            )}
          >
            {speakerLabel ? (
              <div
                data-voice-transcript-speaker
                className={classNames(
                  "mb-1 text-xs font-semibold",
                  isDark ? "text-sky-200" : "text-sky-700",
                )}
              >
                {speakerLabel}
              </div>
            ) : null}
            {itemText ? (
              <div
                data-voice-transcript-text
                className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-text-primary)]"
              >
                {itemText}
              </div>
            ) : null}
            {sourceLabel || sourceDetail || timeLabel ? (
              <div
                data-voice-transcript-meta
                className={classNames(
                  "flex min-w-0 items-center gap-2",
                  itemText ? "mt-2.5 border-t border-[var(--glass-border-subtle)]/70 pt-2" : "mt-1",
                )}
              >
                {sourceDetail ? (
                  <span
                    data-voice-transcript-detail
                    className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-muted)]"
                  >
                    {sourceDetail}
                  </span>
                ) : null}
                {sourceLabel ? (
                  <span
                    data-voice-transcript-source
                    className={classNames(
                      "ml-auto shrink-0 rounded-full px-1.5 py-0.5 text-xs font-semibold",
                      isDark
                        ? "bg-emerald-300/10 text-emerald-100/85"
                        : "bg-emerald-50 text-emerald-800",
                    )}
                    title={sourceDetail || sourceLabel}
                  >
                    {sourceLabel}
                  </span>
                ) : null}
                {timeLabel ? (
                  <time
                    className={classNames(
                      "shrink-0 text-xs tabular-nums text-[var(--color-text-muted)]",
                      !sourceLabel && !sourceDetail && "ml-auto",
                    )}
                    dateTime={new Date(item.updatedAt).toISOString()}
                    title={fullTimeLabel}
                  >
                    {timeLabel}
                  </time>
                ) : null}
              </div>
            ) : null}
          </div>
        );
      })}{" "}
    </>
  );
}
