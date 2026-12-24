import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ActorAvatarBadge, ActorAvatarBadgeColor } from "../types";
import {
  AVATAR_BADGE_COLORS,
  defaultAvatarBadgeColor,
  deriveAvatarInitials,
  normalizeAvatarBadge,
  sameAvatarBadge,
  validateAvatarInitials,
} from "../utils/actorAvatarBadge";
import { classNames } from "../utils/classNames";
import { ActorAvatar } from "./ActorAvatar";
import { CameraIcon, CheckIcon, EditIcon, ImageIcon, SparklesIcon } from "./Icons";
import { MODE_CHOICE_GROUP_CLASS, modeChoiceProps } from "./modals/modeChoice";
import { Button } from "./ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "./ui/dialog";

// The Group blob endpoint serves active formats, including SVG, as binary data
// rather than same-origin documents. Offer only formats browsers can render.
const AVATAR_ACCEPT = ".png,.jpg,.jpeg,.gif,.webp,.bmp,.avif,.ico";
const AVATAR_EXTENSION = /\.(?:png|jpe?g|gif|webp|bmp|avif|ico)$/i;
const AVATAR_MIME_TYPES = new Set([
  "image/png",
  "image/jpeg",
  "image/gif",
  "image/webp",
  "image/bmp",
  "image/avif",
  "image/x-icon",
  "image/vnd.microsoft.icon",
]);

export type AvatarFieldMode = "default" | "initials" | "image";

type ActorAvatarFieldProps = {
  label?: string | null;
  actorId?: string | null;
  avatarUrl?: string | null;
  avatarBadge?: ActorAvatarBadge | null;
  previewUrl?: string | null;
  runtime?: string | null;
  title?: string | null;
  isDark: boolean;
  sizeClassName?: string;
  disabled?: boolean;
  resetDisabled?: boolean;
  uploadBusy?: boolean;
  badgeBusy?: boolean;
  resetBusy?: boolean;
  mode?: "create" | "edit";
  onSelectFile: (file: File | null) => void;
  onApplyBadge?: (payload: { initials: string; color: ActorAvatarBadgeColor }) => void;
  onDraftBadgeChange?: (badge: ActorAvatarBadge | null, invalid: boolean) => void;
  onReset: () => void;
  /**
   * Shown beside the avatar, such as the name and role. With it, the avatar style choice
   * stays closed until the avatar is clicked, instead of always sitting beside it.
   */
  aside?: ReactNode;
};

export function ActorAvatarField({
  label,
  actorId,
  avatarUrl,
  avatarBadge,
  previewUrl,
  runtime,
  title,
  isDark,
  sizeClassName = "h-12 w-12",
  disabled = false,
  resetDisabled = false,
  uploadBusy = false,
  badgeBusy = false,
  resetBusy = false,
  mode = "edit",
  onSelectFile,
  onApplyBadge,
  onDraftBadgeChange,
  onReset,
  aside,
}: ActorAvatarFieldProps) {
  const { t } = useTranslation("actors");
  const inputRef = useRef<HTMLInputElement | null>(null);
  const initialsInputId = useId();
  const [formatError, setFormatError] = useState(false);
  const [choicesOpen, setChoicesOpen] = useState(false);
  const collapsible = aside != null;

  // In Create mode there is no persisted avatar; keep local draft state decoupled from parent props.
  const savedBadge = useMemo(
    () => (mode === "edit" ? normalizeAvatarBadge(avatarBadge) : null),
    [avatarBadge, mode],
  );
  const hasImage = Boolean(String(previewUrl || "").trim() || String(avatarUrl || "").trim());
  const savedMode: AvatarFieldMode = hasImage ? "image" : savedBadge ? "initials" : "default";
  const savedBadgeKey = savedBadge ? `${savedBadge.text}:${savedBadge.color}` : "";

  const [selectedModeOverride, setSelectedModeOverride] = useState<AvatarFieldMode | null>(null);
  const activeMode: AvatarFieldMode = selectedModeOverride ?? savedMode;

  const suggestedInitials = useMemo(() => deriveAvatarInitials(title, actorId), [title, actorId]);
  const suggestedColor = useMemo(() => defaultAvatarBadgeColor(actorId || title), [actorId, title]);

  const [initialsInput, setInitialsInput] = useState(savedBadge?.text ?? suggestedInitials);
  const [selectedColor, setSelectedColor] = useState<ActorAvatarBadgeColor>(
    savedBadge?.color ?? suggestedColor,
  );
  const [initialsTouched, setInitialsTouched] = useState(false);
  const [colorTouched, setColorTouched] = useState(false);

  // Sync editor state in Edit mode when switching to another actor or when saved avatar changes.
  useEffect(() => {
    if (mode !== "edit") return;
    setSelectedModeOverride(null);
    setFormatError(false);
    setInitialsTouched(false);
    setColorTouched(false);
    setInitialsInput(savedBadge?.text ?? suggestedInitials);
    setSelectedColor(savedBadge?.color ?? suggestedColor);
    // Intentionally sync on persisted identity/avatar changes only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actorId, avatarUrl, savedBadgeKey, mode]);

  // Keep untouched suggestions following title/id edits (especially in Create mode).
  useEffect(() => {
    if (!initialsTouched && !savedBadge) {
      setInitialsInput(suggestedInitials);
    }
  }, [initialsTouched, savedBadge, suggestedInitials]);

  useEffect(() => {
    if (!colorTouched && !savedBadge) {
      setSelectedColor(suggestedColor);
    }
  }, [colorTouched, savedBadge, suggestedColor]);

  const validatedInitials = useMemo(() => validateAvatarInitials(initialsInput), [initialsInput]);
  const draftBadge = useMemo<ActorAvatarBadge | null>(
    () =>
      activeMode === "initials" && validatedInitials.ok
        ? { text: validatedInitials.text, color: selectedColor }
        : null,
    [activeMode, selectedColor, validatedInitials],
  );
  const initialsInvalid = activeMode === "initials" && !validatedInitials.ok;

  useEffect(() => {
    if (!onDraftBadgeChange) return;
    if (mode === "create") {
      if (activeMode === "initials") {
        onDraftBadgeChange(draftBadge, initialsInvalid);
      } else {
        onDraftBadgeChange(null, false);
      }
      return;
    }
    // Edit: report only initials that differ from the saved badge and have not been applied,
    // so the dialog's Save can apply them instead of dropping them.
    const pending =
      activeMode === "initials" && (initialsInvalid || !sameAvatarBadge(savedBadge, draftBadge));
    onDraftBadgeChange(pending ? draftBadge : null, pending && initialsInvalid);
  }, [activeMode, draftBadge, initialsInvalid, mode, onDraftBadgeChange, savedBadge]);

  const effectiveLabel = label === undefined ? t("avatarTitle") : label;
  const busyStatus = uploadBusy
    ? t("avatarUploading")
    : badgeBusy
      ? t("avatarSaving")
      : resetBusy
        ? t("avatarClearing")
        : "";
  const canApplyBadge =
    mode === "edit" &&
    Boolean(onApplyBadge) &&
    activeMode === "initials" &&
    validatedInitials.ok &&
    !sameAvatarBadge(savedBadge, draftBadge);

  const previewAvatarUrl = activeMode === "image" ? avatarUrl : undefined;
  const previewImageUrl = activeMode === "image" ? previewUrl : undefined;
  const previewBadge =
    activeMode === "initials" ? (draftBadge ?? savedBadge ?? undefined) : undefined;

  const handleChooseMode = (next: AvatarFieldMode) => {
    if (disabled) return;
    setFormatError(false);
    if (next === "default") {
      if (mode === "create") {
        setSelectedModeOverride("default");
        onReset();
      } else if (!resetDisabled) {
        setSelectedModeOverride(null);
        onReset();
      } else {
        setSelectedModeOverride("default");
      }
      return;
    }
    if (next === "initials") {
      setSelectedModeOverride("initials");
      if (mode === "create" && previewUrl) {
        onSelectFile(null);
      }
      if (!initialsTouched && !savedBadge) {
        setInitialsInput(suggestedInitials);
      }
      if (!colorTouched && !savedBadge) {
        setSelectedColor(suggestedColor);
      }
      return;
    }
    setSelectedModeOverride("image");
  };

  const modeButtons: { id: AvatarFieldMode; text: string }[] = [
    { id: "default", text: t("avatarModeDefault") },
    { id: "initials", text: t("avatarModeInitials") },
    { id: "image", text: t("avatarModeImage") },
  ];

  const segmented = (
    <div
      role="group"
      aria-label={t("avatarTitle")}
      className={`${MODE_CHOICE_GROUP_CLASS} grid-cols-3 max-w-xs`}
    >
      {modeButtons.map((option) => {
        const choice = modeChoiceProps(activeMode === option.id);
        return (
          <Button
            key={option.id}
            type="button"
            variant="outline"
            aria-pressed={choice["aria-pressed"]}
            data-mode-choice={choice["data-mode-choice"]}
            data-avatar-mode={option.id}
            className={choice.className}
            onClick={() => handleChooseMode(option.id)}
            disabled={disabled}
          >
            {option.text}
          </Button>
        );
      })}
    </div>
  );

  const initialsEditor =
    activeMode === "initials" ? (
      <div className="space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          <label htmlFor={initialsInputId} className="sr-only">
            {t("avatarInitialsLabel")}
          </label>
          <input
            id={initialsInputId}
            type="text"
            value={initialsInput}
            onChange={(e) => {
              setInitialsTouched(true);
              setInitialsInput(e.target.value);
            }}
            placeholder={suggestedInitials || "Fe"}
            disabled={disabled}
            aria-label={t("avatarInitialsLabel")}
            aria-invalid={initialsInvalid}
            data-avatar-initials-input=""
            className="w-20 rounded-md border border-[var(--glass-border-subtle)] bg-[var(--color-bg-primary)] px-2.5 py-1 text-center font-mono text-sm font-semibold text-[var(--color-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(35,36,37)]/35 dark:focus-visible:ring-white/40 disabled:opacity-50"
          />
          <div
            role="group"
            aria-label={t("avatarColorLabel")}
            className="flex flex-wrap items-center gap-1.5"
          >
            {AVATAR_BADGE_COLORS.map((color) => {
              const selected = selectedColor === color;
              const colorLabel = t(`avatarColors.${color}`, { defaultValue: color });
              return (
                <button
                  key={color}
                  type="button"
                  data-avatar-swatch=""
                  data-avatar-badge-color={color}
                  aria-label={colorLabel}
                  title={colorLabel}
                  aria-pressed={selected}
                  disabled={disabled}
                  onClick={() => {
                    setColorTouched(true);
                    setSelectedColor(color);
                  }}
                  className={classNames(
                    "h-6 w-6 shrink-0 cursor-pointer border transition-opacity disabled:cursor-not-allowed disabled:opacity-50",
                    selected
                      ? "ring-2 ring-offset-1 ring-[var(--color-text-primary)]"
                      : "opacity-85 hover:opacity-100",
                  )}
                />
              );
            })}
          </div>
          {mode === "edit" && onApplyBadge ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={disabled || !canApplyBadge}
              data-avatar-apply-badge=""
              onClick={() => {
                if (!validatedInitials.ok) return;
                onApplyBadge({ initials: validatedInitials.text, color: selectedColor });
              }}
            >
              {t("avatarApply")}
            </Button>
          ) : null}
        </div>
        {initialsInvalid ? (
          <p role="alert" className="text-xs text-rose-600 dark:text-rose-400">
            {t("avatarInvalidInitials")}
          </p>
        ) : null}
      </div>
    ) : null;

  const imageActions =
    activeMode === "image" ? (
      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={disabled}
          onClick={() => inputRef.current?.click()}
        >
          {hasImage ? t("replaceAvatar") : t("uploadAvatar")}
        </Button>
      </div>
    ) : null;

  const pickerRows = modeButtons.map((option) => {
    const selected = activeMode === option.id;
    const Icon =
      option.id === "default" ? SparklesIcon : option.id === "initials" ? EditIcon : ImageIcon;
    return (
      <div key={option.id} className="min-w-0">
        <button
          type="button"
          aria-pressed={selected}
          data-avatar-mode={option.id}
          disabled={disabled}
          onClick={() => {
            handleChooseMode(option.id);
            if (option.id === "image") inputRef.current?.click();
          }}
          className={classNames(
            "flex min-h-12 w-full min-w-0 items-center gap-3 rounded-xl border px-3 text-left text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45 disabled:cursor-not-allowed disabled:opacity-50",
            selected
              ? "border-[var(--color-border-primary)] bg-[var(--glass-tab-bg)] text-[var(--color-text-primary)]"
              : "border-[var(--glass-border-subtle)] text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]",
          )}
        >
          <Icon size={18} aria-hidden="true" className="shrink-0" />
          <span className="min-w-0 flex-1">{option.text}</span>
          {selected ? <CheckIcon size={16} aria-hidden="true" className="shrink-0" /> : null}
        </button>
        {option.id === "initials" ? (
          <div className="px-1 pt-3 empty:hidden">{initialsEditor}</div>
        ) : null}
      </div>
    );
  });

  return (
    <div className="min-w-0">
      {effectiveLabel ? (
        <label className="block text-xs font-medium mb-2 text-[var(--color-text-muted)]">
          {effectiveLabel}
        </label>
      ) : null}

      <div
        className={`flex ${collapsible ? "items-center sm:items-end gap-3" : "flex-wrap items-start gap-4 sm:flex-nowrap"}`}
      >
        <div className="flex flex-col items-center shrink-0">
          <button
            type="button"
            className="group relative inline-flex rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[rgb(35,36,37)]/35 dark:focus-visible:ring-white/40 focus-visible:ring-offset-2 focus-visible:ring-offset-[var(--color-bg)] disabled:cursor-not-allowed"
            onClick={() =>
              collapsible ? setChoicesOpen((open) => !open) : inputRef.current?.click()
            }
            disabled={disabled}
            aria-label={collapsible ? t("avatarTitle") : t("uploadAvatar")}
            title={collapsible ? t("avatarTitle") : t("uploadAvatar")}
            aria-haspopup={collapsible ? "dialog" : undefined}
            data-avatar-trigger=""
          >
            <ActorAvatar
              avatarUrl={previewAvatarUrl}
              avatarBadge={previewBadge}
              previewUrl={previewImageUrl}
              runtime={runtime}
              title={title}
              isDark={isDark}
              sizeClassName={sizeClassName}
              textClassName={collapsible ? "text-sm" : "text-base"}
              className="lcd-tile"
            />
            <span
              className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-full bg-black/0 text-white opacity-0 transition-all duration-150 group-hover:bg-black/45 group-hover:opacity-100 group-focus-visible:bg-black/45 group-focus-visible:opacity-100"
              data-avatar-scrim
            >
              <CameraIcon
                aria-hidden="true"
                className={
                  collapsible
                    ? "h-4 w-4 drop-shadow-[0_1px_2px_rgba(0,0,0,0.45)]"
                    : "h-5 w-5 drop-shadow-[0_1px_2px_rgba(0,0,0,0.45)]"
                }
                strokeWidth={1.9}
              />
            </span>
          </button>

          {busyStatus ? (
            <div className="mt-1.5 text-center">
              <span className="text-[11px] font-medium text-[var(--color-text-muted)]">
                {busyStatus}
              </span>
            </div>
          ) : null}
        </div>

        {collapsible ? <div className="min-w-0 flex-1 self-center">{aside}</div> : null}

        {collapsible ? null : (
          <div className="min-w-0 flex-1 space-y-2.5">
            {segmented}
            {initialsEditor}
            {imageActions}
          </div>
        )}
      </div>

      {collapsible ? (
        <Dialog open={choicesOpen} onOpenChange={setChoicesOpen}>
          <DialogContent
            data-avatar-choices=""
            className="w-[min(calc(100vw-1rem),24rem)] gap-0 p-0"
            // Escape closes this picker only, not the editor beneath it.
            onEscapeKeyDown={(event) => event.stopPropagation()}
          >
            <div className="px-5 pt-5 pr-12">
              <DialogTitle className="text-base font-semibold text-[var(--color-text-primary)]">
                {t("avatarChangeTitle")}
              </DialogTitle>
              <DialogDescription className="sr-only">{t("avatarTitle")}</DialogDescription>
            </div>
            <div className="flex flex-col items-center gap-2 py-6">
              <ActorAvatar
                avatarUrl={previewAvatarUrl}
                avatarBadge={previewBadge}
                previewUrl={previewImageUrl}
                runtime={runtime}
                title={title}
                isDark={isDark}
                sizeClassName="h-28 w-28"
                textClassName="text-3xl"
                className="lcd-tile"
              />
              {busyStatus ? (
                <span className="text-xs font-medium text-[var(--color-text-muted)]">
                  {busyStatus}
                </span>
              ) : null}
            </div>
            <div role="group" aria-label={t("avatarTitle")} className="space-y-2 px-4 pb-4">
              {pickerRows}
              {formatError ? (
                <p role="alert" className="px-1 text-xs text-rose-600 dark:text-rose-400">
                  {t("avatarUnsupportedFormat")}
                </p>
              ) : null}
            </div>
            <div className="flex justify-end border-t border-[var(--glass-border-subtle)] px-4 py-3">
              <Button type="button" onClick={() => setChoicesOpen(false)}>
                {t("common:done")}
              </Button>
            </div>
          </DialogContent>
        </Dialog>
      ) : null}

      <input
        ref={inputRef}
        type="file"
        accept={AVATAR_ACCEPT}
        className="hidden"
        onChange={(e) => {
          const file = e.target.files?.[0] || null;
          const supported =
            !file ||
            (!/\.svg$/i.test(file.name) &&
              file.type.toLowerCase() !== "image/svg+xml" &&
              (AVATAR_EXTENSION.test(file.name) || AVATAR_MIME_TYPES.has(file.type.toLowerCase())));
          setFormatError(!supported);
          if (supported && file) {
            setSelectedModeOverride("image");
          }
          onSelectFile(supported ? file : null);
          if (inputRef.current) inputRef.current.value = "";
        }}
      />

      {formatError ? (
        <p role="alert" className="mt-2 text-xs text-rose-600 dark:text-rose-400">
          {t("avatarUnsupportedFormat")}
        </p>
      ) : null}
    </div>
  );
}
