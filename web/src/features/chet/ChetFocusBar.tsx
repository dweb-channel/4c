import { useState } from "react";
import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "../../components/ui/button";
import { Switch } from "../../components/ui/switch";
import type { ChetFileId } from "../../services/api/chetPersonal";
import { useUIStore } from "../../stores";
import { useChetName } from "./chetScope";
import type { ChetPersonalState } from "./useChetPersonal";

export type ChetPersonalTab = ChetFileId | "changes";

const FILE_NAMES: Record<ChetFileId, string> = {
  goals: "GOALS.md",
  soul: "SOUL.md",
  memory: "MEMORY.md",
};

/** What Chet works toward for the user, and whether it follows up by itself. */
export function ChetFocusBar({
  personal,
  onOpen,
}: {
  personal: ChetPersonalState;
  onOpen(tab: ChetPersonalTab): void;
}) {
  const { t } = useTranslation(["modals", "common"]);
  const name = useChetName();
  const readOnly = useUIStore((state) => state.webReadOnly);
  const [switchFailed, setSwitchFailed] = useState(false);
  const { data, failed, following } = personal;

  const secret = data?.files.find((file) => file.has_secret);
  const refused = data?.changes[0]?.origin === "refused";
  const count = data?.goals.length ?? 0;
  const [text, tab]: [string, ChetPersonalTab] = secret
    ? [t("chet.personal.secret", { file: FILE_NAMES[secret.file] }), secret.file]
    : refused
      ? [t("chet.personal.refused", { name }), "changes"]
      : count === 0
        ? [t("chet.personal.noGoals"), "goals"]
        : [t(following ? "chet.personal.goals" : "chet.personal.goalsOff", { count }), "goals"];
  const attention = Boolean(secret) || refused;

  return (
    <div
      className="flex h-11 flex-none items-center gap-3 border-b border-[var(--glass-border-subtle)] pr-3 pl-1.5 text-xs sm:h-10 sm:pr-4 sm:pl-2.5"
      data-chet-focus-bar
    >
      {!data ? (
        <div className="flex min-w-0 flex-1 items-center gap-2 px-1.5 text-[var(--color-text-muted)]">
          {failed ? (
            <>
              <span className="truncate">{t("chet.personal.loadFailed")}</span>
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
          ) : null}
        </div>
      ) : (
        <button
          type="button"
          onClick={() => onOpen(tab)}
          className="group flex h-8 min-w-0 items-center gap-1.5 rounded-md px-1.5 text-left text-[var(--color-text-primary)] hover:bg-[var(--glass-tab-bg)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] pointer-coarse:h-11"
          data-chet-focus={attention ? "attention" : count ? "goals" : "empty"}
        >
          {attention || (following && count > 0) ? (
            <span
              aria-hidden="true"
              data-status-dot={attention ? "attention" : "active"}
              className={`h-1.5 w-1.5 flex-none rounded-full ${attention ? "bg-amber-500" : "bg-emerald-400"}`}
            />
          ) : null}
          <span className="truncate">{text}</span>
          <ChevronRight
            size={13}
            aria-hidden="true"
            className="flex-none text-[var(--color-text-muted)] transition-transform group-hover:translate-x-0.5 motion-reduce:transition-none"
          />
        </button>
      )}
      <label
        className="ml-auto flex flex-none cursor-pointer items-center gap-2 whitespace-nowrap text-[var(--color-text-secondary)]"
        title={t("chet.personal.proactiveHint", { name })}
      >
        {switchFailed ? (
          <span role="alert" className="text-rose-500">
            {t("chet.personal.saveFailed")}
          </span>
        ) : (
          t("chet.personal.proactive")
        )}
        <Switch
          className="!min-h-9"
          checked={following}
          disabled={!data || personal.busy || readOnly}
          aria-label={t("chet.personal.proactive")}
          data-chet-proactive
          onChange={(event) => {
            setSwitchFailed(false);
            void personal
              .setProactive({ enabled: event.target.checked })
              .then((error) => setSwitchFailed(Boolean(error)));
          }}
        />
      </label>
    </div>
  );
}
