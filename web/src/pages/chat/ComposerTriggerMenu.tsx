import {
  createTriggerMenuController,
  TriggerMenu,
  type TriggerDefinition,
} from "@ui-sdk/react/trigger-menu";
import { useEffect, useMemo, type ReactNode, type RefObject } from "react";
import type { SlashCommandItem } from "../../utils/slashCommands";
import type { ComposerMentionKind, ComposerMentionSuggestion } from "./chatMentionSuggestions";
import { composerSuggestionKey } from "./composerSuggestionKey";
import { findComposerMentionAtCaret } from "./composerMentionInput";

export function ComposerTriggerMenu({
  mentions,
  commands = [],
  open,
  loading,
  fieldRef,
  text,
  atKind = "agent",
  onDismiss,
  onMention,
  onCommand,
  children,
}: {
  mentions: ComposerMentionSuggestion[];
  commands?: SlashCommandItem[];
  open: boolean;
  loading: boolean;
  fieldRef: RefObject<HTMLTextAreaElement | null>;
  text: string;
  atKind?: ComposerMentionKind;
  onDismiss: () => void;
  onMention: (item: ComposerMentionSuggestion) => void;
  onCommand?: (item: SlashCommandItem) => void;
  children: ReactNode;
}) {
  const controller = useMemo(createTriggerMenuController, []);
  const onlyAtGroup = atKind === "group";
  useEffect(() => {
    // Rapid edits can replace the list before the editor reconciles its match.
    // Recheck after selection and item registration.
    if (!open) return;
    const frame = requestAnimationFrame(() => {
      const field = fieldRef.current;
      if (
        controller.getMatch() ||
        !field ||
        field !== field.ownerDocument.activeElement ||
        field.value !== text ||
        field.selectionStart !== field.selectionEnd
      )
        return;
      const caret = field.selectionStart;
      const mention = findComposerMentionAtCaret(
        text,
        caret,
        caret,
        onlyAtGroup ? { triggers: ["@"], atKind: "group" } : undefined,
      );
      const trigger = mention
        ? text[mention.start]
        : !onlyAtGroup && /^\/\S*$/.test(text.slice(0, caret))
          ? "/"
          : "";
      if (trigger) void controller.open({ trigger });
    });
    return () => cancelAnimationFrame(frame);
  }, [controller, fieldRef, onlyAtGroup, open, text]);
  const triggers = useMemo<TriggerDefinition[]>(() => {
    const data = (item: ComposerMentionSuggestion | SlashCommandItem) => ({
      value: composerSuggestionKey(item),
      label: "command" in item ? item.command : item.label,
    });
    // CCCC resolves destinations and catalogues; the popup navigates the resulting choices.
    const rules = { filter: false, pattern: /\S/u, maxLength: Number.MAX_SAFE_INTEGER } as const;
    if (onlyAtGroup) {
      // Chet renders filtered composed <TriggerMenuItem>s directly; omitting static `items`
      // lets ui-sdk re-settle highlight onto the live filtered items after each keystroke.
      return [{ char: "@", boundary: "anywhere", ...rules }];
    }
    const contacts = mentions.filter((item) => item.kind === "agent");
    const groups = mentions.filter((item) => item.kind !== "agent");
    return [
      { char: "@", boundary: "anywhere", items: contacts.map(data), ...rules },
      { char: "#", boundary: "anywhere", items: groups.map(data), ...rules },
      { char: "/", boundary: "start", items: commands.map(data), ...rules },
    ];
  }, [mentions, commands, onlyAtGroup]);
  return (
    <TriggerMenu
      controller={controller}
      container={fieldRef.current?.parentElement}
      triggers={triggers}
      open={open}
      status={loading ? "loading" : undefined}
      onSelect={(key, details) => {
        details.preventDefault();
        if (details.trigger === "/") {
          const command = commands.find((item) => composerSuggestionKey(item) === key);
          if (command) onCommand?.(command);
        } else {
          const mention = mentions.find((item) => composerSuggestionKey(item) === key);
          if (mention) onMention(mention);
        }
      }}
      onOpenChange={(next, details) => {
        if (
          !next &&
          ["escape-key", "outside-press", "focus-out", "window-blur"].includes(details.reason)
        )
          onDismiss();
      }}
    >
      {children}
    </TriggerMenu>
  );
}
