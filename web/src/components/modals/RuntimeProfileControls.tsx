import { isRetiredRuntime, isWebModelRuntime } from "../../types";
import { AlertTriangle } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import type { StructuredVoiceRole } from "../../features/voice/voiceRuntimeOptions";
import { SelectCombobox } from "../SelectCombobox";
import { Input } from "../ui/input";
import { Surface } from "../ui/surface";
import {
  formatRuntimeCommand,
  runtimeProfileScopeLabel,
  runtimeProfileRuntimeLabel,
} from "./runtimeProfileControlsModel";
import {
  SegmentedControl,
  SegmentedControlIndicator,
  SegmentedControlItem,
} from "@ui-sdk/react/segmented-control";
import { classNames } from "../../utils/classNames";
import { LcdIcon } from "../Icons";

export type RuntimeConfigurationMode = "custom" | "profile";

export function OpenCodeManagedModelHint({
  runtime,
  structuredRole,
}: {
  runtime?: string | null;
  structuredRole?: StructuredVoiceRole;
}) {
  const { t } = useTranslation("actors");
  const name = runtime?.trim().toLowerCase();
  if (name !== "opencode" && name !== "kilo") return null;
  const terminalMember = name === "kilo" && !structuredRole;
  return (
    <p
      className="mt-1.5 flex items-start gap-1.5 text-xs font-medium leading-5 text-orange-700 dark:text-orange-300"
      data-status-tone="warning"
    >
      <LcdIcon
        icon={AlertTriangle}
        glyph="warning-diamond"
        size={14}
        className="mt-0.5 shrink-0"
        aria-hidden="true"
      />
      <span className="min-w-0">
        {t(terminalMember ? "kiloManagedModelHint" : "opencodeManagedModelHint")}
      </span>
    </p>
  );
}

export function RuntimeConfigurationModePicker({
  value,
  disabled,
  onChange,
  hideLabel = false,
  variant = "segmented",
  className,
}: {
  value: RuntimeConfigurationMode;
  disabled?: boolean;
  onChange: (value: RuntimeConfigurationMode) => void;
  hideLabel?: boolean;
  /** Inline renders a compact switch suitable for sitting beside a section label. */
  variant?: "segmented" | "inline";
  className?: string;
}) {
  const { t } = useTranslation("actors");
  const items = [
    { id: "custom" as const, label: t("customAgent") },
    { id: "profile" as const, label: t("fromActorProfile") },
  ];

  if (variant === "inline") {
    return (
      <div
        role="group"
        aria-label={t("creationMode")}
        className={classNames(
          "inline-flex shrink-0 items-center gap-0.5 rounded-lg bg-[var(--glass-tab-bg)] p-0.5",
          className,
        )}
      >
        {items.map((item) => {
          const selected = value === item.id;
          return (
            <button
              key={item.id}
              type="button"
              aria-pressed={selected}
              data-mode-choice=""
              disabled={disabled}
              onClick={() => onChange(item.id)}
              className={classNames(
                "rounded-[6px] border border-transparent px-2.5 py-1 text-xs font-medium transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45 disabled:cursor-not-allowed disabled:opacity-50",
                selected
                  ? "bg-[var(--color-bg-primary)] font-semibold text-[var(--color-text-primary)] shadow-[0_1px_2px_rgba(0,0,0,0.08)] dark:bg-white/12 dark:text-white dark:shadow-none"
                  : "bg-transparent text-[var(--color-text-secondary)] hover:text-[var(--color-text-primary)]",
              )}
            >
              {item.label}
            </button>
          );
        })}
      </div>
    );
  }

  return (
    <div className={className}>
      {!hideLabel && (
        <div className="mb-2 text-xs font-medium text-[var(--color-text-muted)]">
          {t("creationMode")}
        </div>
      )}
      <SegmentedControl
        aria-label={t("creationMode")}
        value={value}
        disabled={disabled}
        onValueChange={(next) => {
          if (next === "custom" || next === "profile") onChange(next);
        }}
        className="relative isolate grid w-full grid-cols-2 gap-0.5 rounded-lg bg-[var(--glass-tab-bg)] p-[3px]"
      >
        <SegmentedControlIndicator className="pointer-events-none rounded-[6px] bg-[var(--color-bg-primary)] shadow-[0_1px_2px_rgba(24,24,27,0.08)] dark:bg-white/12 dark:shadow-none" />
        {items.map((item) => (
          <SegmentedControlItem
            key={item.id}
            value={item.id}
            className={classNames(
              "relative z-10 min-h-9 min-w-0 whitespace-normal rounded-[6px] border-0 bg-transparent px-3 py-1.5 text-center text-[13px] font-medium text-[var(--color-text-secondary)] transition-colors hover:text-[var(--color-text-primary)] data-[checked]:font-semibold data-[checked]:text-[var(--color-text-primary)] dark:data-[checked]:text-white pointer-coarse:min-h-11",
            )}
          >
            {item.label}
          </SegmentedControlItem>
        ))}
      </SegmentedControl>
    </div>
  );
}

export function RuntimeProfilePicker({
  value,
  profiles,
  busy,
  disabled,
  emptyHint,
  hostNote,
  detailsLabel,
  structuredRole,
  hideLabel = false,
  onChange,
}: {
  value: string;
  profiles: ActorProfile[];
  busy: boolean;
  disabled?: boolean;
  emptyHint?: string;
  hostNote?: string;
  detailsLabel?: string;
  /** Chet or the Voice Secretary: label each Profile with the mode the role runs it in. */
  structuredRole?: StructuredVoiceRole;
  hideLabel?: boolean;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation("actors");
  const selected = profiles.find((profile) => actorProfileIdentityKey(profile) === value);
  const selectedCommand =
    selected && !isWebModelRuntime(selected.runtime) ? formatRuntimeCommand(selected.command) : "";
  return (
    <div className="space-y-3">
      <div>
        {!hideLabel ? (
          <label className="mb-1.5 block text-xs font-medium text-[var(--color-text-muted)]">
            {t("actorProfile")}
          </label>
        ) : null}
        <SelectCombobox
          className="w-full min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 rounded-lg border px-3 py-2 text-sm glass-input text-[var(--color-text-primary)]"
          value={value}
          onChange={onChange}
          disabled={busy || disabled}
          ariaLabel={t("actorProfile")}
          items={[
            { value: "", label: busy ? t("loadingProfiles") : t("selectActorProfile") },
            ...profiles.map((profile) => ({
              value: actorProfileIdentityKey(profile),
              label: `${profile.name || profile.id} · ${runtimeProfileScopeLabel(profile, t)} · ${runtimeProfileRuntimeLabel(profile, structuredRole)}`,
              // A Profile on a retired runtime stays readable but cannot be chosen anew.
              ...(isRetiredRuntime(profile.runtime)
                ? { description: t("runtimeDetection.retiredOption"), disabled: true }
                : {}),
            })),
          ]}
          searchable
        />
        <OpenCodeManagedModelHint runtime={selected?.runtime} structuredRole={structuredRole} />
        {isWebModelRuntime(selected?.runtime) && (
          <p className="mt-2 text-sm text-[var(--color-text-secondary)]">
            {t("webModelProfileHint")}
          </p>
        )}
        {!busy && profiles.length === 0 && emptyHint ? (
          <p className="mt-1.5 text-[10px] leading-4 text-[var(--color-text-muted)]">{emptyHint}</p>
        ) : null}
      </div>

      {selected && detailsLabel ? (
        <Surface
          className="px-3 py-2.5 text-xs text-[var(--color-text-secondary)]"
          variant="subtle"
          radius="md"
          padding="none"
        >
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="truncate font-medium">{selected.name || selected.id}</div>
              <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[var(--color-text-muted)]">
                <span>{runtimeProfileScopeLabel(selected, t)}</span>
                <span aria-hidden="true">·</span>
                <span>{runtimeProfileRuntimeLabel(selected, structuredRole)}</span>
              </div>
            </div>
          </div>
          {selectedCommand || hostNote ? (
            <details className="mt-2 border-t border-[var(--glass-border-subtle)] pt-2">
              <summary className="cursor-pointer select-none text-[11px] font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text-secondary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45">
                {detailsLabel}
              </summary>
              {selectedCommand ? (
                <div className="mt-2 break-all font-mono leading-5">{selectedCommand}</div>
              ) : null}
              {hostNote ? (
                <p className="mt-2 leading-4 text-[var(--color-text-muted)]">{hostNote}</p>
              ) : null}
            </details>
          ) : null}
        </Surface>
      ) : selected ? (
        <Surface
          className="px-3 py-2 text-xs text-[var(--color-text-secondary)]"
          variant="subtle"
          radius="md"
          padding="none"
        >
          <div className="font-medium">{selected.name || selected.id}</div>
          <div className="mt-1">{runtimeProfileScopeLabel(selected, t)}</div>
          <div className="mt-1 flex flex-wrap items-center gap-2">
            <span>{runtimeProfileRuntimeLabel(selected, structuredRole)}</span>
          </div>
          {selectedCommand ? (
            <div className="mt-1 break-all font-mono">{selectedCommand}</div>
          ) : null}
          {hostNote ? (
            <p className="mt-2 leading-4 text-[var(--color-text-muted)]">{hostNote}</p>
          ) : null}
        </Surface>
      ) : null}
    </div>
  );
}

export function RuntimeCommandControl({
  runtime,
  command,
  defaultCommand,
  useDefaultCommand,
  disabled,
  description,
  onCommandChange,
  onUseDefaultCommandChange,
}: {
  runtime: string;
  command: string;
  defaultCommand: string;
  useDefaultCommand: boolean;
  disabled?: boolean;
  description?: string;
  onCommandChange: (command: string) => void;
  onUseDefaultCommandChange: (value: boolean) => void;
}) {
  const { t } = useTranslation("actors");
  const supportsDefaultCommand = runtime !== "custom" && !isWebModelRuntime(runtime);
  const showCommandEditor = runtime === "custom" || !supportsDefaultCommand || !useDefaultCommand;
  if (isWebModelRuntime(runtime)) return null;

  return (
    <div className="space-y-3">
      {supportsDefaultCommand ? (
        <label className="flex items-center gap-2 text-sm text-[var(--color-text-secondary)]">
          <input
            type="checkbox"
            checked={useDefaultCommand}
            onChange={(event) => onUseDefaultCommandChange(event.target.checked)}
            disabled={disabled}
          />
          {t("useRuntimeDefaultCommand")}
        </label>
      ) : null}

      {supportsDefaultCommand && useDefaultCommand && defaultCommand.trim() ? (
        <p className="break-all text-xs leading-5 text-[var(--color-text-muted)]">
          {t("default")} <code>{defaultCommand}</code>
        </p>
      ) : null}

      {showCommandEditor ? (
        <div>
          <label className="mb-2 block text-xs font-medium text-[var(--color-text-muted)]">
            {runtime === "custom" ? t("command") : t("customCommandOverride")}
          </label>
          <Input
            className="font-mono"
            value={command}
            onChange={(event) => onCommandChange(event.target.value)}
            placeholder={defaultCommand || "/path/to/custom-agent --option"}
            disabled={disabled}
            spellCheck={false}
          />
        </div>
      ) : null}

      {description ? (
        <p className="text-[10px] leading-4 text-[var(--color-text-muted)]">{description}</p>
      ) : null}
    </div>
  );
}
