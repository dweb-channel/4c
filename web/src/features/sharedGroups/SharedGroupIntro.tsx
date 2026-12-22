import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { Bot, FolderSync, MessagesSquare, Users } from "lucide-react";
import { Button } from "../../components/ui/button";
import { Input } from "../../components/ui/input";
import { isInvitation } from "./sharedGroupApi";

const POINTS = [
  { key: "chat", icon: MessagesSquare },
  { key: "agents", icon: Bot },
  { key: "files", icon: FolderSync },
] as const;

/** 尚未共享时的引导：说明共享后得到什么，再填名字开始共享。 */
export function SharedGroupIntro({
  busy,
  error,
  onShare,
}: {
  busy: boolean;
  error: string;
  onShare: (name: string) => void;
}) {
  const { t } = useTranslation("layout");
  const [name, setName] = useState("");
  const nameId = useId();
  const pastedKey = isInvitation(name);
  const share = () => {
    if (!busy && !pastedKey) onShare(name);
  };

  return (
    <div className="max-w-3xl space-y-6 py-2 motion-safe:animate-fade-in">
      <div className="flex items-start gap-3">
        <span
          aria-hidden="true"
          className="grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)]"
        >
          <Users size={20} />
        </span>
        <div className="min-w-0 space-y-1">
          <h3 className="text-base font-semibold">{t("shared.introTitle")}</h3>
          <p className="text-sm text-[var(--color-text-secondary)]">{t("shared.intro")}</p>
        </div>
      </div>

      <ul className="grid gap-x-6 gap-y-3 sm:grid-cols-3">
        {POINTS.map(({ key, icon: Icon }) => (
          <li key={key} className="flex gap-2.5 sm:flex-col sm:gap-1.5">
            <Icon
              aria-hidden="true"
              size={16}
              className="mt-0.5 shrink-0 text-[var(--color-text-muted)] sm:mt-0"
            />
            <div className="min-w-0">
              <p className="text-sm font-medium">{t(`shared.point.${key}`)}</p>
              <p className="text-xs leading-relaxed text-[var(--color-text-secondary)]">
                {t(`shared.point.${key}Hint`)}
              </p>
            </div>
          </li>
        ))}
      </ul>

      <form
        className="space-y-2 border-t border-[var(--glass-border-subtle)] pt-5"
        onSubmit={(event) => {
          event.preventDefault();
          share();
        }}
      >
        <label
          htmlFor={nameId}
          className="block text-xs font-medium text-[var(--color-text-muted)]"
        >
          {t("shared.yourName")}
        </label>
        <div className="flex max-w-lg flex-col gap-2 sm:flex-row">
          <Input
            id={nameId}
            className="sm:flex-1"
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder={t("shared.yourNamePlaceholder")}
          />
          <Button type="submit" className="shrink-0" disabled={busy || pastedKey}>
            {t(busy ? "shared.sharing" : "shared.share")}
          </Button>
        </div>
        {pastedKey && (
          <p role="alert" className="text-sm text-[var(--destructive)]">
            {t("shared.keyInName")}
          </p>
        )}
        {error && (
          <p role="alert" className="text-sm text-[var(--destructive)]">
            {error}
          </p>
        )}
      </form>
    </div>
  );
}
