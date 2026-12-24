import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDownIcon } from "../../components/Icons";
import { Popover, PopoverContent, PopoverTrigger } from "../../components/ui/popover";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { ChetList } from "./ChetList";
import { chetListPopoverClass } from "./chetListPopover";
import { useChetName } from "./chetScope";

/** The panel's title: the open Chet's name, and the list to switch to another or add one. */
export function ChetSwitcher({
  voice,
  onCreate,
}: {
  voice?: CodexVoiceShellState;
  onCreate: () => void;
}) {
  const { t } = useTranslation("modals");
  const name = useChetName();
  const [open, setOpen] = useState(false);
  // A row opens another panel or a dialog, which takes the focus; only a plain close returns it.
  const movedOn = useRef(false);
  if (!voice?.canManageChets) return <span className="block truncate">{name}</span>;
  return (
    <Popover
      open={open}
      onOpenChange={(shown) => {
        movedOn.current = false;
        setOpen(shown);
      }}
    >
      <PopoverTrigger asChild>
        <button
          type="button"
          className="flex min-h-8 min-w-0 max-w-full items-center gap-1 rounded-lg px-1.5 hover:bg-[var(--glass-tab-bg-hover)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] max-sm:min-h-11"
          title={t("chet.switch")}
          data-chet-switcher
        >
          <span className="truncate">{name}</span>
          <ChevronDownIcon
            size={14}
            aria-hidden="true"
            className="flex-none text-[var(--color-text-muted)]"
          />
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        sideOffset={4}
        className={chetListPopoverClass}
        data-lcd-menu
        aria-label={t("chet.switch")}
        onCloseAutoFocus={(event) => {
          if (movedOn.current) event.preventDefault();
        }}
        // Escape and Tab stay in the menu rather than reach the panel around it.
        onEscapeKeyDown={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Tab") event.stopPropagation();
        }}
      >
        <ChetList
          voice={voice}
          onDone={() => {
            movedOn.current = true;
            setOpen(false);
          }}
          onCreate={() => {
            movedOn.current = true;
            setOpen(false);
            onCreate();
          }}
        />
      </PopoverContent>
    </Popover>
  );
}
