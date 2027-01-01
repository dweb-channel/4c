import { memo, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ACTIVE_TOOL_STUCK_MS, QUIET_MS } from "../features/turnActivity/threshold";

export interface LiveElapsedTimerProps {
  /** 计时起点（毫秒时间戳）；为 null 时不渲染也不启动定时器。 */
  startedAtMs: number | null;
  /** 将起点与当前时间格式化为简短耗时文本（空串时不渲染）。 */
  format: (startedAtMs: number | null, nowMs: number) => string;
  /** 可选前缀（例如 "· "），仅在有文本时拼接。 */
  prefix?: string;
  /** 是否以独立低不透明度 `·` 分隔符展示（与内联计时行几何对齐）。 */
  showDot?: boolean;
  className?: string;
  /** 是否挂上 data-inline-live-elapsed 属性，兼容既有测试选择器。 */
  dataElapsed?: boolean;
  activityAtMs?: number | null;
  waitingOnTimer?: boolean;
  waitingOnTool?: boolean;
}

/**
 * 叶子级 1 秒耗时计时器：将高频 setInterval 隔离在纯文本节点内部，
 * 避免外层流式思考链、Markdown 或等待列表每秒被动全量重渲染。
 */
export const LiveElapsedTimer = memo(function LiveElapsedTimer({
  startedAtMs,
  format,
  prefix = "",
  showDot = false,
  className,
  dataElapsed = false,
  activityAtMs,
  waitingOnTimer,
  waitingOnTool,
}: LiveElapsedTimerProps) {
  const { t } = useTranslation("chat");
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (startedAtMs === null) return;
    setNowMs(Date.now());
    const tick = () => {
      if (typeof document !== "undefined" && document.hidden) return;
      setNowMs(Date.now());
    };
    const timer = window.setInterval(tick, 1000);
    const onVisibility = () => {
      if (typeof document !== "undefined" && !document.hidden) {
        setNowMs(Date.now());
      }
    };
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibility);
    }
    return () => {
      window.clearInterval(timer);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibility);
      }
    };
  }, [startedAtMs]);

  if (startedAtMs === null) return null;
  const text = format(startedAtMs, nowMs);
  if (!text) return null;
  const age = activityAtMs == null ? null : Math.max(0, Math.floor((nowMs - activityAtMs) / 1000));
  const quiet = age !== null && age >= QUIET_MS / 1000;
  const toolStillWithinGrace =
    Boolean(waitingOnTool) && !waitingOnTimer && age !== null && age < ACTIVE_TOOL_STUCK_MS / 1000;
  const warnQuiet = quiet && !toolStillWithinGrace;
  const freshnessState = warnQuiet
    ? "quiet"
    : quiet && toolStillWithinGrace
      ? "waiting-tool"
      : "active";
  const freshness =
    age === null
      ? ""
      : quiet
        ? t(
            waitingOnTimer
              ? "turnActivity.timerWait"
              : toolStillWithinGrace
                ? "turnActivity.toolWait"
                : "turnActivity.quiet",
            { count: Math.floor(age / 60) },
          )
        : age < 5
          ? t("turnActivity.justNow")
          : age < 60
            ? t("turnActivity.seconds", { count: age })
            : t("turnActivity.minutes", { count: Math.floor(age / 60) });

  return (
    <span
      className={className}
      data-live-time={freshness ? "" : undefined}
      data-inline-live-elapsed={dataElapsed ? "" : undefined}
    >
      {freshness ? (
        <>
          {showDot ? (
            <span aria-hidden="true" className="opacity-50" data-live-time-dot>
              ·
            </span>
          ) : null}
          <span
            data-turn-freshness={freshnessState}
            className={warnQuiet ? "font-medium text-amber-700 dark:text-amber-400" : undefined}
          >
            {freshness}
            {showDot || prefix ? "" : " · "}
          </span>
        </>
      ) : null}
      {showDot ? (
        <>
          <span aria-hidden="true" className="opacity-50">
            ·
          </span>
          <span>{text}</span>
        </>
      ) : (
        <>
          {prefix}
          {text}
        </>
      )}
    </span>
  );
});
