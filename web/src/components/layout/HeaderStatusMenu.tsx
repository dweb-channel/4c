import { ChevronDownIcon } from "../Icons";
import { classNames } from "../../utils/classNames";
import type { GroupStatus } from "../../utils/groupStatus";
import { GroupStatusIndicator } from "./GroupStatusIndicator";
import { useGroupMenu, type GroupMenuActionItem } from "./useGroupMenu";

export interface HeaderStatusMenuProps {
  /** Stable identifier exposed as data-group-run-control on the trigger button. */
  controlId: string;
  status: GroupStatus;
  connectionStatus?: "connected" | "connecting" | "disconnected";
  /** Accessible name for the dropdown menu. */
  menuLabel: string;
  /** Accessible name and tooltip for the trigger button; defaults to menuLabel. */
  triggerLabel?: string;
  /** Overrides the badge's visible status text (e.g. while launching/stopping/restarting). */
  labelOverride?: string;
  /** Disables the trigger and shows transition feedback while a request is in flight. */
  busy?: boolean;
  actions: GroupMenuActionItem[];
}

/**
 * Shared header status pill + run-control dropdown used by both Groups (AppHeader)
 * and Chets (ChetWorkspace) so both surfaces present identical status and menu interactions.
 */
export function HeaderStatusMenu({
  controlId,
  status,
  connectionStatus,
  menuLabel,
  triggerLabel,
  labelOverride,
  busy = false,
  actions,
}: HeaderStatusMenuProps) {
  const menu = useGroupMenu(menuLabel, busy ? [] : actions);
  const label = triggerLabel ?? menuLabel;
  const interactive = actions.length > 0;

  return (
    <>
      <span className="ml-1 inline-flex shrink-0 md:ml-0">
        {interactive ? (
          <button
            type="button"
            data-group-run-controls
            data-group-run-control={controlId}
            aria-label={label}
            title={label}
            disabled={busy}
            aria-busy={busy || undefined}
            className={classNames(
              "relative inline-flex min-h-8 min-w-8 items-center justify-center rounded-full pointer-coarse:min-h-[44px] pointer-coarse:min-w-[44px] md:pointer-coarse:min-h-10 md:pointer-coarse:min-w-10 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--color-text-secondary)]",
              busy && "cursor-progress opacity-75",
            )}
            aria-haspopup="menu"
            aria-expanded={menu.open}
            onClick={(event) => {
              if (!busy) menu.toggle(event.currentTarget);
            }}
            onKeyDown={(event) => {
              if (busy) return;
              if (!menu.open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
                event.preventDefault();
                menu.toggle(event.currentTarget);
              } else menu.onKeyDown(event);
            }}
          >
            {/* The state symbol shows alone in LCD mode; preview theme reveals the word beside the dot. */}
            <GroupStatusIndicator
              status={status}
              connectionStatus={connectionStatus}
              labelOverride={labelOverride}
              busy={busy}
              variant="badge"
              className={classNames(
                "min-h-8 min-w-8 justify-center pointer-coarse:min-h-[44px] pointer-coarse:min-w-[44px] md:pointer-coarse:min-h-10 md:pointer-coarse:min-w-10 [&>span:last-child]:hidden pr-6 transition-colors",
                busy ? "cursor-progress" : "cursor-pointer hover:text-[var(--color-text-primary)]",
              )}
            />
            <ChevronDownIcon
              size={13}
              aria-hidden="true"
              className="pointer-events-none absolute right-2 text-[var(--color-text-tertiary)]"
            />
          </button>
        ) : (
          <GroupStatusIndicator
            status={status}
            connectionStatus={connectionStatus}
            labelOverride={labelOverride}
            busy={busy}
            variant="badge"
          />
        )}
      </span>
      {menu.menu}
    </>
  );
}
