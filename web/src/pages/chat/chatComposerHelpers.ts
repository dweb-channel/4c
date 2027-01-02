import type { Dispatch, RefObject, SetStateAction } from "react";
import type {
  Actor,
  GroupMeta,
  LedgerEvent,
  PresentationMessageRef,
  ReplyTarget,
  SharedGroupAgent,
  SharedGroupPerson,
  Task,
  VoiceDocumentMessageRef,
} from "../../types";
import type { DirectMemberWake } from "../../hooks/chat/useDirectMemberWake";
import type {
  ComposerAgentMentionToken,
  ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import type { filterSlashCommands, SlashCommandItem } from "../../utils/slashCommands";
import type { ComposerMentionKind, ComposerMentionSuggestion } from "./chatMentionSuggestions";

export interface ChatComposerProps {
  isDark: boolean;
  isSmallScreen: boolean;
  keepExpanded?: boolean;
  /** Reports activity the composer must stay in view for: recording or an open menu. */
  onHoldChange?: (state: { groupId: string; held: boolean }) => void;
  /** Reports each change between the collapsed row and the full composer. */
  onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
  selectedGroupId: string;
  actors: Actor[];
  recipientActorsBusy?: boolean;
  destGroupId: string;
  setDestGroupId: (groupId: string) => void;
  composerGroupSettled: boolean;
  composerRouteGroups?: GroupMeta[];
  selectedGroupActorsHydrating?: boolean;
  destGroupScopeLabel?: string;
  busy: string;
  sendInFlight: boolean;
  uploadInFlight?: boolean;
  onStopUploadWaiting?: () => void;
  canStopActiveTurn?: boolean;
  stoppingActiveTurn?: boolean;
  onStopActiveTurn?: () => void;
  recentMessages?: LedgerEvent[];
  suggestionSourceMessages?: LedgerEvent[];

  // Reply
  replyTarget: ReplyTarget;
  onCancelReply: () => void;
  quotedPresentationRef: PresentationMessageRef | null;
  onClearQuotedPresentationRef: () => void;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  onQuoteVoiceDocumentRef: (ref: VoiceDocumentMessageRef) => void;
  onClearQuotedVoiceDocumentRef: () => void;

  // Recipients
  /** 处于成员 Tab 的 1 对 1 对话模式时锁定收件人并隐藏群聊 @ 收件人行。 */
  directRecipientId?: string | null;
  directRecipientName?: string;
  directMemberWake?: DirectMemberWake;
  sharedPeople?: SharedGroupPerson[];
  sharedChat?: boolean;
  sharedAgents?: SharedGroupAgent[];
  sharedDefaultRecipient?: string;
  toTokens: string[];
  unavailableRecipients?: string[];
  onToggleRecipient: (token: string) => void;
  onClearRecipients: () => void;

  // Files
  composerFiles: File[];
  onRemoveComposerFile: (index: number) => void;
  appendComposerFiles: (files: File[]) => void;
  fileInputRef: RefObject<HTMLInputElement | null>;

  // Text input
  composerRef: RefObject<HTMLTextAreaElement | null>;
  setComposerText: Dispatch<SetStateAction<string>>;
  prefixOnlyDraft: boolean;
  onSendMessage: () => void;

  // Mention menu
  showMentionMenu: boolean;
  setShowMentionMenu: Dispatch<SetStateAction<boolean>>;
  mentionSuggestions: ComposerMentionSuggestion[];
  taskMentionFilter?: string;
  taskById?: ReadonlyMap<string, Task>;
  pathRoot?: string;
  connectMentionStatus?: "loading" | "incomplete";
  setMentionFilter: Dispatch<SetStateAction<string>>;
  setMentionKind: Dispatch<SetStateAction<ComposerMentionKind>>;
  setMentionActorScope: Dispatch<SetStateAction<"selected" | "destination">>;
  setMentionTargetGroupId: Dispatch<SetStateAction<string>>;
  setMentionTriggerIndex?: Dispatch<SetStateAction<number | null>>;
  composerGroupMentionTokens: ComposerGroupMentionToken[];
  setComposerGroupMentionTokens: Dispatch<SetStateAction<ComposerGroupMentionToken[]>>;
  composerAgentMentionTokens: ComposerAgentMentionToken[];
  setComposerAgentMentionTokens: Dispatch<SetStateAction<ComposerAgentMentionToken[]>>;
  slashCommands: SlashCommandItem[];
}

export const SLASH_COMMAND_PAGE_SIZE = 8;
export const MENTION_MENU_DESKTOP_WIDTH = 320;
const COLLAPSE_AFTER_TAP_MS = 350;
export const EMPTY_TASK_IDS: string[] = [];
export const EMPTY_SLASH_SUGGESTIONS: ReturnType<typeof filterSlashCommands> = [];

/** A tap moves focus just before its click. Collapsing the composer at once
 *  would slide the controls above it out from under that click. */
export function afterTap(apply: () => void) {
  window.setTimeout(apply, COLLAPSE_AFTER_TAP_MS);
}

/** As afterTap, for a press still held: a slow tap is a tap too. */
export function afterRelease(apply: () => void) {
  const released = () => {
    window.removeEventListener("pointerup", released, true);
    window.removeEventListener("pointercancel", released, true);
    afterTap(apply);
  };
  window.addEventListener("pointerup", released, true);
  window.addEventListener("pointercancel", released, true);
}

export function readRootFontScale(): number {
  if (typeof document === "undefined") return 1;
  const rootFontSize = parseFloat(window.getComputedStyle(document.documentElement).fontSize);
  if (!Number.isFinite(rootFontSize) || rootFontSize <= 0) return 1;
  return rootFontSize / 16;
}

export function readIsPreviewUiStyle(): boolean {
  return typeof document !== "undefined" && document.documentElement.dataset.uiStyle === "preview";
}

function cleanVoicePromptContextText(value: unknown, maxLen = 240): string {
  const text = String(value || "")
    .replace(/\s+/g, " ")
    .trim();
  if (text.length <= maxLen) return text;
  return `${text.slice(0, Math.max(1, maxLen - 1)).trimEnd()}…`;
}

export function buildRecentChatExcerptForVoicePrompt(events: LedgerEvent[]): string {
  const rows: string[] = [];
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const event = events[index];
    if (String(event?.kind || "") !== "chat.message") continue;
    const data =
      event?.data && typeof event.data === "object" ? (event.data as Record<string, unknown>) : {};
    const text = cleanVoicePromptContextText(data.text, 220);
    if (!text) continue;
    const by = cleanVoicePromptContextText(event.by || data.by || "unknown", 40) || "unknown";
    rows.push(`${by}: ${text}`);
    if (rows.length >= 4) break;
  }
  return rows.reverse().join("\n").slice(0, 1000);
}

export function resolveRetiredRecipients(params: {
  actors: Actor[];
  destGroupId: string;
  directRecipientId: string | null;
  selectedGroupId: string;
  fixedReply: boolean;
  toTokens: string[];
  sharedChat: boolean;
}): Actor[] {
  const {
    actors,
    destGroupId,
    directRecipientId,
    selectedGroupId,
    fixedReply,
    toTokens,
    sharedChat,
  } = params;
  if (fixedReply || (destGroupId && destGroupId !== selectedGroupId)) return [];
  if (directRecipientId) {
    return actors.filter(
      (actor) => actor.runtime_retired === true && actor.id === directRecipientId,
    );
  }
  const toForeman = (!sharedChat && toTokens.length === 0) || toTokens.includes("@foreman");
  return actors.filter(
    (actor) =>
      actor.runtime_retired === true &&
      (toTokens.includes(actor.id) ||
        toTokens.includes("@all") ||
        (actor.role === "foreman" ? toForeman : toTokens.includes("@peers"))),
  );
}

export function resolvePrimaryTargetActor(params: {
  actors: Actor[];
  nonInternalLocalActors: Actor[];
  destGroupId: string;
  directRecipientId: string | null;
  fixedReply: boolean;
  selectedGroupId: string;
  sharedChat: boolean;
  sharedDefaultRecipientId: string;
  toTokens: string[];
}): Actor | null {
  const {
    actors,
    nonInternalLocalActors,
    destGroupId,
    directRecipientId,
    fixedReply,
    selectedGroupId,
    sharedChat,
    sharedDefaultRecipientId,
    toTokens,
  } = params;
  if (fixedReply || (destGroupId && destGroupId !== selectedGroupId)) return null;
  if (directRecipientId) {
    return actors.find((actor) => actor.id === directRecipientId) ?? null;
  }
  if (toTokens.length > 0) {
    if (toTokens.length !== 1) return null;
    const token = toTokens[0];
    if (!token.startsWith("@")) {
      return actors.find((actor) => actor.id === token) ?? null;
    }
    if (token === "@foreman") {
      return nonInternalLocalActors.find((actor) => actor.role === "foreman") ?? null;
    }
    if (token === "@all" && nonInternalLocalActors.length === 1) {
      return nonInternalLocalActors[0];
    }
    return null;
  }
  if (sharedChat) {
    return sharedDefaultRecipientId
      ? (actors.find((actor) => actor.id === sharedDefaultRecipientId) ?? null)
      : null;
  }
  if (nonInternalLocalActors.length === 1) return nonInternalLocalActors[0];
  return nonInternalLocalActors.find((actor) => actor.role === "foreman") ?? null;
}

export function resolveComposerPlaceholder(params: {
  t: (key: string, options?: Record<string, unknown>) => string;
  showSuggestedUserMessage: boolean;
  showTypingPlaceholder: boolean;
  isDirectMemberChat: boolean;
  memberWake: DirectMemberWake;
  wakeOnSend: boolean;
  directMemberDisplayName: string;
  sharedChat: boolean;
  sharedDefaultRecipientName: string;
  sharedPlainTarget: boolean;
  compactViewport: boolean;
  isPreviewUiStyle: boolean;
}): string {
  const {
    t,
    showSuggestedUserMessage,
    showTypingPlaceholder,
    isDirectMemberChat,
    memberWake,
    wakeOnSend,
    directMemberDisplayName,
    sharedChat,
    sharedDefaultRecipientName,
    sharedPlainTarget,
    compactViewport,
    isPreviewUiStyle,
  } = params;
  if (showSuggestedUserMessage || showTypingPlaceholder) return "";
  if (isDirectMemberChat) {
    const memberPlaceholder =
      memberWake === "waking"
        ? "workView.memberWaking"
        : memberWake === "manual"
          ? "workView.memberManualStart"
          : wakeOnSend
            ? "workView.memberWakeOnSend"
            : "workView.directMemberPlaceholder";
    return t(memberPlaceholder, { name: directMemberDisplayName });
  }
  if (sharedChat) {
    return sharedDefaultRecipientName
      ? t("sharedChat.placeholderDefault", { name: sharedDefaultRecipientName })
      : t(sharedPlainTarget ? "sharedChat.placeholder" : "messagePlaceholder");
  }
  if (compactViewport) return t("messagePlaceholder");
  return isPreviewUiStyle ? t("composerPromptTask") : t("messagePlaceholderDesktop");
}
