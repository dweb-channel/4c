import { useState, type ReactNode } from "react";
import { Check, ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { SidePanelHeader } from "../../components/layout/SidePanelHeader";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { Textarea } from "../../components/ui/textarea";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import {
  fetchChetChangeText,
  type ChetFile,
  type ChetFileChange,
  type ChetFileId,
} from "../../services/api/chetPersonal";
import { useUIStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import { formatFullTime, formatMessageTimestamp } from "../../utils/time";
import { addGoal, parseGoals, setGoalDone, type ChetGoal } from "./chetGoals";
import { useChetName, useChetScope } from "./chetScope";
import type { ChetPersonalState, ChetSaveError } from "./useChetPersonal";

export type ChetPersonalTab = ChetFileId | "changes";

const TABS: readonly ChetPersonalTab[] = ["goals", "soul", "memory", "changes"];
const KNOWN_ERRORS = new Set([
  "chet_file_secret",
  "chet_file_too_long",
  "chet_file_linked",
  "chet_change_not_found",
]);

/** An unsaved text and the revision it started from. */
type Draft = { text: string; base: string };
export type ChetDrafts = Partial<Record<ChetFileId, Draft>>;

/** The text a new Chet starts with, which only asks to be replaced. */
const UNTOUCHED_SOUL =
  /^# .+\n\nDescribe .+ here: what it is for, how it talks, and what it must never do\.\s*$/;

function useErrorText() {
  const { t } = useTranslation("modals");
  return (error: ChetSaveError) =>
    !error
      ? ""
      : error === "chet_file_changed"
        ? t("chet.personal.conflict")
        : KNOWN_ERRORS.has(error)
          ? t(`chet.personal.errors.${error}`)
          : t("chet.personal.saveFailed");
}

/**
 * Chet 右侧边栏面板：展示并编辑 GOALS.md / SOUL.md / MEMORY.md 与变更记录，
 * 与自动化侧边栏（ChetTimersPanel）共享同一套右侧面板框架。
 */
export function ChetPersonalSidePanel({
  id,
  personal,
  tab,
  onTab,
  drafts,
  onDrafts,
  onClose,
}: {
  id: string;
  personal: ChetPersonalState;
  tab: ChetPersonalTab;
  onTab(tab: ChetPersonalTab): void;
  /** Kept by the page, so leaving this panel does not lose typed text. */
  drafts: ChetDrafts;
  onDrafts(update: (current: ChetDrafts) => ChetDrafts): void;
  /** Absent where a mobile tab closes it. */
  onClose?: () => void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const name = useChetName();
  const [editingGoals, setEditingGoals] = useState(false);
  const files = personal.data?.files ?? [];
  const unsaved = (id: ChetPersonalTab) =>
    files.some(({ file, text }) => file === id && (drafts[file]?.text ?? text) !== text);
  const file = files.find((item) => item.file === tab);
  const setDraft = (fileId: ChetFileId, draft: Draft | undefined) =>
    onDrafts((current) => ({ ...current, [fileId]: draft }));
  const panelTitle = t("chet.personal.title", { name });

  return (
    <section
      id={id}
      aria-label={panelTitle}
      className="flex min-h-0 min-w-0 flex-1 flex-col bg-[var(--color-bg-secondary)]"
      data-chet-personal-panel
    >
      {onClose ? (
        <SidePanelHeader title={panelTitle} onClose={onClose} closeLabel={t("common:close")} />
      ) : null}
      <UnderlineTabs
        className="flex-none px-2"
        ariaLabel={panelTitle}
        idBase="chet-personal"
        tabs={TABS.map((tabId) => ({
          id: tabId,
          label: unsaved(tabId) ? (
            <span className="inline-flex items-center gap-1.5" data-chet-unsaved={tabId}>
              {t(`chet.personal.tabs.${tabId}`)}
              <span aria-hidden="true" className="h-1.5 w-1.5 rounded-full bg-amber-500" />
              <span className="sr-only">{t("chet.personal.unsaved")}</span>
            </span>
          ) : (
            t(`chet.personal.tabs.${tabId}`)
          ),
        }))}
        activeId={tab}
        onChange={(next) => onTab(next as ChetPersonalTab)}
      />
      {!personal.data ? (
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 px-4 text-center text-xs text-[var(--color-text-muted)]">
          {personal.failed ? (
            <>
              <span>{t("chet.personal.loadFailed")}</span>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-lcd-key
                onClick={() => void personal.refresh()}
              >
                {t("common:retry")}
              </Button>
            </>
          ) : (
            <span>{t("common:loading")}</span>
          )}
        </div>
      ) : (
        <div
          key={tab}
          role="tabpanel"
          id={`chet-personal-panel-${tab}`}
          aria-labelledby={`chet-personal-tab-${tab}`}
          className="flex min-h-0 flex-1 flex-col"
          data-chet-personal={tab}
        >
          {tab === "changes" ? (
            <Changes personal={personal} />
          ) : !file ? null : tab === "goals" && !editingGoals && !drafts.goals ? (
            <Goals personal={personal} file={file} onEditText={() => setEditingGoals(true)} />
          ) : (
            <FileEditor
              personal={personal}
              file={file}
              draft={drafts[file.file]}
              onDraft={(draft) => setDraft(file.file, draft)}
              onBack={
                tab === "goals"
                  ? () => {
                      setDraft("goals", undefined);
                      setEditingGoals(false);
                    }
                  : undefined
              }
            />
          )}
        </div>
      )}
    </section>
  );
}

const BODY = "min-h-0 flex-1 overflow-y-auto px-3.5 py-3";
const FOOTER =
  "flex min-h-12 flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-3.5 pt-2.5 pb-[calc(0.625rem+env(safe-area-inset-bottom,0px))]";

function Problem({ text, action }: { text: string; action?: ReactNode }) {
  if (!text) return null;
  return (
    <SettingsNotice tone="warning" role="alert" action={action} className="w-full flex-none">
      {text}
    </SettingsNotice>
  );
}

function Goals({
  personal,
  file,
  onEditText,
}: {
  personal: ChetPersonalState;
  file: ChetFile;
  onEditText(): void;
}) {
  const { t } = useTranslation("modals");
  const errorText = useErrorText();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const name = useChetName();
  const [next, setNext] = useState("");
  const [error, setError] = useState<ChetSaveError>("");
  /** The goal being checked off, shown as the user left it until that is saved. */
  const [pending, setPending] = useState<ChetGoal | null>(null);
  const goals = parseGoals(file.text);
  const held = personal.busy || readOnly;

  const toggle = async (goal: ChetGoal) => {
    setPending(goal);
    setError(await personal.editFile("goals", (text) => setGoalDone(text, goal, !goal.done)));
    setPending(null);
  };
  const add = async () => {
    const goal = next.trim();
    if (!goal || held) return;
    const failure = await personal.editFile("goals", (text) => addGoal(text, goal));
    setError(failure);
    if (!failure) setNext("");
  };

  return (
    <>
      <div className={BODY}>
        <Problem text={file.has_secret ? t("chet.personal.hasSecret") : errorText(error)} />
        {goals.length ? null : (
          <p className="mb-3 text-xs leading-5 text-[var(--color-text-tertiary)]">
            {t("chet.personal.goalsHint", { name })}
          </p>
        )}
        <ul className="space-y-1">
          {goals.map((goal) => {
            const done =
              pending?.line === goal.line && pending.text === goal.text ? !goal.done : goal.done;
            return (
              <li key={`${goal.line}:${goal.text}`}>
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={done}
                  aria-label={t(goal.done ? "chet.personal.goalReopen" : "chet.personal.goalDone", {
                    goal: goal.text,
                  })}
                  disabled={held}
                  onClick={() => void toggle(goal)}
                  className="-mx-2 flex w-[calc(100%+1rem)] items-start gap-3 rounded-lg px-2 py-2 text-left hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] pointer-coarse:min-h-11"
                  data-chet-goal={done ? "done" : "open"}
                >
                  <span
                    aria-hidden="true"
                    className={classNames(
                      "mt-1 flex h-4 w-4 flex-none items-center justify-center rounded border transition-colors",
                      done
                        ? "border-[var(--color-text-muted)] bg-[var(--color-text-muted)] text-[var(--color-bg-primary)]"
                        : "border-[var(--color-text-secondary)]",
                    )}
                  >
                    {done ? <Check size={11} strokeWidth={3} /> : null}
                  </span>
                  <span className="min-w-0 flex-1 break-words">
                    <span
                      className={classNames(
                        "block text-sm leading-6 transition-colors",
                        done
                          ? "text-[var(--color-text-muted)] line-through"
                          : "text-[var(--color-text-primary)]",
                      )}
                    >
                      {goal.text}
                    </span>
                    {done
                      ? null
                      : goal.notes.map((note, index) => (
                          <span
                            key={`${index}:${note}`}
                            className="block text-xs leading-5 text-[var(--color-text-secondary)]"
                          >
                            {note}
                          </span>
                        ))}
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
        {readOnly ? null : (
          <form
            className={classNames("flex gap-2", goals.length > 0 && "mt-3")}
            onSubmit={(event) => {
              event.preventDefault();
              void add();
            }}
          >
            <Input
              value={next}
              maxLength={200}
              onChange={(event) => setNext(event.target.value)}
              placeholder={t("chet.personal.addGoal")}
              aria-label={t("chet.personal.addGoal")}
              className="min-w-0 flex-1"
            />
            <Button type="submit" variant="secondary" disabled={!next.trim() || held}>
              {t("chet.personal.add")}
            </Button>
          </form>
        )}
      </div>
      {readOnly ? null : (
        <div className={FOOTER}>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            data-lcd-key
            className="ml-auto"
            onClick={onEditText}
          >
            {t("chet.personal.editText")}
          </Button>
        </div>
      )}
    </>
  );
}

function FileEditor({
  personal,
  file,
  draft,
  onDraft,
  onBack,
}: {
  personal: ChetPersonalState;
  file: ChetFile;
  draft: Draft | undefined;
  onDraft(draft: Draft | undefined): void;
  onBack?: () => void;
}) {
  const { t } = useTranslation("modals");
  const errorText = useErrorText();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [error, setError] = useState<ChetSaveError>("");
  const [saving, setSaving] = useState(false);
  const name = useChetName();
  const untouched = file.file === "soul" && UNTOUCHED_SOUL.test(file.text);
  const text = draft?.text ?? (untouched ? "" : file.text);
  const changed = draft !== undefined && draft.text !== file.text;
  // Chet can write here while the user types; the typed text stays until they choose.
  const outdated = changed && draft.base !== file.revision;
  const save = async () => {
    if (!draft || saving) return;
    setSaving(true);
    const failure = await personal.saveFile(file.file, draft.text, draft.base);
    setSaving(false);
    if (!failure) onDraft(undefined);
    else if (failure === "chet_file_changed") void personal.refresh();
    setError(failure === "chet_file_changed" ? "" : failure);
  };
  return (
    <>
      <div className="flex min-h-0 flex-1 flex-col gap-3 px-3.5 py-3">
        {outdated ? (
          <Problem
            text={t("chet.personal.conflict")}
            action={
              <Button type="button" variant="outline" size="sm" onClick={() => onDraft(undefined)}>
                {t("chet.personal.loadLatest")}
              </Button>
            }
          />
        ) : (
          <Problem
            text={errorText(error) || (file.has_secret ? t("chet.personal.hasSecret") : "")}
          />
        )}
        <Textarea
          value={text}
          readOnly={readOnly}
          spellCheck={false}
          placeholder={file.file === "soul" ? t("chet.personal.soulHint", { name }) : undefined}
          aria-label={t(`chet.personal.tabs.${file.file}`)}
          onChange={(event) => {
            setError("");
            onDraft({ text: event.target.value, base: draft?.base ?? file.revision });
          }}
          className="min-h-0 flex-1 resize-none leading-6 max-sm:text-base"
          data-chet-file={file.file}
        />
      </div>
      <div className={`${FOOTER} justify-end`}>
        {onBack ? (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            data-lcd-key
            className="mr-auto"
            onClick={() => {
              if (!changed || window.confirm(t("chet.personal.discard"))) onBack();
            }}
          >
            {t("chet.personal.showList")}
          </Button>
        ) : null}
        {readOnly ? null : (
          <Button
            type="button"
            disabled={!changed || outdated || saving}
            onClick={() => void save()}
          >
            {t(saving ? "chet.personal.saving" : "chet.personal.save")}
          </Button>
        )}
      </div>
    </>
  );
}

function Changes({ personal }: { personal: ChetPersonalState }) {
  const { t } = useTranslation("modals");
  const [openId, setOpenId] = useState<string | null>(null);
  const changes = personal.data?.changes ?? [];
  if (!changes.length) {
    return (
      <p className="py-16 text-center text-sm text-[var(--color-text-muted)]">
        {t("chet.personal.noChanges")}
      </p>
    );
  }
  return (
    <ul className={`${BODY} divide-y divide-[var(--glass-border-subtle)] !py-1`}>
      {changes.map((change) => (
        <ChangeRow
          key={change.id}
          personal={personal}
          change={change}
          open={openId === change.id}
          onToggle={() => setOpenId((current) => (current === change.id ? null : change.id))}
          onRestored={() => setOpenId(null)}
        />
      ))}
    </ul>
  );
}

/** A changed line without its list marks; a goal checked off keeps a tick. */
function excerptText(line: string) {
  return line.replace(/^[-*] (?:\[([ xX])\] ?)?/, (_, mark?: string) =>
    /x/i.test(mark ?? "") ? "✓ " : "",
  );
}

function ChangeRow({
  personal,
  change,
  open,
  onToggle,
  onRestored,
}: {
  personal: ChetPersonalState;
  change: ChetFileChange;
  open: boolean;
  onToggle(): void;
  onRestored(): void;
}) {
  const { t } = useTranslation("modals");
  const name = useChetName();
  const chet = useChetScope()?.id;
  const errorText = useErrorText();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<ChetSaveError>("");
  const refused = change.origin === "refused";
  const withheld = change.withheld;
  const summaryText = withheld
    ? t(`chet.personal.withheld.${withheld}`)
    : excerptText(change.excerpt) || t("chet.personal.empty");
  const toggle = async () => {
    onToggle();
    if (withheld || open || text !== null) return;
    const response = await fetchChetChangeText(change.id, chet);
    if (response.ok) setText(response.result.text);
    setError(response.ok ? "" : response.error.code);
  };
  const restore = async () => {
    const failure = await personal.restore(change.id);
    setError(failure);
    if (!failure) onRestored();
  };
  return (
    <li data-chet-change={change.origin} data-chet-change-withheld={withheld || undefined}>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => void toggle()}
        className="flex w-full items-center gap-3 rounded-md py-3 text-left focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
      >
        <span className="min-w-0 flex-1">
          <span
            className={classNames(
              "block truncate text-sm",
              withheld ? "text-[var(--color-text-secondary)]" : "text-[var(--color-text-primary)]",
            )}
          >
            {summaryText}
          </span>
          <span className="mt-0.5 flex min-w-0 items-center gap-x-2 text-xs text-[var(--color-text-muted)]">
            <span
              className={classNames("truncate", refused && "text-amber-700 dark:text-amber-300")}
            >
              {t(`chet.personal.tabs.${change.file}`)} ·{" "}
              {t(`chet.personal.origin.${change.origin}`, { name })}
            </span>
            <time
              dateTime={change.at}
              title={formatFullTime(change.at)}
              className="flex-none tabular-nums"
            >
              {formatMessageTimestamp(change.at)}
            </time>
          </span>
        </span>
        <ChevronDown
          size={14}
          aria-hidden="true"
          className={classNames(
            "flex-none text-[var(--color-text-muted)] transition-transform duration-[160ms] motion-reduce:transition-none",
            open && "rotate-180",
          )}
        />
      </button>
      <SmoothDisclosure open={open}>
        <div className="space-y-3 pb-4">
          {refused ? (
            <p className="text-xs text-[var(--color-text-secondary)]">
              {t("chet.personal.refusedNote")}
            </p>
          ) : null}
          {withheld ? null : (
            <>
              <Problem text={errorText(error)} />
              {text === null ? null : (
                <div
                  role="region"
                  aria-label={t("chet.personal.restoreText")}
                  tabIndex={0}
                  className="max-h-52 overflow-y-auto rounded-md bg-[var(--glass-tab-bg)] px-3 py-2 text-xs leading-5 break-words whitespace-pre-wrap text-[var(--color-text-secondary)]"
                >
                  {text.trim() || t("chet.personal.empty")}
                </div>
              )}
              {readOnly ? null : (
                <Button
                  type="button"
                  variant="secondary"
                  size="sm"
                  disabled={text === null || personal.busy}
                  onClick={() => void restore()}
                >
                  {t(refused ? "chet.personal.accept" : "chet.personal.restore")}
                </Button>
              )}
            </>
          )}
        </div>
      </SmoothDisclosure>
    </li>
  );
}
