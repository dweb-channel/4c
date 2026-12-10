import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { TerminalIcon } from "../../components/Icons";
import { getCodexVoiceTerminalWebSocketUrl } from "../../services/api";
import { NativeSessionTerminal } from "../voice/NativeSessionTerminal";

type Props = { generation: string; isVisible: boolean; workspace?: string };

/**
 * Embedded one-shot Claude terminal shown inside the Chet panel when Chet's workspace
 * needs the user to accept Claude's trust or bypass prompt directly.
 */
export function ChetConfirmationTerminal({ generation, isVisible, workspace }: Props) {
  const { t } = useTranslation("modals");
  const buildWebSocketUrl = useCallback(
    (query: string) => getCodexVoiceTerminalWebSocketUrl(generation, query),
    [generation],
  );

  return (
    <div
      data-chet-confirmation-terminal={generation}
      className="flex-none border-b border-[var(--glass-border-subtle)] px-4 py-2.5 sm:px-6"
    >
      <div className="overflow-hidden rounded-lg border border-amber-500/35 bg-[var(--color-bg-secondary)]/50">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--glass-border-subtle)] px-3 py-2">
          <div className="flex min-w-0 items-center gap-2">
            <TerminalIcon
              size={14}
              aria-hidden="true"
              className="flex-none text-amber-600 dark:text-amber-300"
            />
            <span className="truncate text-xs font-semibold text-[var(--color-text-primary)]">
              {t("chet.confirmationTerminalTitle", {
                defaultValue: "Confirm Claude workspace trust",
              })}
            </span>
          </div>
          {workspace ? (
            <span
              title={workspace}
              className="max-w-full truncate font-mono text-[11px] text-[var(--color-text-muted)]"
            >
              {workspace}
            </span>
          ) : null}
        </div>
        <div className="h-64 sm:h-72">
          <NativeSessionTerminal
            generation={generation}
            scopeId="chet-confirmation"
            isVisible={isVisible}
            runtime="claude"
            buildWebSocketUrl={buildWebSocketUrl}
            disconnectedTitle={t("chet.confirmationTerminalClosed", { defaultValue: "Closed" })}
            lifecycleHint={t("chet.confirmationTerminalHint", {
              defaultValue:
                "Accept Claude's prompt in this terminal; Chet will retry automatically once accepted.",
            })}
            rejectedHint={t("chet.confirmationTerminalClosedHint", {
              defaultValue:
                "This confirmation terminal has closed. If you accepted the prompt, the next message will start Chet.",
            })}
            reconnectHint={t("chet.confirmationTerminalClosedHint", {
              defaultValue:
                "This confirmation terminal has closed. If you accepted the prompt, the next message will start Chet.",
            })}
          />
        </div>
      </div>
    </div>
  );
}
