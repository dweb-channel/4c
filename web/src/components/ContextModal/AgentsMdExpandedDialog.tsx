import { createPortal } from "react-dom";
import type { AgentsMdInfo } from "../../types";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useScrimEntry } from "../ui/useScrimEntry";
import { settingsDialogBodyClass, settingsDialogPanelClass } from "../modals/settings/types";
import { AgentsMdPanel } from "./coordination/AgentsMdPanel";
import type { ContextModalUi } from "./ui";
import type { ContextModalTranslate } from "./contextModalHelpers";

interface AgentsMdExpandedDialogProps {
  open: boolean;
  isDark: boolean;
  tr: ContextModalTranslate;
  ui: ContextModalUi;
  agentsMdBusy: boolean;
  agentsMdError: string;
  agentsMdNoScope: boolean;
  notifyError: string;
  agentsMdNotice: string;
  agentsMdPathLabel: string;
  editingAgentsMd: boolean;
  agentsMd: AgentsMdInfo | null;
  agentsMdText: string;
  notifyAgents: boolean;
  onClose: () => void;
  onCancelEdit: () => void;
  onEditAgentsMd: () => void;
  onAgentsMdTextChange: (value: string) => void;
  onNotifyAgentsChange: (value: boolean) => void;
  onSaveAgentsMd: () => void;
}

export function AgentsMdExpandedDialog({
  open,
  isDark,
  tr,
  ui,
  agentsMdBusy,
  agentsMdError,
  agentsMdNoScope,
  notifyError,
  agentsMdNotice,
  agentsMdPathLabel,
  editingAgentsMd,
  agentsMd,
  agentsMdText,
  notifyAgents,
  onClose,
  onCancelEdit,
  onEditAgentsMd,
  onAgentsMdTextChange,
  onNotifyAgentsChange,
  onSaveAgentsMd,
}: AgentsMdExpandedDialogProps) {
  const { modalRef } = useModalA11y(open, onClose);
  const scrimRef = useScrimEntry<HTMLDivElement>(open);

  if (!open || typeof document === "undefined") return null;

  return createPortal(
    <div
      className="fixed inset-0 z-[70]"
      role="dialog"
      aria-modal="true"
      aria-label={tr("context.agentsMd", "AGENTS.md")}
    >
      {/* The draft lives in this modal, so collapsing from the dark area keeps it. */}
      <div
        ref={scrimRef}
        className="absolute inset-0 glass-overlay"
        onPointerDown={onClose}
        aria-hidden="true"
      />
      <div ref={modalRef} className={settingsDialogPanelClass("xl")}>
        <div className="flex shrink-0 justify-end border-b border-[var(--glass-border-subtle)] px-3 py-2 sm:px-4 sm:py-3">
          <button type="button" className={ui.buttonSecondaryClass} onClick={onClose}>
            {tr("common:close", "Close")}
          </button>
        </div>
        <div className={settingsDialogBodyClass}>
          <AgentsMdPanel
            expanded
            isDark={isDark}
            tr={tr}
            ui={ui}
            agentsMdBusy={agentsMdBusy}
            agentsMdError={agentsMdError}
            agentsMdNoScope={agentsMdNoScope}
            notifyError={notifyError}
            agentsMdNotice={agentsMdNotice}
            agentsMdPathLabel={agentsMdPathLabel}
            editingAgentsMd={editingAgentsMd}
            agentsMd={agentsMd}
            agentsMdText={agentsMdText}
            notifyAgents={notifyAgents}
            onExpand={() => {}}
            onCancelEdit={onCancelEdit}
            onEditAgentsMd={onEditAgentsMd}
            onAgentsMdTextChange={onAgentsMdTextChange}
            onNotifyAgentsChange={onNotifyAgentsChange}
            onSaveAgentsMd={onSaveAgentsMd}
          />
        </div>
      </div>
    </div>,
    document.body,
  );
}
