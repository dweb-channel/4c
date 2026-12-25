import { useEffect, useState } from "react";
import { Bot } from "lucide-react";
import { ActorAvatar } from "../../components/ActorAvatar";
import type { ActorAvatarBadge } from "../../types";
import { normalizeAvatarBadge } from "../../utils/actorAvatarBadge";
import { classNames } from "../../utils/classNames";
import { getRuntimeLogoSrc } from "../../utils/runtimeLogos";

function readDocumentDark(): boolean {
  if (typeof document === "undefined") return false;
  return document.documentElement.classList.contains("dark");
}

function useDocumentDark(override?: boolean): boolean {
  const [isDark, setIsDark] = useState<boolean>(() => override ?? readDocumentDark());
  useEffect(() => {
    if (override !== undefined) {
      setIsDark(override);
      return;
    }
    setIsDark(readDocumentDark());
    if (typeof document === "undefined" || typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(() => setIsDark(readDocumentDark()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
    return () => observer.disconnect();
  }, [override]);
  return override ?? isDark;
}

/** Returns true when a runtime maps to a known AI logo rendered by ActorAvatar. */
function hasKnownRuntimeLogo(runtime?: string | null): boolean {
  const key = String(runtime || "")
    .trim()
    .toLowerCase();
  if (!key) return false;
  return key === "claude" || Boolean(getRuntimeLogoSrc(key));
}

/**
 * Renders a shared-group agent icon reusing ActorAvatar for custom avatars, badges, or
 * known AI runtimes, and falling back to the generic Bot icon when runtime is absent or unknown.
 */
export function SharedAgentAvatar({
  runtime,
  avatarUrl,
  avatarBadge,
  title,
  disabled = false,
  isDark,
  sizeClassName = "h-5 w-5",
  botSize = 14,
  botStrokeWidth,
}: {
  runtime?: string | null;
  avatarUrl?: string | null;
  avatarBadge?: ActorAvatarBadge | null;
  title?: string | null;
  disabled?: boolean;
  isDark?: boolean;
  sizeClassName?: string;
  botSize?: number;
  botStrokeWidth?: number;
}) {
  const dark = useDocumentDark(isDark);
  const hasCustomVisual =
    Boolean(String(avatarUrl || "").trim()) ||
    Boolean(normalizeAvatarBadge(avatarBadge)) ||
    hasKnownRuntimeLogo(runtime);

  if (!hasCustomVisual) {
    return (
      <span
        aria-hidden="true"
        data-shared-agent-fallback
        className={classNames(
          "inline-flex shrink-0 items-center justify-center text-[var(--color-text-secondary)]",
          sizeClassName,
          disabled && "opacity-55",
        )}
      >
        <Bot aria-hidden="true" size={botSize} strokeWidth={botStrokeWidth} className="shrink-0" />
      </span>
    );
  }

  return (
    <ActorAvatar
      avatarUrl={avatarUrl}
      avatarBadge={avatarBadge}
      runtime={runtime}
      title={title}
      isDark={dark}
      sizeClassName={sizeClassName}
      textClassName="text-[10px]"
      className={classNames("p-0.5", disabled && "opacity-55 grayscale-[35%]")}
    />
  );
}
