import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type FocusEvent,
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from "react";
import type { PresentationMessageRef, ReplyTarget, VoiceDocumentMessageRef } from "../../types";
import { useUIStore } from "../../stores/useUIStore";
import { useShortTouchViewport } from "../../hooks/useShortTouchViewport";
import { useComposerHeightResize } from "./useComposerHeightResize";
import { useComposerTextareaAutoResize } from "./useComposerTextareaAutoResize";
import {
  afterRelease,
  afterTap,
  readIsPreviewUiStyle,
  readRootFontScale,
} from "./chatComposerHelpers";

export function useComposerLayoutState(params: {
  selectedGroupId: string;
  destGroupId: string;
  composerGroupSettled: boolean;
  isSmallScreen: boolean;
  keepExpanded: boolean;
  composerText: string;
  composerFilesCount: number;
  replyTarget: ReplyTarget;
  quotedPresentationRef: PresentationMessageRef | null;
  quotedVoiceDocumentRef: VoiceDocumentMessageRef | null;
  showSuggestedUserMessage: boolean;
  showMentionMenu: boolean;
  showSlashMenu: boolean;
  busy: string;
  sendInFlight: boolean;
  composerRef: RefObject<HTMLTextAreaElement | null>;
  onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
  onHoldChange?: (state: { groupId: string; held: boolean }) => void;
}) {
  const {
    selectedGroupId,
    destGroupId,
    composerGroupSettled,
    isSmallScreen,
    keepExpanded,
    composerText,
    composerFilesCount,
    replyTarget,
    quotedPresentationRef,
    quotedVoiceDocumentRef,
    showSuggestedUserMessage,
    showMentionMenu,
    showSlashMenu,
    busy,
    sendInFlight,
    composerRef,
    onCompactChange,
    onHoldChange,
  } = params;

  const [composerFocused, setComposerFocused] = useState(false);
  // A member key shows its terminal once its click has landed: the composer it took focus
  // from collapses at once instead of after the tap delay, so the terminal view measures
  // its final space before placing the member's pane.
  const terminalRevealNonce = useUIStore((s) => s.terminalRevealNonce);
  useLayoutEffect(() => {
    if (!terminalRevealNonce) return;
    setComposerFocused(document.activeElement === composerRef.current);
  }, [terminalRevealNonce, composerRef]);

  const [expandedGroup, setExpandedGroup] = useState("");
  const [voiceBlocksCompact, setVoiceBlocksCompact] = useState(false);
  const [hintMinHeight, setHintMinHeight] = useState(0);
  const shortTouchViewport = useShortTouchViewport();
  const compactViewport = isSmallScreen || shortTouchViewport;
  // Phones collapse an idle composer to one row.
  const compactMode = compactViewport;

  const [rootFontScale, setRootFontScale] = useState(readRootFontScale);
  const [isPreviewUiStyle, setIsPreviewUiStyle] = useState(readIsPreviewUiStyle);
  const footerRef = useRef<HTMLElement>(null);
  const composerResize = useComposerHeightResize({
    footerRef,
    composerRef,
    // A dragged height would fight the terminal layout, which keeps its panes while typing.
    enabled: !compactMode,
    scale: rootFontScale,
  });

  const composerFontSize = (isSmallScreen ? 15 : isPreviewUiStyle ? 14 : 13) * rootFontScale;
  const composerLineHeight = (isSmallScreen ? 22 : isPreviewUiStyle ? 22 : 20) * rootFontScale;
  const minComposerHeight = compactMode
    ? Math.max(36, composerLineHeight + 12 * rootFontScale)
    : composerResize.minHeight;
  const maxComposerHeight = compactMode ? 112 * rootFontScale : composerResize.maxHeight;
  const expandedMinHeight = compactMode
    ? `${minComposerHeight}px`
    : `var(--composer-min-height, ${minComposerHeight}px)`;
  const expandedMaxHeight = compactMode
    ? `${maxComposerHeight}px`
    : `var(--composer-max-height, ${maxComposerHeight}px)`;

  useEffect(() => {
    if (!compactMode) return;
    const closeWhenOutside = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Element) || footerRef.current?.contains(target)) return;
      if (target.closest('[role="dialog"], [role="menu"], [role="listbox"]')) return;
      afterRelease(() => setExpandedGroup(""));
    };
    document.addEventListener("pointerdown", closeWhenOutside, true);
    return () => document.removeEventListener("pointerdown", closeWhenOutside, true);
  }, [compactMode]);

  useEffect(() => {
    const observer = new MutationObserver(() => {
      setRootFontScale(readRootFontScale());
      setIsPreviewUiStyle(readIsPreviewUiStyle());
    });

    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style", "data-ui-style"],
    });
    return () => observer.disconnect();
  }, []);

  const compact = Boolean(
    compactMode &&
    selectedGroupId &&
    composerGroupSettled &&
    !keepExpanded &&
    expandedGroup !== selectedGroupId &&
    !composerFocused &&
    !composerText &&
    composerFilesCount === 0 &&
    !replyTarget &&
    !quotedPresentationRef &&
    !quotedVoiceDocumentRef &&
    !showSuggestedUserMessage &&
    !showMentionMenu &&
    !showSlashMenu &&
    !voiceBlocksCompact &&
    !busy &&
    // The compact row has no Send key, so a send in flight keeps its spinner and
    // the stop-upload key in view.
    !sendInFlight &&
    (!destGroupId || destGroupId === selectedGroupId),
  );

  useLayoutEffect(() => {
    onCompactChange?.({ groupId: selectedGroupId, compact });
  }, [compact, onCompactChange, selectedGroupId]);

  // Recording keeps its stop key in view, and an open menu stays where it is being used.
  const held = voiceBlocksCompact || showSlashMenu || showMentionMenu;
  useLayoutEffect(() => {
    onHoldChange?.({ groupId: selectedGroupId, held });
  }, [held, onHoldChange, selectedGroupId]);

  useComposerTextareaAutoResize({
    composerRef,
    value: composerText,
    minHeight: compact ? 36 : minComposerHeight,
    maxHeight: compact ? 36 : maxComposerHeight,
  });

  const focusSelectedRecipient = () => {
    requestAnimationFrame(() => {
      const row = footerRef.current?.querySelector<HTMLElement>("[data-composer-recipient-row]");
      (
        row?.querySelector<HTMLButtonElement>("[data-unavailable-recipient]") ||
        row?.querySelector<HTMLButtonElement>('button[aria-pressed="true"]') ||
        row?.querySelector<HTMLButtonElement>("button")
      )?.focus();
    });
  };

  const expandCompactRecipients = () => {
    setExpandedGroup(selectedGroupId);
    focusSelectedRecipient();
  };

  const onFooterPointerDownCapture = (event: ReactPointerEvent<HTMLElement>) => {
    if (
      compactMode &&
      event.target instanceof Element &&
      event.currentTarget.contains(event.target) &&
      event.target.closest("button, [data-composer-attach]")
    ) {
      // The compact chip leaves the DOM as soon as the row expands, before
      // a touch click fires. Restore focus after that row is rendered.
      if (compact && event.target.closest(".compact-composer-recipients")) {
        expandCompactRecipients();
      } else if (!compact) {
        // Keep an already expanded row open while focus moves from the
        // textarea to a recipient, attachment, or voice control.
        setExpandedGroup(selectedGroupId);
      }
    }
  };

  const onFooterClickCapture = (event: MouseEvent<HTMLElement>) => {
    // 紧凑态下点击原生 <label data-composer-attach> 或模型快切胶囊不在此刻触发展开重排，
    // 避免 iOS Safari/WKWebView 吞掉系统文件选择器手势或导致模型快切浮层锚点跳动。
    if (
      compact &&
      event.target instanceof Element &&
      event.target.closest("button") &&
      !event.target.closest("[data-composer-attach]") &&
      !event.target.closest("[data-composer-runtime-pill]")
    ) {
      // Let the first tap reach the compact control before the layout moves.
      setExpandedGroup(selectedGroupId);
    }
  };

  const onFooterBlurCapture = (event: FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget;
    if (
      next instanceof Element &&
      !event.currentTarget.contains(next) &&
      !next.closest('[role="dialog"], [role="menu"], [role="listbox"]')
    ) {
      afterTap(() => setExpandedGroup(""));
    }
  };

  return {
    footerRef,
    composerFocused,
    setComposerFocused,
    setVoiceBlocksCompact,
    hintMinHeight,
    setHintMinHeight,
    compactViewport,
    compactMode,
    compact,
    isPreviewUiStyle,
    composerResize,
    composerFontSize,
    composerLineHeight,
    expandedMinHeight,
    expandedMaxHeight,
    expandCompactRecipients,
    onFooterPointerDownCapture,
    onFooterClickCapture,
    onFooterBlurCapture,
  };
}
