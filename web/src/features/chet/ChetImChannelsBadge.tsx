import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import * as api from "../../services/api";
import type { ChetImChannel, ChetImChannelConnectionState } from "../../services/api/chet";
import { classNames } from "../../utils/classNames";
import { formatImPlatformLabel } from "./chetText";

function channelStatePriority(state: ChetImChannelConnectionState): number {
  switch (state) {
    case "rejected":
      return 3;
    case "disconnected":
      return 2;
    case "checking":
      return 1;
    case "connected":
      return 0;
  }
}

function overallConnectionState(channels: readonly ChetImChannel[]): ChetImChannelConnectionState {
  let worst: ChetImChannelConnectionState = "connected";
  for (const channel of channels) {
    if (channelStatePriority(channel.connection_state) > channelStatePriority(worst)) {
      worst = channel.connection_state;
    }
  }
  return worst;
}

function dotClassForState(state: ChetImChannelConnectionState): string {
  switch (state) {
    case "connected":
      return "bg-emerald-500";
    case "checking":
      return "animate-pulse bg-[var(--color-accent-primary)]";
    case "disconnected":
      return "bg-amber-500";
    case "rejected":
      return "bg-rose-500";
  }
}

function pillClassForState(state: ChetImChannelConnectionState): string {
  switch (state) {
    case "connected":
      return "bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-200";
    case "checking":
      return "bg-[var(--color-accent-primary)]/12 text-[var(--color-accent-primary)]";
    case "disconnected":
      return "bg-amber-500/12 text-amber-800 dark:bg-amber-400/15 dark:text-amber-200";
    case "rejected":
      return "bg-rose-500/12 text-rose-700 dark:bg-rose-500/20 dark:text-rose-200";
  }
}

export function ChetImChannelsBadge({
  channels,
  onOpenSettings,
  onRetried,
}: {
  channels: readonly ChetImChannel[];
  onOpenSettings: (groupId: string) => void;
  onRetried?: () => void;
}) {
  const { t } = useTranslation("modals");
  const [retryingKey, setRetryingKey] = useState<string | null>(null);
  const [retryError, setRetryError] = useState<string>("");
  const [open, setOpen] = useState(false);

  if (!channels.length) return null;

  const summaryState = overallConnectionState(channels);
  const badgeLabel =
    channels.length === 1
      ? formatImPlatformLabel(channels[0].platform, t)
      : t("chet.im.channelCount", { count: channels.length, defaultValue: "IM · {{count}}" });

  const handleRetry = async (channel: ChetImChannel) => {
    const key = `${channel.group_id}:${channel.chat_id}`;
    if (retryingKey) return;
    setRetryingKey(key);
    setRetryError("");
    try {
      const response = await api.startIMBridge(channel.group_id);
      if (!response.ok) {
        setRetryError(
          response.error?.message ||
            t("chet.im.retryFailed", { defaultValue: "Failed to reconnect bridge." }),
        );
      } else {
        onRetried?.();
      }
    } catch {
      setRetryError(t("chet.im.retryFailed", { defaultValue: "Failed to reconnect bridge." }));
    } finally {
      setRetryingKey(null);
    }
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          data-chet-im-badge
          data-chet-im-state={summaryState}
          className="inline-flex h-6 max-w-full shrink-0 items-center gap-1.5 self-center rounded-full border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] px-2 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-bg-tertiary)] hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
          title={t("chet.im.channelsTitle", { defaultValue: "Connected IM direct chats" })}
        >
          <span
            aria-hidden="true"
            data-status-dot={
              summaryState === "connected"
                ? "active"
                : summaryState === "rejected"
                  ? "failed"
                  : summaryState === "disconnected"
                    ? "attention"
                    : "active"
            }
            className={classNames(
              "h-1.5 w-1.5 shrink-0 rounded-full",
              dotClassForState(summaryState),
            )}
          />
          <span className="truncate">{badgeLabel}</span>
        </button>
      </PopoverTrigger>
      <PopoverContent
        data-chet-im-popover
        align="start"
        sideOffset={8}
        className="w-[min(22rem,calc(100vw-2rem))] rounded-xl border border-[var(--glass-panel-border)] bg-[var(--color-bg-primary)] p-3 shadow-lg"
      >
        <div className="mb-2 flex items-center justify-between gap-2">
          <span className="text-xs font-semibold text-[var(--color-text-primary)]">
            {t("chet.im.channelsHeading", { defaultValue: "IM Channels" })}
          </span>
          {channels.length > 1 ? (
            <span className="text-[11px] tabular-nums text-[var(--color-text-muted)]">
              {channels.length}
            </span>
          ) : null}
        </div>
        <div className="space-y-2">
          {channels.map((channel) => {
            const key = `${channel.group_id}:${channel.chat_id}`;
            const platformLabel = formatImPlatformLabel(channel.platform, t);
            const ownerLabel = channel.owner_name.trim() || channel.chat_id;
            const canRetry =
              channel.connection_state === "disconnected" ||
              channel.connection_state === "rejected";
            const busy = retryingKey === key;
            return (
              <div
                key={key}
                data-chet-im-channel-card={channel.chat_id}
                className="rounded-lg border border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)]/55 p-2.5 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="min-w-0 truncate font-medium text-[var(--color-text-primary)]">
                    {t("chet.im.directChannelTitle", {
                      platform: platformLabel,
                      defaultValue: "{{platform}} Direct",
                    })}
                  </span>
                  <span
                    data-chet-im-connection-state={channel.connection_state}
                    className={classNames(
                      "inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium leading-none",
                      pillClassForState(channel.connection_state),
                    )}
                  >
                    <span
                      aria-hidden="true"
                      className={classNames(
                        "h-1.5 w-1.5 rounded-full",
                        dotClassForState(channel.connection_state),
                      )}
                    />
                    {t(`chet.im.states.${channel.connection_state}`, {
                      defaultValue: channel.connection_state,
                    })}
                  </span>
                </div>
                <p className="mt-1.5 flex flex-wrap items-center gap-x-1.5 text-[11px] leading-5 text-[var(--color-text-secondary)]">
                  <span className="min-w-0 truncate">
                    {t("chet.im.connectedAs", {
                      owner: ownerLabel,
                      defaultValue: "Connected as {{owner}}",
                    })}
                  </span>
                  <span aria-hidden="true" className="text-[var(--color-text-muted)]">
                    ·
                  </span>
                  <button
                    type="button"
                    data-chet-im-not-you
                    title={t("chet.im.notYouHint", {
                      defaultValue: "Open IM Bridge settings to manage authorization",
                    })}
                    onClick={() => {
                      setOpen(false);
                      onOpenSettings(channel.group_id);
                    }}
                    className="rounded-sm text-[var(--color-text-secondary)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                  >
                    {t("chet.im.notYou", { defaultValue: "Not you?" })}
                  </button>
                </p>
                <div className="mt-2 flex items-center justify-between gap-2 border-t border-[var(--glass-border-subtle)]/70 pt-2">
                  <span
                    className="min-w-0 truncate text-[11px] text-[var(--color-text-muted)]"
                    title={channel.group_title}
                  >
                    {t("chet.im.bridgeGroup", {
                      group: channel.group_title,
                      defaultValue: "Bridge: {{group}}",
                    })}
                  </span>
                  <div className="flex shrink-0 items-center gap-1.5">
                    {canRetry ? (
                      <button
                        type="button"
                        data-chet-im-retry
                        disabled={busy || !!retryingKey}
                        onClick={() => void handleRetry(channel)}
                        className="rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2 py-0.5 text-[11px] font-medium text-[var(--color-text-primary)] transition-colors hover:bg-[var(--color-bg-tertiary)] disabled:opacity-50"
                      >
                        {busy
                          ? t("chet.im.retrying", { defaultValue: "Retrying..." })
                          : t("common:retry", { defaultValue: "Retry" })}
                      </button>
                    ) : null}
                    <button
                      type="button"
                      data-chet-im-open-settings
                      onClick={() => {
                        setOpen(false);
                        onOpenSettings(channel.group_id);
                      }}
                      className="rounded-md px-1.5 py-0.5 text-[11px] font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--color-bg-tertiary)] hover:text-[var(--color-text-primary)]"
                    >
                      {t("chet.im.openSettings", { defaultValue: "Settings →" })}
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
        {retryError ? (
          <p
            role="alert"
            data-status-tone="error"
            className="mt-2 break-words text-[11px] text-rose-600 dark:text-rose-300"
          >
            {retryError}
          </p>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}
