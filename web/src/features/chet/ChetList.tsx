import { useTranslation } from "react-i18next";
import { AlertIcon, CheckIcon, PlusIcon } from "../../components/Icons";
import { useChetsStore, type ChetSummary } from "../../stores/useChetsStore";
import type { CodexVoiceShellState } from "../codexVoice/useCodexVoiceShell";
import { ChetHead } from "./ChetHead";
import { chetDim, chetDimTipKey } from "./chetLifecycle";
import { useChetAttention } from "./useChetAttention";

const NOTHING: ChetSummary = { working: false, attention: false, unread: false, dim: null };
const rowClass =
  "flex min-h-11 w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]";

/** Every Chet with its own state, and the way to add one. */
export function ChetList({
  voice,
  onDone,
  onCreate,
}: {
  voice: CodexVoiceShellState;
  /** A Chet was chosen; the menu around the list closes. */
  onDone: () => void;
  onCreate: () => void;
}) {
  const { t } = useTranslation("modals");
  const summaries = useChetsStore((state) => state.summaries);
  const firstAttention = useChetAttention(
    voice.controller,
    Boolean(voice.chet.status?.start_problem || voice.chet.status?.restart_required),
  );
  const first: ChetSummary = {
    working: voice.chet.working || voice.controller.analystWorking,
    attention: firstAttention,
    unread: voice.chet.unread,
    dim: chetDim(voice.chet.lifecycle),
  };
  const open = (id: string | null) => {
    onDone();
    voice.openChet(id);
  };
  return (
    <>
      <ChetRow
        name="Chet"
        summary={first}
        current={voice.chetPanelOpen && !voice.openFurtherId}
        onOpen={() => open(null)}
      />
      {voice.furtherChets.map((chet) => (
        <ChetRow
          key={chet.id}
          name={chet.name}
          summary={summaries[chet.id] ?? NOTHING}
          current={voice.openFurtherId === chet.id}
          onOpen={() => open(chet.id)}
        />
      ))}
      <hr className="my-1 border-t border-[var(--glass-border-subtle)]" />
      <button type="button" className={rowClass} data-chet-create onClick={onCreate}>
        <span className="flex w-8 flex-none justify-center text-[var(--color-text-secondary)]">
          <PlusIcon size={16} />
        </span>
        <span className="text-sm">{t("chet.create.menu")}</span>
      </button>
    </>
  );
}

function ChetRow({
  name,
  summary,
  current,
  onOpen,
}: {
  name: string;
  summary: ChetSummary;
  current: boolean;
  onOpen: () => void;
}) {
  const { t } = useTranslation(["modals", "layout", "actors"]);
  const state = summary.attention
    ? t("layout:codexVoiceAttention")
    : summary.working
      ? t("modals:chet.state.working")
      : summary.dim
        ? t(chetDimTipKey(summary.dim))
        : "";
  return (
    <button
      type="button"
      className={rowClass}
      aria-current={current ? "true" : undefined}
      onClick={onOpen}
      data-chet-row={name}
    >
      <span className="relative flex h-8 w-8 flex-none items-center justify-center">
        {summary.attention ? (
          <AlertIcon size={17} />
        ) : (
          <ChetHead
            size={32}
            working={summary.working}
            className={summary.dim ? "opacity-[0.45] grayscale" : undefined}
          />
        )}
        {summary.unread ? (
          <span
            data-status-dot="neutral"
            className="absolute left-0 top-0 h-2 w-2 rounded-full bg-[var(--color-accent-primary)]"
          >
            <span className="sr-only">{t("modals:chet.unread")}</span>
          </span>
        ) : null}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm font-medium">{name}</span>
        {state ? (
          <span className="block truncate text-xs text-[var(--color-text-muted)]">{state}</span>
        ) : null}
      </span>
      <span className="flex w-4 flex-none justify-center">
        {current ? <CheckIcon size={15} aria-hidden="true" /> : null}
      </span>
    </button>
  );
}
