import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, Copy } from "lucide-react";
import { Button } from "../../components/ui/button";
import { copyTextToClipboard } from "../../utils/copy";

export function WorkspaceConfirm({
  action,
  disabled,
  onConfirm,
  onClose,
  message,
}: {
  action: "start" | "stop" | "publish" | "bind";
  message?: string;
  disabled: boolean;
  onConfirm: () => void;
  onClose?: () => void;
}) {
  const { t } = useTranslation("layout");
  const [asking, setAsking] = useState(false);
  const description = useId();
  const group = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  useEffect(() => {
    if (!asking) {
      if (restore.current) trigger.current?.focus();
      restore.current = false;
      return;
    }
    cancel.current?.focus();
    // Radix listens on document capture. Escape should close this prompt first.
    const escape = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.isComposing ||
        !group.current?.contains(document.activeElement)
      )
        return;
      event.preventDefault();
      event.stopPropagation();
      restore.current = true;
      setAsking(false);
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [asking]);

  return (
    <div
      ref={group}
      className="flex min-w-0 flex-wrap items-center justify-end gap-2"
      onBlur={(event) => {
        if (
          asking &&
          event.relatedTarget instanceof Node &&
          !event.currentTarget.contains(event.relatedTarget)
        )
          setAsking(false);
      }}
    >
      {asking ? (
        <>
          <p
            id={description}
            className="mr-auto min-w-0 flex-1 basis-56 text-xs leading-relaxed text-[var(--color-text-secondary)] motion-safe:animate-fade-in"
          >
            {message ?? t(`workspace.${action}Confirm`)}
          </p>
          <div className="flex gap-1">
            <Button
              type="button"
              ref={cancel}
              aria-describedby={description}
              size="sm"
              variant="ghost"
              onClick={() => {
                restore.current = true;
                setAsking(false);
              }}
            >
              {t("common:cancel")}
            </Button>
            <Button
              type="button"
              aria-describedby={description}
              size="sm"
              variant={action === "stop" ? "destructive" : "default"}
              disabled={disabled}
              onClick={() => {
                setAsking(false);
                onConfirm();
              }}
            >
              {t(`workspace.confirm.${action}`)}
            </Button>
          </div>
        </>
      ) : (
        <>
          {onClose && (
            <Button type="button" size="sm" variant="ghost" onClick={onClose}>
              {t("common:close")}
            </Button>
          )}
          <Button
            type="button"
            ref={trigger}
            size="sm"
            variant={action === "start" ? "secondary" : action === "publish" ? "default" : "ghost"}
            disabled={disabled}
            onClick={() => setAsking(true)}
          >
            {t(`workspace.${action}`)}
          </Button>
        </>
      )}
    </div>
  );
}

export function WorkspacePath({ path, label }: { path: string; label?: string }) {
  const { t } = useTranslation("layout");
  const [expanded, setExpanded] = useState(false);
  const [copied, setCopied] = useState<boolean>();
  useEffect(() => {
    if (copied === undefined) return;
    const timer = window.setTimeout(() => setCopied(undefined), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);
  const hint = t(
    copied === undefined ? "workspace.copyPath" : copied ? "common:copied" : "common:copyFailed",
  );
  return (
    <div className="flex min-w-0 items-center gap-1 text-xs text-[var(--color-text-secondary)]">
      {label && <span className="shrink-0">{label}</span>}
      <button
        type="button"
        dir="rtl"
        title={path}
        aria-expanded={expanded}
        className={`min-w-0 rounded-sm text-left font-mono hover:text-[var(--color-text-primary)] focus-visible:outline-offset-2 ${expanded ? "break-all select-text" : "truncate"}`}
        onClick={() => setExpanded(!expanded)}
      >
        <bdi dir="ltr">{path}</bdi>
      </button>
      <Button
        type="button"
        size="iconSm"
        variant="ghost"
        title={hint}
        aria-label={hint}
        onClick={async () => {
          const ok = await copyTextToClipboard(path);
          setCopied(ok);
          if (!ok) setExpanded(true);
        }}
      >
        {copied ? <Check aria-hidden="true" size={14} /> : <Copy aria-hidden="true" size={14} />}
      </Button>
      {copied !== undefined && (
        <span role="status" className={copied ? "sr-only" : "shrink-0"}>
          {hint}
        </span>
      )}
    </div>
  );
}
