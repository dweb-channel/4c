import { useState, type ReactNode } from "react";
import { Check, ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { SettingsNotice } from "../../components/modals/settings/SettingsKit";
import { BodyPortal } from "../../components/ui/BodyPortal";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { SelectMenu } from "../../components/ui/select-menu";
import { SmoothDisclosure } from "../../components/ui/SmoothDisclosure";
import { Textarea } from "../../components/ui/textarea";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import { useModalA11y } from "../../hooks/useModalA11y";
import {
  fetchChetChangeText,
  type ChetFile,
  type ChetFileChange,
  type ChetFileId,
} from "../../services/api/chetPersonal";
import { useUIStore } from "../../stores";
import { classNames } from "../../utils/classNames";
import { formatFullTime, formatMessageTimestamp } from "../../utils/time";
import type { ChetPersonalTab } from "./ChetFocusBar";
import { addGoal, parseGoals, setGoalDone, type ChetGoal } from "./chetGoals";
import { useChetName, useChetScope } from "./chetScope";
import type { ChetPersonalState, ChetSaveError } from "./useChetPersonal";

const TABS: readonly ChetPersonalTab[] = ["goals", "soul", "memory", "changes"];
const INTERVALS = [15, 30, 60, 120, 240];
const REMINDERS = [0, 1, 2, 3, 5];
const KNOWN_ERRORS = new Set([
  "chet_file_secret",
  "chet_file_too_long",
  "chet_file_linked",
  "chet_change_not_found",
]);

/** An unsaved text and the revision it started from. */
type Draft = { text: string; base: string };
type Drafts = Partial<Record<ChetFileId, Draft>>;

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

/** Chet's goals, style and memory, and how they changed. */
export function ChetPersonalDialog({
  personal,
  tab,
  isDark,
  onTab,
  onClose,
}: {
  personal: ChetPersonalState;
  /** Null while closed. */
  tab: ChetPersonalTab | null;
  isDark: boolean;
  onTab(tab: ChetPersonalTab): void;
  onClose(): void;
}) {
  if (!tab || !personal.data) return null;
  return (
    <ChetPersonalPanel
      personal={personal}
      tab={tab}
      isDark={isDark}
      onTab={onTab}
      onClose={onClose}
    />
  );
}

function ChetPersonalPanel({
  personal,
  tab,
  isDark,
  onTab,
  onClose,
}: {
  personal: ChetPersonalState;
  tab: ChetPersonalTab;
  isDark: boolean;
  onTab(tab: ChetPersonalTab): void;
  onClose(): void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const name = useChetName();
  const [drafts, setDrafts] = useState<Drafts>({});
  const [editingGoals, setEditingGoals] = useState(false);
  const files = personal.data?.files ?? [];
  const dirty = files.some(({ file, text }) => {
    const draft = drafts[file];
    return draft !== undefined && draft.text !== text;
  });
  const close = () => {
    if (dirty && !window.confirm(t("chet.personal.discard"))) return;
    onClose();
  };
  const { modalRef } = useModalA11y(true, close);
  const file = files.find((item) => item.file === tab);
  const setDraft = (id: ChetFileId, draft: Draft | undefined) =>
    setDrafts((current) => ({ ...current, [id]: draft }));

  return (
    <BodyPortal>
      <ModalFrame
        isDark={isDark}
        onClose={close}
        titleId="chet-personal-title"
        title={
          <h2
            id="chet-personal-title"
            className="truncate text-base font-semibold text-[var(--color-text-primary)]"
          >
            {t("chet.personal.title", { name })}
          </h2>
        }
        closeAriaLabel={t("common:close")}
        panelClassName="h-full w-full max-w-2xl sm:h-[min(38rem,calc(100dvh-4rem))]"
        modalRef={modalRef}
      >
        <UnderlineTabs
          className="flex-none px-2 sm:px-3"
          ariaLabel={t("chet.personal.title", { name })}
          idBase="chet-personal"
          tabs={TABS.map((id) => ({ id, label: t(`chet.personal.tabs.${id}`) }))}
          activeId={tab}
          onChange={(next) => onTab(next as ChetPersonalTab)}
        />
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
      </ModalFrame>
    </BodyPortal>
  );
}

const BODY = "min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-6";
const FOOTER =
  "flex min-h-14 flex-none flex-wrap items-center gap-2 border-t border-[var(--glass-border-subtle)] px-4 pt-3 pb-[calc(0.75rem+env(safe-area-inset-bottom,0px))] sm:px-6";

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
      <div className={`${FOOTER} justify-between`}>
        <FollowUpSettings personal={personal} />
        {readOnly ? null : (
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
        )}
      </div>
    </>
  );
}

/** How often Chet checks and how many reminders it sends, while it follows up. */
function FollowUpSettings({ personal }: { personal: ChetPersonalState }) {
  const { t } = useTranslation("modals");
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [failed, setFailed] = useState(false);
  const settings = personal.data?.proactive;
  if (!settings || !personal.following) return null;
  const save = (change: { interval_minutes?: number; max_nudges?: number }) =>
    void personal.setProactive(change).then((error) => setFailed(Boolean(error)));
  const withCurrent = (choices: number[], current: number) =>
    choices.includes(current) ? choices : [...choices, current].sort((a, b) => a - b);
  const interval = (minutes: number) =>
    minutes % 60
      ? t("chet.personal.everyMinutes", { count: minutes })
      : t("chet.personal.everyHours", { count: minutes / 60 });
  const label = "flex items-center gap-2 text-xs text-[var(--color-text-secondary)]";
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-2" data-chet-follow-up>
      <span className={label}>
        {t("chet.personal.interval")}
        <SelectMenu
          value={settings.interval_minutes}
          options={withCurrent(INTERVALS, settings.interval_minutes).map((value) => ({
            value,
            label: interval(value),
          }))}
          disabled={readOnly || personal.busy}
          ariaLabel={t("chet.personal.interval")}
          onChange={(value) => save({ interval_minutes: value })}
        />
      </span>
      <span className={label}>
        {t("chet.personal.reminders")}
        <SelectMenu
          value={settings.max_nudges}
          options={withCurrent(REMINDERS, settings.max_nudges).map((value) => ({
            value,
            label: value
              ? t("chet.personal.times", { count: value })
              : t("chet.personal.noReminders"),
          }))}
          disabled={readOnly || personal.busy}
          ariaLabel={t("chet.personal.reminders")}
          onChange={(value) => save({ max_nudges: value })}
        />
      </span>
      {failed ? (
        <span role="alert" className="text-xs text-rose-500">
          {t("chet.personal.saveFailed")}
        </span>
      ) : null}
    </div>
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
  const text = draft?.text ?? file.text;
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
      <div className="flex min-h-0 flex-1 flex-col gap-3 px-4 py-4 sm:px-6">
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
