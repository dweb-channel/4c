import { TriggerMenuInput } from "@ui-sdk/react/trigger-menu";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { AttachmentIcon, SendIcon, StopIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import {
  pruneComposerGroupMentionTokens,
  type ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import {
  formatAttachmentsTooLargeError,
  formatFolderAttachmentsError,
} from "../../hooks/useDragDrop";
import { useOrderedGroups } from "../../hooks/useOrderedGroups";
import { ChatMentionMenu } from "../../pages/chat/ChatMentionMenu";
import {
  buildChetGroupMentionSuggestions,
  type ComposerMentionSuggestion,
} from "../../pages/chat/chatMentionSuggestions";
import { ComposerFileTray } from "../../pages/chat/ComposerFileTray";
import { ComposerMentionOverlay } from "../../pages/chat/ComposerMentionOverlay";
import { ComposerSuggestionPopup } from "../../pages/chat/ComposerSuggestionPopup";
import { ComposerTriggerMenu } from "../../pages/chat/ComposerTriggerMenu";
import { getMentionMenuLeft, getMentionTriggerX } from "../../pages/chat/mentionMenuPosition";
import { useComposerMentionInput } from "../../pages/chat/useComposerMentionInput";
import { CHET_MAX_ATTACHMENTS, CHET_MAX_GROUPS } from "../../services/api/chet";
import type { ProcessRecoveryOwner } from "../../services/api/processRecovery";
import { useGroupStore, useUIStore } from "../../stores";
import { draftMessageKey } from "../../stores/useAttachmentPreviewStore";
import { isComposerSendKeystroke } from "../../stores/composerSendKey";
import { classNames } from "../../utils/classNames";
import { clipboardFiles } from "../../utils/clipboardFiles";
import { chetPreviewPanelGroupId, type ChetUploadProgress } from "./chetDraftAttachments";
import { useChetName, useChetScope } from "./chetScope";
import { chetRefusalText, isChetNetworkError } from "./chetText";
import type { ChetComposerProblem } from "./useChetConversation";
import type { ChetFileFormatters } from "./useChetDraftState";

const MENTION_MENU_DESKTOP_WIDTH = 320;
const EMPTY_AGENT_TOKENS: never[] = [];
const EMPTY_TASK_TOKENS: never[] = [];
const TEXT_LAYOUT = "px-3 pt-2.5 pb-1.5 whitespace-pre-wrap break-words";

function Notice({
  tone,
  children,
  actions,
}: {
  tone: "warning" | "error" | "info";
  children: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div
      role={tone === "info" ? "status" : "alert"}
      data-status-tone={tone === "info" ? undefined : tone}
      className={`flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-xs leading-5 ${
        tone === "error"
          ? "text-rose-600 dark:text-rose-300"
          : tone === "warning"
            ? "text-amber-700 dark:text-amber-300"
            : "text-[var(--color-text-muted)]"
      }`}
    >
      <span className="min-w-0 flex-1 break-words">{children}</span>
      {actions ? (
        <span className="flex flex-none flex-wrap items-center gap-1">{actions}</span>
      ) : null}
    </div>
  );
}

/**
 * Chet message composer reusing the Working Group @ mention input, highlight overlay,
 * file tray, clipboard paste, and file picker with per-Chet isolated state.
 */
export function ChetComposer({
  draft,
  groupTokens = [],
  linkedGroupIds = [],
  files = [],
  uploading = null,
  onCancelUpload,
  attachmentNotice = "",
  storageAvailable,
  problem,
  duplicateRisk,
  onText,
  onGroupTokens,
  onAppendFiles,
  onRemoveFile,
  onDismissAttachmentNotice,
  onSend,
  onSendWithoutLinkedGroups,
  onRetryLinkedGroups,
  onDismissProblem,
  onReviewRecovery,
  working = false,
  onStopWork,
  sendBlocked = "",
  pausedNotice,
}: {
  draft: string;
  groupTokens?: ComposerGroupMentionToken[];
  linkedGroupIds?: readonly string[];
  files?: File[];
  uploading?: ChetUploadProgress | null;
  onCancelUpload?: () => void;
  attachmentNotice?: string;
  storageAvailable: boolean;
  problem: ChetComposerProblem | null;
  duplicateRisk: boolean;
  onText(text: string | ((current: string) => string)): void;
  onGroupTokens?: (
    tokens:
      | ComposerGroupMentionToken[]
      | ((current: ComposerGroupMentionToken[]) => ComposerGroupMentionToken[]),
  ) => void;
  onAppendFiles?: (files: readonly File[], formatters?: ChetFileFormatters) => Promise<void> | void;
  onRemoveFile?: (index: number) => void;
  onDismissAttachmentNotice?: () => void;
  onSend(): void;
  onSendWithoutLinkedGroups?: () => void;
  onRetryLinkedGroups?: () => void;
  onDismissProblem(): void;
  onReviewRecovery(owners: ProcessRecoveryOwner[]): void;
  /** Chet 当前正在处理任务：输入框为空时右下角切换为简洁停止按钮。 */
  working?: boolean;
  onStopWork?: () => void;
  /** Why nothing can be sent now (Chet is stopped); the draft stays editable. */
  sendBlocked?: string;
  /** What a stopped Chet says above the box, with the key that lets it take messages again. */
  pausedNotice?: { text: string; warning: boolean; action: ReactNode };
}) {
  const { t } = useTranslation(["modals", "chat", "common"]);
  const name = useChetName();
  const further = useChetScope();
  const isSmallScreen = useUIStore((state) => state.isSmallScreen);
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const orderedGroups = useOrderedGroups();

  const composerBoxRef = useRef<HTMLDivElement | null>(null);
  const composerRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const groupTokensRef = useRef(groupTokens);
  groupTokensRef.current = groupTokens;

  const [showMentionMenu, setShowMentionMenu] = useState(false);
  const [mentionFilter, setMentionFilter] = useState("");
  const [mentionMenuLeft, setMentionMenuLeft] = useState(8);
  const [mentionComposing, setMentionComposing] = useState(false);
  const [scrollTop, setScrollTop] = useState(0);
  const [floatingTrayClearance, setFloatingTrayClearance] = useState(0);

  // Measure the Preview floating attachment tray so Chet reserves matching headroom above the
  // composer without covering the last message or failure notices, including multi-row wraps.
  useLayoutEffect(() => {
    if (files.length === 0) {
      setFloatingTrayClearance(0);
      return;
    }
    const measure = () => {
      const tray = composerBoxRef.current?.querySelector<HTMLElement>("[data-composer-file-tray]");
      if (!tray || typeof window === "undefined") {
        setFloatingTrayClearance(0);
        return;
      }
      if (window.getComputedStyle(tray).position !== "absolute") {
        setFloatingTrayClearance(0);
        return;
      }
      // Tray sits at bottom: calc(100% - 0.5rem) (8px inside the composer top edge).
      const height = tray.offsetHeight || Math.ceil(tray.getBoundingClientRect().height);
      const next = height > 0 ? Math.max(0, Math.ceil(height - 6)) : 0;
      setFloatingTrayClearance((current) => (current === next ? current : next));
    };
    measure();
    const tray = composerBoxRef.current?.querySelector<HTMLElement>("[data-composer-file-tray]");
    const observer =
      tray && typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    if (observer && tray) observer.observe(tray);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [files]);

  const previewGroupId = chetPreviewPanelGroupId(further?.id);
  const draftKey = draftMessageKey(`chet:${further?.id ?? "default"}`);
  const fontSize = isSmallScreen ? 15 : 13;
  const lineHeight = isSmallScreen ? 24 : 20;
  const minHeight = "64px";
  const maxHeight = "160px";

  const fileFormatters = useMemo<ChetFileFormatters>(
    () => ({
      folders: (folders) => formatFolderAttachmentsError(folders),
      tooLarge: (tooLarge) => formatAttachmentsTooLargeError(tooLarge),
      overflow: (skipped) =>
        t("modals:chet.composer.maxAttachments", { max: CHET_MAX_ATTACHMENTS, skipped }),
    }),
    [t],
  );

  const updateMentionMenuPosition = useCallback(
    (textToTrigger: string) => {
      const el = composerRef.current;
      if (!el || isSmallScreen) {
        setMentionMenuLeft(8);
        return;
      }
      setMentionMenuLeft(
        getMentionMenuLeft({
          triggerX: getMentionTriggerX(el, textToTrigger),
          containerWidth: el.clientWidth,
          menuWidth: MENTION_MENU_DESKTOP_WIDTH,
        }),
      );
    },
    [isSmallScreen],
  );

  const suggestionAnchor = useMemo(
    () => ({
      getBoundingClientRect: () => {
        const box = (
          composerBoxRef.current ?? composerRef.current?.parentElement
        )?.getBoundingClientRect();
        if (!box) return new DOMRect();
        const left = isSmallScreen ? 8 : mentionMenuLeft;
        // On desktop, offset the anchor down to match the popup's sideOffset + margin so the
        // menu's bottom edge rests on the composer top border and cleanly covers the floating tray.
        const top = isSmallScreen ? box.top : box.top + 22;
        return new DOMRect(
          box.left + left,
          top,
          isSmallScreen ? Math.max(0, box.width - 16) : 0,
          0,
        );
      },
    }),
    [isSmallScreen, mentionMenuLeft],
  );

  const formatChetGroupToken = useCallback((selected: ComposerMentionSuggestion) => {
    const label = String(selected.label || selected.value || "").trim();
    return label.startsWith("@") ? label : `@${label}`;
  }, []);

  const [groupLimitNotice, setGroupLimitNotice] = useState("");
  const handleGroupTokens = useCallback(
    (
      next:
        | ComposerGroupMentionToken[]
        | ((current: ComposerGroupMentionToken[]) => ComposerGroupMentionToken[]),
    ) => {
      setGroupLimitNotice("");
      onGroupTokens?.(next);
    },
    [onGroupTokens],
  );

  const handleGroupLimitReached = useCallback(() => {
    setGroupLimitNotice(t("modals:chet.composer.maxGroups", { max: CHET_MAX_GROUPS }));
  }, [t]);

  const { clearActiveMention, rememberSelection, selectMention, updateMenu, updateText } =
    useComposerMentionInput({
      text: draft,
      getState: () => ({
        text: draftRef.current,
        groupTokens: groupTokensRef.current,
        agentTokens: EMPTY_AGENT_TOKENS,
      }),
      composerRef,
      setText: onText,
      setGroupTokens: handleGroupTokens,
      setShowMenu: setShowMentionMenu,
      setFilter: setMentionFilter,
      updateMenuPosition: updateMentionMenuPosition,
      triggers: ["@"],
      atKind: "group",
      formatGroupToken: formatChetGroupToken,
      maxUniqueGroups: CHET_MAX_GROUPS,
      reservedGroupIds: linkedGroupIds,
      onGroupLimitReached: handleGroupLimitReached,
    });

  const isUploading = Boolean(uploading);
  const wasUploadingRef = useRef(isUploading);
  useEffect(() => {
    const wasUploading = wasUploadingRef.current;
    wasUploadingRef.current = isUploading;
    if (isUploading) {
      setShowMentionMenu(false);
    } else if (wasUploading && (draftRef.current || files.length > 0)) {
      // Restore focus to the composer after a failed or cancelled upload.
      composerRef.current?.focus();
    }
  }, [files.length, isUploading]);

  const mentionSuggestions = useMemo(
    () =>
      showMentionMenu && !mentionComposing && !isUploading
        ? buildChetGroupMentionSuggestions(orderedGroups, selectedGroupId, mentionFilter)
        : [],
    [isUploading, mentionComposing, mentionFilter, orderedGroups, selectedGroupId, showMentionMenu],
  );
  const hasMentionChoices = showMentionMenu && !isUploading && mentionSuggestions.length > 0;

  const liveGroupTokens = useMemo(
    () => pruneComposerGroupMentionTokens({ text: draft, tokens: groupTokens }),
    [draft, groupTokens],
  );

  useEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(160, Math.max(64, el.scrollHeight))}px`;
  }, [draft, isSmallScreen]);

  const canSend = (Boolean(draft.trim()) || files.length > 0) && !sendBlocked && !isUploading;

  let notice: ReactNode = null;
  if (problem?.code === "chet_group_limit") {
    notice = (
      <Notice
        tone="warning"
        actions={
          <Button type="button" variant="ghost" size="sm" data-lcd-key onClick={onDismissProblem}>
            {t("modals:codexVoiceDismissError")}
          </Button>
        }
      >
        {t("modals:chet.composer.maxGroups", { max: CHET_MAX_GROUPS })}
      </Notice>
    );
  } else if (problem?.code === "chet_linked_groups_unavailable") {
    notice = (
      <Notice
        tone="warning"
        actions={
          <>
            {onRetryLinkedGroups ? (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                data-lcd-key
                data-chet-linked-groups-send-retry
                onClick={onRetryLinkedGroups}
              >
                {t("common:retry")}
              </Button>
            ) : null}
            {onSendWithoutLinkedGroups ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-lcd-key
                data-chet-linked-groups-send-anyway
                onClick={onSendWithoutLinkedGroups}
              >
                {t("modals:chet.linkedGroups.sendAnyway")}
              </Button>
            ) : null}
            <Button type="button" variant="ghost" size="sm" data-lcd-key onClick={onDismissProblem}>
              {t("modals:codexVoiceDismissError")}
            </Button>
          </>
        }
      >
        {t("modals:chet.linkedGroups.sendBlocked")}
      </Notice>
    );
  } else if (problem) {
    notice = (
      <Notice
        tone="error"
        actions={
          <>
            {problem.recoveryOwners.length ? (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                data-lcd-key
                onClick={() => onReviewRecovery(problem.recoveryOwners)}
              >
                {t("modals:codexVoiceReviewRecoveryRecords")}
              </Button>
            ) : null}
            <Button type="button" variant="ghost" size="sm" data-lcd-key onClick={onDismissProblem}>
              {t("modals:codexVoiceDismissError")}
            </Button>
          </>
        }
      >
        {isChetNetworkError(problem.code, problem.message)
          ? t("modals:chet.composer.networkOffline")
          : t("modals:chet.composer.refused", {
              error: chetRefusalText(t, problem.code, problem.message),
            })}
      </Notice>
    );
  } else if (attachmentNotice) {
    notice = (
      <Notice
        tone="warning"
        actions={
          onDismissAttachmentNotice ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-lcd-key
              onClick={onDismissAttachmentNotice}
            >
              {t("modals:codexVoiceDismissError")}
            </Button>
          ) : null
        }
      >
        {attachmentNotice}
      </Notice>
    );
  } else if (groupLimitNotice) {
    notice = (
      <Notice
        tone="warning"
        actions={
          <Button
            type="button"
            variant="ghost"
            size="sm"
            data-lcd-key
            onClick={() => setGroupLimitNotice("")}
          >
            {t("modals:codexVoiceDismissError")}
          </Button>
        }
      >
        {groupLimitNotice}
      </Notice>
    );
  } else if (pausedNotice) {
    notice = (
      <Notice tone={pausedNotice.warning ? "warning" : "info"} actions={pausedNotice.action}>
        {pausedNotice.text}
      </Notice>
    );
  } else if (duplicateRisk) {
    notice = <Notice tone="warning">{t("modals:chet.composer.duplicateRisk")}</Notice>;
  } else if (!storageAvailable) {
    notice = <Notice tone="info">{t("modals:chet.composer.storageUnavailable")}</Notice>;
  }

  return (
    <form
      className="flex-none border-t border-[var(--glass-border-subtle)] px-4 pt-3 pb-[max(0.75rem,env(safe-area-inset-bottom,0px))] sm:px-6 sm:pb-[max(0.875rem,env(safe-area-inset-bottom,0px))]"
      data-chet-composer
      onSubmit={(event) => {
        event.preventDefault();
        if (canSend) onSend();
      }}
    >
      <div className="mx-auto flex max-w-3xl flex-col gap-2">
        {notice}
        <input
          ref={fileInputRef}
          type="file"
          multiple
          className="hidden"
          data-chet-file-input
          onChange={(event) => {
            const incoming = Array.from(event.target.files || []);
            if (incoming.length > 0) void onAppendFiles?.(incoming, fileFormatters);
            event.target.value = "";
          }}
        />
        <div
          ref={composerBoxRef}
          className="relative flex min-w-0 flex-col rounded-xl border border-[var(--glass-border-subtle)] bg-[var(--glass-panel-bg)] transition-[border-color,margin-top] duration-200 ease-out motion-reduce:transition-none focus-within:border-[var(--color-border-focus)]"
          style={floatingTrayClearance ? { marginTop: `${floatingTrayClearance}px` } : undefined}
          data-composer-surface
          data-chet-composer-box
        >
          <ComposerFileTray
            groupId={previewGroupId}
            files={files}
            onRemove={isUploading ? undefined : onRemoveFile}
            removeLabel={(file) => t("chat:removeAttachment", { name: file.name })}
            draftKey={draftKey}
          />
          <div className="relative min-w-0">
            {liveGroupTokens.length > 0 ? (
              <ComposerMentionOverlay
                text={draft}
                groupTokens={liveGroupTokens}
                agentTokens={EMPTY_AGENT_TOKENS}
                taskTokens={EMPTY_TASK_TOKENS}
                scrollTop={scrollTop}
                textLayout={TEXT_LAYOUT}
                minHeight={minHeight}
                maxHeight={maxHeight}
                fontSize={fontSize}
                lineHeight={lineHeight}
              />
            ) : null}
            <ComposerTriggerMenu
              fieldRef={composerRef}
              text={draft}
              mentions={mentionSuggestions}
              open={hasMentionChoices}
              loading={false}
              atKind="group"
              onMention={selectMention}
              onDismiss={() => {
                setShowMentionMenu(false);
                clearActiveMention();
              }}
            >
              <TriggerMenuInput
                ref={composerRef}
                readOnly={isUploading}
                className={classNames(
                  "relative block w-full resize-none overflow-y-auto border-none bg-transparent text-[var(--color-text-primary)] placeholder:text-[var(--color-text-muted)] focus:outline-none focus:ring-0 focus-visible:shadow-none",
                  isUploading && "opacity-75",
                  TEXT_LAYOUT,
                )}
                style={{
                  minHeight,
                  maxHeight,
                  fontSize: `${fontSize}px`,
                  lineHeight: `${lineHeight}px`,
                }}
                value={draft}
                rows={2}
                aria-label={t("modals:chet.composer.inputLabel", { name })}
                placeholder={t("modals:chet.composer.placeholder", { name })}
                title={t("chat:sendKeyEnter")}
                onBeforeInput={(event) => {
                  if (isUploading) return;
                  rememberSelection(event.currentTarget);
                }}
                onCompositionStart={() => setMentionComposing(true)}
                onCompositionEnd={() => setMentionComposing(false)}
                onPaste={(event) => {
                  if (isUploading) {
                    event.preventDefault();
                    return;
                  }
                  const pasted = clipboardFiles(event.clipboardData);
                  if (pasted.length === 0) return;
                  event.preventDefault();
                  void onAppendFiles?.(pasted, fileFormatters);
                }}
                onChange={(event) => {
                  if (isUploading) return;
                  const input = event.target;
                  const val = input.value;
                  const caret = updateText(
                    val,
                    input.selectionStart,
                    input.selectionEnd,
                    (event.nativeEvent as InputEvent).inputType,
                  );
                  updateMenu(val, caret, Math.min(input.selectionEnd, val.length));
                }}
                onSelect={(event) => {
                  if (isUploading) return;
                  const input = event.currentTarget;
                  rememberSelection(input);
                  if (showMentionMenu) {
                    updateMenu(input.value, input.selectionStart, input.selectionEnd);
                  }
                }}
                onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
                onBlur={() => {
                  setTimeout(() => {
                    const field = composerRef.current;
                    if (field && field.ownerDocument.activeElement !== field) {
                      setShowMentionMenu(false);
                    }
                  }, 150);
                }}
                onKeyDownCapture={(event) => {
                  const native = event.nativeEvent as KeyboardEvent & { keyCode?: number };
                  if (native.isComposing || native.keyCode === 229) {
                    event.stopPropagation();
                  }
                }}
                onKeyDown={(event) => {
                  if (isUploading) return;
                  const native = event.nativeEvent as KeyboardEvent & { keyCode?: number };
                  if (native.isComposing || native.keyCode === 229) return;
                  if (
                    hasMentionChoices &&
                    ["ArrowDown", "ArrowUp", "Tab", "Enter", "Escape"].includes(event.key)
                  ) {
                    return;
                  }
                  if (event.key === "Escape" && showMentionMenu) {
                    event.preventDefault();
                    setShowMentionMenu(false);
                    clearActiveMention();
                    return;
                  }
                  if (event.key !== "Enter") return;
                  if (!isComposerSendKeystroke(event)) return;
                  event.preventDefault();
                  if (canSend) onSend();
                }}
              />
              <ComposerSuggestionPopup
                active={hasMentionChoices}
                anchor={suggestionAnchor}
                commands={false}
              >
                <ChatMentionMenu items={mentionSuggestions} groupTrigger="@" />
              </ComposerSuggestionPopup>
            </ComposerTriggerMenu>
          </div>
          <div
            className="flex items-center justify-between gap-2 px-2 pb-2 pt-1"
            data-chet-composer-actions
          >
            <div className="flex min-w-0 items-center gap-2">
              <button
                type="button"
                data-chet-attach
                disabled={isUploading || Boolean(sendBlocked)}
                onClick={() => fileInputRef.current?.click()}
                aria-label={t("chat:attachFile")}
                title={t("chat:attachFile")}
                className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg)] hover:text-[var(--color-text-primary)] disabled:pointer-events-none disabled:opacity-40 max-sm:h-11 max-sm:w-11"
              >
                <AttachmentIcon size={18} aria-hidden="true" />
              </button>
              {uploading ? (
                <div className="flex min-w-0 items-center gap-1.5">
                  <span
                    role="status"
                    data-chet-upload-progress
                    className="truncate text-xs tabular-nums text-[var(--color-text-muted)]"
                  >
                    {t("modals:chet.composer.uploading", {
                      completed: uploading.completed,
                      total: uploading.total,
                    })}
                  </span>
                  {onCancelUpload ? (
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      data-lcd-key
                      data-chet-upload-cancel
                      className="!min-h-6 !px-1.5 text-xs"
                      onClick={onCancelUpload}
                    >
                      {t("common:cancel")}
                    </Button>
                  ) : null}
                </div>
              ) : null}
            </div>
            {working && onStopWork && !draft.trim() && files.length === 0 && !isUploading ? (
              <Button
                type="button"
                variant="default"
                size="sm"
                data-chet-stop-work
                className="shrink-0 max-sm:min-h-11"
                onClick={onStopWork}
                aria-label={t("chat:stopActiveTurn", { defaultValue: "停止当前执行" })}
                title={t("chat:stopActiveTurn", { defaultValue: "停止当前执行" })}
              >
                <StopIcon size={12} strokeWidth={1.6} aria-hidden="true" />
                {t("chat:stopAction", { defaultValue: "停止" })}
              </Button>
            ) : (
              <Button
                type="submit"
                size="sm"
                className="shrink-0 max-sm:min-h-11"
                disabled={!canSend}
                title={sendBlocked || undefined}
              >
                <SendIcon size={15} aria-hidden="true" />
                {t("modals:chet.composer.send")}
              </Button>
            )}
          </div>
        </div>
      </div>
    </form>
  );
}
