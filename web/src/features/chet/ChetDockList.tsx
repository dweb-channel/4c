import { useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Popover, PopoverAnchor, PopoverContent } from "../../components/ui/popover";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { ChetCreateDialog } from "./ChetCreateDialog";
import { ChetList } from "./ChetList";
import { chetListPopoverClass } from "./chetListPopover";

/** The list of Chets that opens above the sidebar's Chet entry. */
export function ChetDockList({
  voice,
  isDark,
  children,
}: {
  voice: CodexVoiceShellState;
  isDark: boolean;
  children: (toggle: () => void, open: boolean) => ReactNode;
}) {
  const { t } = useTranslation("modals");
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const entryRef = useRef<HTMLDivElement>(null);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <div ref={entryRef} className="flex min-w-0">
          {children(() => setOpen((shown) => !shown), open)}
        </div>
      </PopoverAnchor>
      <PopoverContent
        side="top"
        align="start"
        sideOffset={6}
        collisionPadding={8}
        className={chetListPopoverClass}
        data-lcd-menu
        aria-label={t("chet.switch")}
        // The entry closes the list itself; closing it here too would open it again.
        onInteractOutside={(event) => {
          if (entryRef.current?.contains(event.target as Node)) event.preventDefault();
        }}
        onCloseAutoFocus={(event) => {
          // There is no trigger to return to, only the entry; a panel that opened keeps its focus.
          event.preventDefault();
          if (document.activeElement === document.body)
            entryRef.current?.querySelector("button")?.focus();
        }}
      >
        <ChetList
          voice={voice}
          onDone={() => setOpen(false)}
          onCreate={() => {
            setOpen(false);
            setCreating(true);
          }}
        />
      </PopoverContent>
      {creating ? (
        <ChetCreateDialog
          isDark={isDark}
          defaultRuntime={voice.controller.readiness?.analyst_runtime}
          onClose={() => setCreating(false)}
          onCreated={(id) => {
            setCreating(false);
            voice.openChet(id);
          }}
        />
      ) : null}
    </Popover>
  );
}
