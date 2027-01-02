import { useEffect, useState, type RefObject } from "react";
import { Trans, useTranslation } from "react-i18next";
import type { IMAuthorizedChat, IMChatRoute } from "../../../services/api";
import { cn } from "../../../lib/utils";
import { SelectCombobox } from "../../SelectCombobox";
import { copyTextToClipboard } from "../../../utils/copy";
import { truncateChatId } from "../../../features/chet/chetText";
import { SettingsSwitch } from "./SettingsKit";
import { imRevokeKey } from "./imBridgeRevoke";
import {
  dangerButtonClass,
  inputClass,
  primaryButtonClass,
  secondaryButtonClass,
  settingsWorkspacePanelClass,
  settingsWorkspaceSoftPanelClass,
} from "./types";

const PLATFORM_FALLBACKS: Record<string, string> = {
  dingtalk: "DingTalk",
  feishu: "Feishu",
  telegram: "Telegram",
  slack: "Slack",
  discord: "Discord",
  mattermost: "Mattermost",
  wecom: "WeCom",
  weixin: "Weixin",
};

interface IMBridgeAuthorizedSectionProps {
  isDark: boolean;
  sectionRef: RefObject<HTMLDivElement | null>;
  bridgeRunning: boolean;
  usesAutomaticAuthorization: boolean;
  authChats: IMAuthorizedChat[];
  authLoading: boolean;
  authError: string;
  authInfo: string;
  revoking: string | null;
  pausing: string | null;
  routing: string | null;
  allowChatManagement: boolean;
  chatManagementSaving: boolean;
  showBindInput: boolean;
  bindKey: string;
  binding: boolean;
  onRequestKey: () => void;
  onToggleBindInput: () => void;
  onCloseBindInput: () => void;
  onBindKeyChange: (value: string) => void;
  onBindChat: () => void;
  onRefresh: () => void;
  onSetChatManagement: (allowed: boolean) => void;
  onSetRoute: (chatId: string, threadId: number | string, route: IMChatRoute) => void;
  onSetVerbose: (chatId: string, threadId: number | string, verbose: boolean) => void;
  onSetPaused: (chatId: string, threadId: number | string, paused: boolean) => void;
  onRevoke: (chatId: string, threadId: number | string) => void;
}

export function IMBridgeAuthorizedSection({
  isDark,
  sectionRef,
  bridgeRunning,
  usesAutomaticAuthorization,
  authChats,
  authLoading,
  authError,
  authInfo,
  revoking,
  pausing,
  routing,
  allowChatManagement,
  chatManagementSaving,
  showBindInput,
  bindKey,
  binding,
  onRequestKey,
  onToggleBindInput,
  onCloseBindInput,
  onBindKeyChange,
  onBindChat,
  onRefresh,
  onSetChatManagement,
  onSetRoute,
  onSetVerbose,
  onSetPaused,
  onRevoke,
}: IMBridgeAuthorizedSectionProps) {
  const { t } = useTranslation("settings");
  const [copiedChatId, setCopiedChatId] = useState<string | null>(null);
  const sectionTitleClass = "text-sm font-semibold text-[var(--color-text-primary)]";
  const compactSecondaryButtonClass = secondaryButtonClass("sm");
  const compactDangerButtonClass = dangerButtonClass("sm");

  useEffect(() => {
    if (!copiedChatId) return;
    const timer = window.setTimeout(() => setCopiedChatId(null), 1600);
    return () => window.clearTimeout(timer);
  }, [copiedChatId]);

  const formatPlatformDisplay = (platform: string) => {
    const normalized = String(platform || "")
      .trim()
      .toLowerCase();
    return t(`imBridge.platforms.${normalized}`, {
      defaultValue: PLATFORM_FALLBACKS[normalized] || platform,
    });
  };

  return (
    <div
      ref={sectionRef}
      data-im-authorized-section
      className={settingsWorkspacePanelClass(isDark)}
    >
      <div className="flex items-center justify-between">
        <h3 className={sectionTitleClass}>{t("imBridge.authorizedChats", "Authorized Chats")}</h3>
        <div className="flex items-center gap-1">
          {!usesAutomaticAuthorization && (
            <>
              <button onClick={onRequestKey} className={compactSecondaryButtonClass}>
                {t("imBridge.requestKey", "Request Key")}
              </button>
              <button onClick={onToggleBindInput} className={compactSecondaryButtonClass}>
                + {t("imBridge.bind", "Bind")}
              </button>
            </>
          )}
          <button
            onClick={onRefresh}
            disabled={authLoading}
            className={compactSecondaryButtonClass}
          >
            {authLoading ? "..." : "↻"}
          </button>
        </div>
      </div>

      <div className="mt-3 flex items-start justify-between gap-3">
        <div className="min-w-0">
          <p id="im-chat-management-label" className="text-sm text-[var(--color-text-secondary)]">
            {t("imBridge.chatManagement", "Allow bridge settings commands in chats")}
          </p>
          <p className="mt-0.5 text-xs leading-5 text-[var(--color-text-muted)]">
            <Trans
              t={t}
              i18nKey="imBridge.chatManagementHint"
              components={{ command: <code className="whitespace-nowrap" /> }}
            />
          </p>
        </div>
        <SettingsSwitch
          checked={allowChatManagement}
          labelledBy="im-chat-management-label"
          busy={chatManagementSaving}
          onChange={onSetChatManagement}
        />
      </div>

      {showBindInput && !usesAutomaticAuthorization && (
        <div className={`${settingsWorkspaceSoftPanelClass(isDark)} mt-3 flex items-center gap-2`}>
          <span className="text-xs shrink-0 text-[var(--color-text-tertiary)]">
            {t("imBridge.bindKey", "Key")}:
          </span>
          <input
            type="text"
            value={bindKey}
            onChange={(e) => onBindKeyChange(e.target.value)}
            placeholder={t("imBridge.bindPlaceholder", "Paste bind key")}
            className={`${inputClass()} flex-1 text-xs`}
            disabled={binding}
          />
          <button
            onClick={onBindChat}
            disabled={binding || !bindKey.trim()}
            className={cn(
              primaryButtonClass(binding),
              "text-xs pointer-fine:min-h-8 pointer-fine:py-1 pointer-fine:text-[13px]",
            )}
          >
            {binding ? "..." : t("imBridge.bind", "Bind")}
          </button>
          <button onClick={onCloseBindInput} className={compactSecondaryButtonClass}>
            ✕
          </button>
        </div>
      )}

      {authError && (
        <p className="text-xs text-red-500" data-status-tone="error">
          {authError}
        </p>
      )}
      {!authError && authInfo && (
        <p className="text-xs text-emerald-600 dark:text-emerald-400" data-status-tone="ok">
          {authInfo}
        </p>
      )}

      {!authLoading && authChats.length === 0 && !authError && (
        <p className="text-xs text-[var(--color-text-muted)]">
          {t("imBridge.noAuthorizedChats", "No authorized chats yet.")}
        </p>
      )}

      {authChats.length > 0 && (
        <div
          className={`${settingsWorkspaceSoftPanelClass(isDark)} mt-3 space-y-0 divide-y divide-[var(--glass-border-subtle)]`}
        >
          {authChats.map((chat) => {
            const key = imRevokeKey(chat.chat_id, chat.thread_id);
            const isRevoking = revoking === key;
            const isPausing = pausing === key;
            const isRouting = routing === key;
            const isDirect = chat.chat_type === "direct";
            const isGroupChat = chat.chat_type === "group";
            const route: IMChatRoute = chat.route === "chet" ? "chet" : "group";
            const isChetRoute = route === "chet";
            const ownerName = String(chat.owner_name || "").trim();
            const primaryLabel = ownerName || chat.chat_id;
            const platformDisplay = formatPlatformDisplay(chat.platform);
            const chetStatusKind = chat.paused
              ? "paused"
              : bridgeRunning
                ? "connected"
                : "disconnected";
            const isChatIdCopied = copiedChatId === key;
            return (
              <div
                key={key}
                data-im-authorized-chat={chat.chat_id}
                data-im-chat-route={route}
                className="space-y-2 py-2.5 first:pt-0 last:pb-0"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className={cn("min-w-[10rem] flex-1", chat.paused && "opacity-60")}>
                    <div className="flex flex-wrap items-center gap-1.5 text-sm text-[var(--color-text-secondary)]">
                      {isDirect ? (
                        <span
                          data-im-chat-type="direct"
                          className="shrink-0 rounded-md bg-[var(--color-bg-tertiary)] px-1.5 py-0.5 text-[11px] font-medium leading-none text-[var(--color-text-secondary)]"
                        >
                          {t("imBridge.chatTypeDirect", "Direct")}
                        </span>
                      ) : isGroupChat ? (
                        <span
                          data-im-chat-type="group"
                          className="shrink-0 rounded-md bg-[var(--color-bg-tertiary)] px-1.5 py-0.5 text-[11px] font-medium leading-none text-[var(--color-text-muted)]"
                        >
                          {t("imBridge.chatTypeGroup", "Group")}
                        </span>
                      ) : null}
                      <span
                        title={chat.chat_id}
                        className="min-w-0 truncate font-medium text-[var(--color-text-primary)]"
                      >
                        {primaryLabel}
                        {chat.thread_id ? ` (thread: ${chat.thread_id})` : ""}
                      </span>
                      {isChetRoute ? (
                        <span
                          data-im-chat-owner
                          className="shrink-0 rounded-full bg-emerald-500/12 px-2 py-0.5 text-[11px] font-medium leading-none text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-200"
                        >
                          {t("imBridge.ownerBadge", "Owner")}
                        </span>
                      ) : null}
                    </div>
                    <div className="mt-0.5 flex min-w-0 flex-wrap items-center gap-x-1.5 text-xs text-[var(--color-text-muted)]">
                      <span className="shrink-0">{platformDisplay}</span>
                      {chat.authorized_at ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="shrink-0 tabular-nums">
                            {new Date(chat.authorized_at * 1000).toLocaleDateString()}
                          </span>
                        </>
                      ) : null}
                      {ownerName ? (
                        <>
                          <span aria-hidden="true">·</span>
                          <button
                            type="button"
                            data-im-chat-id-copy
                            title={t("imBridge.copyChatIdHint", {
                              chatId: chat.chat_id,
                              defaultValue: "{{chatId}} (click to copy)",
                            })}
                            onClick={async () => {
                              const copied = await copyTextToClipboard(chat.chat_id);
                              if (copied) setCopiedChatId(key);
                            }}
                            className="max-w-full truncate rounded-sm font-mono text-[11px] text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                          >
                            {isChatIdCopied
                              ? t("imBridge.chatIdCopied", "Copied")
                              : truncateChatId(chat.chat_id)}
                          </button>
                        </>
                      ) : null}
                    </div>
                  </div>
                  <div className="flex max-w-full shrink-0 flex-wrap items-center gap-2">
                    {isDirect || isChetRoute ? (
                      <SelectCombobox
                        items={[
                          {
                            value: "group",
                            label: t("imBridge.routeGroup", "This Group"),
                            description: t(
                              "imBridge.routeGroupDescription",
                              "Forward messages to this Group (default)",
                            ),
                          },
                          {
                            value: "chet",
                            label: t("imBridge.routeChet", "Chet"),
                            description: t(
                              "imBridge.routeChetDescription",
                              "Talk directly with the global assistant Chet",
                            ),
                          },
                        ]}
                        value={route}
                        disabled={isRouting}
                        onChange={(value) => {
                          const nextRoute: IMChatRoute = value === "chet" ? "chet" : "group";
                          if (nextRoute !== route) {
                            onSetRoute(chat.chat_id, chat.thread_id, nextRoute);
                          }
                        }}
                        ariaLabel={t("imBridge.routeLabel", "Route for this direct chat")}
                        className={cn(inputClass(), "w-28")}
                        contentClassName="min-w-[16rem]"
                        wrapOptionLabels
                      />
                    ) : null}
                    {!isChetRoute ? (
                      <SelectCombobox
                        items={[
                          {
                            value: "all",
                            label: t("imBridge.verboseAll", "All messages"),
                            description: t(
                              "imBridge.relayAllDescription",
                              "Includes messages between agents",
                            ),
                          },
                          {
                            value: "user",
                            label: t("imBridge.verboseUserOnly", "User only"),
                            description: t(
                              "imBridge.relayUserOnlyDescription",
                              "Messages for you and the whole group",
                            ),
                          },
                        ]}
                        value={chat.verbose ? "all" : "user"}
                        onChange={(value) => {
                          const verbose = value === "all";
                          if (verbose !== Boolean(chat.verbose)) {
                            onSetVerbose(chat.chat_id, chat.thread_id, verbose);
                          }
                        }}
                        ariaLabel={t("imBridge.relayLabel", "Messages forwarded to this chat")}
                        className={cn(inputClass(), "w-32")}
                        contentClassName="min-w-[16rem]"
                        wrapOptionLabels
                      />
                    ) : null}
                    <button
                      onClick={() => {
                        // Not disabled while saving: a disabled button would drop keyboard focus.
                        if (pausing !== null) return;
                        onSetPaused(chat.chat_id, chat.thread_id, !chat.paused);
                      }}
                      aria-disabled={pausing !== null || undefined}
                      title={
                        chat.paused
                          ? t(
                              "imBridge.resumeHint",
                              "Paused. Resuming keeps the forwarding choice.",
                            )
                          : t(
                              "imBridge.pauseHint",
                              "Stop forwarding to and from this chat until resumed.",
                            )
                      }
                      className={cn(
                        compactSecondaryButtonClass,
                        "aria-disabled:cursor-not-allowed aria-disabled:opacity-50",
                      )}
                    >
                      {isPausing
                        ? "..."
                        : chat.paused
                          ? t("imBridge.resume", "Resume")
                          : t("imBridge.pause", "Pause")}
                    </button>
                    {chat.authorization_source !== "weixin_login" && (
                      <button
                        onClick={() => onRevoke(chat.chat_id, chat.thread_id)}
                        disabled={isRevoking}
                        className={compactDangerButtonClass}
                      >
                        {isRevoking ? "..." : t("imBridge.revoke", "Revoke")}
                      </button>
                    )}
                  </div>
                </div>
                {isChetRoute ? (
                  <div
                    data-im-chet-route-info
                    data-im-chet-status={chetStatusKind}
                    className={cn(
                      "space-y-1 rounded-r-md border-l-2 bg-[var(--color-bg-secondary)]/45 px-2.5 py-1.5 text-xs leading-5",
                      chetStatusKind === "connected"
                        ? "border-l-emerald-500/50"
                        : "border-l-amber-500/60",
                    )}
                  >
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[var(--color-text-secondary)]">
                      <span className="inline-flex items-center gap-1.5 font-medium">
                        <span
                          aria-hidden="true"
                          className={cn(
                            "h-1.5 w-1.5 rounded-full",
                            chetStatusKind === "connected" ? "bg-emerald-500" : "bg-amber-500",
                          )}
                        />
                        {chetStatusKind === "connected"
                          ? t("imBridge.chetStateConnected", "Connected")
                          : chetStatusKind === "paused"
                            ? t("imBridge.chetStatePaused", "Paused")
                            : t("imBridge.chetStateDisconnected", "Disconnected")}
                      </span>
                      <span aria-hidden="true" className="text-[var(--color-text-muted)]">
                        ·
                      </span>
                      <span>
                        {t("imBridge.chetConnectedAs", {
                          owner: primaryLabel,
                          defaultValue: "Connected as {{owner}}",
                        })}
                      </span>
                      {chat.authorization_source !== "weixin_login" ? (
                        <>
                          <span aria-hidden="true" className="text-[var(--color-text-muted)]">
                            ·
                          </span>
                          <button
                            type="button"
                            data-im-chet-not-you
                            disabled={isRevoking}
                            onClick={() => onRevoke(chat.chat_id, chat.thread_id)}
                            className="rounded-sm text-[var(--color-text-secondary)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--color-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
                          >
                            {t("imBridge.chetNotYou", "Not you?")}
                          </button>
                        </>
                      ) : null}
                    </div>
                    <p className="text-[11px] text-[var(--color-text-muted)]">
                      {t(
                        "imBridge.chetRouteHint",
                        "Talks directly to Chet instead of this Group. Use /send @actor <message> in this chat to reach Group members.",
                      )}
                    </p>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
