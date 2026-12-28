import { useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { LedgerEvent } from "../../types";
import { CopyIcon, ForwardIcon, MoreHorizontalIcon, MoreIcon, ReplyIcon } from "../Icons";
import { Button } from "../ui/button";
import { classNames } from "../../utils/classNames";
import { Popover, PopoverContent, PopoverTrigger } from "../ui/popover";

export interface MessageActionsProps {
  readOnly?: boolean;
  copyableMessageText: string;
  onCopyMessageText: () => void;
  onCopyLink?: (id: string) => void;
  /** A filtered view's way into the whole conversation; first on the bar. */
  onShowInConversation?: (id: string) => void;
  onRelay?: (event: LedgerEvent) => void;
  /** Absent where Reply is not offered, as in a view without this Group's composer. */
  onReply?: () => void;
  canReply: boolean;
  eventId?: string;
  event: LedgerEvent;
  /** Whether the message is pinned, with the way to change it; absent where pins are not offered. */
  pinned?: boolean;
  onTogglePin?: () => void;
  /** Opens the recipient list where the message's footer offers no way to it. */
  onShowRecipients?: () => void;
  /** The footer shows the bar on hover or focus, and a single menu on touch or narrow screens. */
  part: "bar" | "menu";
}

type MessageAction = { key: string; label: string; run: () => void };
type MenuSection = { key: string; actions: MessageAction[] };

// Touch and narrow columns put the inline actions at the top of the overflow menu.
export function MessageActions(props: MessageActionsProps) {
  const { t } = useTranslation("chat");
  if (props.readOnly) return null;
  const primary: MessageAction[] = [];
  const show: MessageAction | null =
    props.eventId && props.onShowInConversation
      ? {
          key: "show",
          label: t("showInConversation"),
          run: () => props.onShowInConversation?.(props.eventId!),
        }
      : null;
  if (props.canReply && props.onReply)
    primary.push({ key: "reply", label: t("reply"), run: props.onReply });
  if (props.eventId && props.onRelay)
    primary.push({ key: "relay", label: t("relay"), run: () => props.onRelay?.(props.event) });
  if (props.copyableMessageText)
    primary.push({ key: "copy", label: t("copyText"), run: props.onCopyMessageText });
  const overflow: MessageAction[] = [];
  if (props.onShowRecipients)
    overflow.push({
      key: "recipients",
      label: t("showRecipientStatus"),
      run: props.onShowRecipients,
    });
  if (props.eventId && props.onTogglePin)
    overflow.push({
      key: "pin",
      label: t(props.pinned ? "pins.unpin" : "pins.pin"),
      run: props.onTogglePin,
    });
  if (props.eventId && props.onCopyLink)
    overflow.push({
      key: "link",
      label: t("copyLink"),
      run: () => props.onCopyLink?.(props.eventId!),
    });
  const more = { key: "more", actions: overflow };
  const align = props.event.by === "user" ? "end" : "start";
  if (props.part === "menu") {
    const touchMenu = [{ key: "main", actions: primary }, more].filter(
      (section) => section.actions.length > 0,
    );
    if (!touchMenu.length) return null;
    return (
      <div className="message-actions-menu">
        <MessageActionMenu sections={touchMenu} align={align} label={t("messageActions")}>
          <Button
            variant="ghost"
            size="sm"
            className="rounded-lg px-2 text-xs"
            aria-label={t("messageActions")}
            title={t("messageActions")}
          >
            <MoreIcon size={14} aria-hidden="true" />
          </Button>
        </MessageActionMenu>
      </div>
    );
  }
  const bar = show ? [show, ...primary] : primary;
  if (!bar.length && !overflow.length) return null;
  return (
    <div
      className={`message-actions-inline flex-wrap items-center gap-0.5 ${align === "end" ? "justify-end" : "justify-start"}`}
      data-message-actions-inline
    >
      {bar.map((action) => (
        <Button
          key={action.key}
          variant="ghost"
          size="sm"
          className="min-h-7 rounded-lg px-2 py-1 text-xs duration-150"
          data-show-in-chat={action === show || undefined}
          data-message-action-key={action.key}
          aria-label={action.key === "copy" ? action.label : undefined}
          title={
            action.key === "copy" || action.key === "reply" || action.key === "relay"
              ? action.label
              : undefined
          }
          onClick={action.run}
        >
          {action.key === "copy" ? (
            <CopyIcon size={14} aria-hidden="true" />
          ) : (
            <>
              {action.key === "reply" ? (
                <ReplyIcon data-action-preview-icon="" size={14} aria-hidden="true" />
              ) : action.key === "relay" ? (
                <ForwardIcon data-action-preview-icon="" size={14} aria-hidden="true" />
              ) : null}
              <span data-action-label={action.key}>{action.label}</span>
            </>
          )}
        </Button>
      ))}
      {overflow.length ? (
        <MessageActionMenu sections={[more]} align={align} label={t("messageActions")}>
          <Button
            variant="ghost"
            size="sm"
            className="min-h-7 rounded-lg px-2 py-1 text-xs duration-150"
            aria-label={t("messageActions")}
            title={t("messageActions")}
          >
            <MoreHorizontalIcon size={14} aria-hidden="true" />
          </Button>
        </MessageActionMenu>
      ) : null}
    </div>
  );
}

function MessageActionMenu({
  sections,
  align,
  label,
  children,
}: {
  sections: MenuSection[];
  align: "start" | "end";
  label: string;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const replySelected = useRef(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent
        align={align}
        side="top"
        collisionPadding={12}
        data-lcd-menu
        className="min-w-36 max-w-[min(20rem,var(--radix-popover-content-available-width))] p-1"
        onCloseAutoFocus={(event) => {
          // Reply moves focus to the composer; keep it there.
          if (replySelected.current) {
            event.preventDefault();
            replySelected.current = false;
          }
        }}
      >
        {sections.map((section, index) => (
          <div
            key={section.key}
            className={classNames(
              "flex flex-col",
              index > 0 && "mt-1 border-t border-[var(--glass-border-subtle)] pt-1",
            )}
            role="group"
            aria-label={label}
          >
            {section.actions.map((action) => (
              <Button
                key={action.key}
                variant="ghost"
                size="sm"
                className="justify-start rounded-lg px-3"
                onClick={() => {
                  replySelected.current = action.key === "reply";
                  setOpen(false);
                  action.run();
                }}
              >
                <span className="min-w-0 truncate">{action.label}</span>
              </Button>
            ))}
          </div>
        ))}
      </PopoverContent>
    </Popover>
  );
}
