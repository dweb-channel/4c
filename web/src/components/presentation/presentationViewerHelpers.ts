import type { GroupPresentation, LedgerEvent, PresentationMessageRef } from "../../types";
import { buttonVariants } from "../ui/button-variants";
import type { PresentationWebPreviewMode } from "./PresentationWebPreviewPanel";

export type PresentationViewerBaseProps = {
  isDark: boolean;
  readOnly?: boolean;
  groupId: string;
  slotId: string;
  presentation: GroupPresentation | null;
  sourceEvent?: LedgerEvent | null;
  focusRef?: PresentationMessageRef | null;
  focusEventId?: string | null;
  /** The viewer can stay mounted while its resource tab is hidden. */
  visible?: boolean;
  /** Resource tabs reattach to an existing Group/slot session after a remount. */
  reuseExistingSession?: boolean;
  onQuoteInChat?: (payload: { slotId: string; ref?: PresentationMessageRef | null }) => void;
  onOpenMessageContext?: (eventId: string) => void;
  onReplyToMessage?: (event: LedgerEvent) => void;
  onReplaceSlot?: (slotId: string) => void;
  onClearSlot?: (slotId: string) => void | Promise<void>;
  onSelectSlot?: (slotId: string) => void;
  onPinSlot?: (slotId: string) => void;
  onCollapse?: () => void;
  onClose: () => void;
};

export type PresentationViewerProps = PresentationViewerBaseProps & {
  variant: "modal" | "split";
  /** The resource panel supplies its own title, close and layout controls. */
  embedded?: boolean;
  isOpen?: boolean;
  supportsSplit?: boolean;
  onOpenSplit?: () => void;
  onOpenWindow?: () => void;
};

export type PresentationViewerModalProps = PresentationViewerBaseProps & {
  isOpen: boolean;
  supportsSplit?: boolean;
  onOpenSplit?: () => void;
};

export type PresentationViewerSplitPanelProps = PresentationViewerBaseProps & {
  onOpenWindow?: () => void;
  embedded?: boolean;
};

export type PresentationSnapshotViewMode = "hidden" | "compare" | "snapshot";
export type PresentationSnapshotMobileTab = "live" | "snapshot";
export type PresentationPreviewModeOptions = Record<
  PresentationWebPreviewMode,
  { label: string; help: string }
>;

export type PresentationLinkedAssetState = {
  content: string | null;
  error: string;
  stale: boolean;
};

// A screen this short folds the viewer's slots and keys away. Phones turned sideways are
// 320–430px tall.
export const SHORT_VIEWPORT_QUERY = "(max-height: 480px)";
export const IMMERSIVE_VIEWPORT_CLASS_NAME = "h-full min-h-0";

export function isSameOriginHttp(href: string): boolean {
  try {
    const url = new URL(href, window.location.href);
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      url.origin === window.location.origin
    );
  } catch {
    return false;
  }
}

export async function dataUrlToFile(dataUrl: string, filename: string): Promise<File | null> {
  const raw = String(dataUrl || "").trim();
  if (!raw) return null;
  try {
    const response = await fetch(raw);
    const blob = await response.blob();
    return new File([blob], filename, { type: blob.type || "image/jpeg" });
  } catch {
    return null;
  }
}

export function formatPresentationTimestamp(value: string | undefined, locale: string): string {
  const raw = String(value || "").trim();
  if (!raw) return "";
  const parsed = new Date(raw);
  if (Number.isNaN(parsed.getTime())) return "";
  return parsed.toLocaleString(locale, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function getPresentationCardTypeLabel(
  type: string,
  t: (key: string, options?: Record<string, unknown>) => string,
): string {
  switch (String(type || "").trim()) {
    case "markdown":
      return t("presentationTypeMarkdown", { defaultValue: "Markdown" });
    case "table":
      return t("presentationTypeTable", { defaultValue: "Table" });
    case "image":
      return t("presentationTypeImage", { defaultValue: "Image" });
    case "pdf":
      return t("presentationTypePdf", { defaultValue: "PDF" });
    case "web_preview":
      return t("presentationTypeWebPreview", { defaultValue: "Web" });
    default:
      return t("presentationTypeFile", { defaultValue: "File" });
  }
}

// Phone keys are a fixed 44px touch target, like the header's fixed keys, so a larger text
// size does not push the details row onto a second line.
export function getPresentationViewerButtonClasses() {
  const iconButtonClassName = `${buttonVariants({ variant: "ghost", size: "iconRail" })} max-sm:h-[44px] max-sm:w-[44px]`;
  const destructiveIconButtonClassName = `${buttonVariants({ variant: "destructive", size: "iconRail" })} max-sm:h-[44px] max-sm:w-[44px] max-sm:!border-transparent max-sm:!bg-transparent max-sm:!shadow-none`;
  const copiedIconButtonClassName = `${iconButtonClassName} text-[var(--color-accent-success)]`;
  return { iconButtonClassName, destructiveIconButtonClassName, copiedIconButtonClassName };
}
