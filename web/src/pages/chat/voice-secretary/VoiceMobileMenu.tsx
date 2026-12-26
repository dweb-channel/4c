import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, Maximize, Sparkles } from "lucide-react";
import { LcdIcon, ChevronDownIcon, VoiceMoreIcon } from "../../../components/Icons";
import { Button } from "../../../components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "../../../components/ui/popover";
import { SmoothDisclosure } from "../../../components/ui/SmoothDisclosure";
import { classNames } from "../../../utils/classNames";
import type { VoiceSecretaryCaptureMode } from "./voiceSecretaryTypes";
import "./voiceMobileControls.css";

type Choice = { value: string; label: string };

type Props = {
  disabled: boolean;
  settingsLocked: boolean;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  promptAutoRefine: boolean;
  onPromptAutoRefineChange: (enabled: boolean) => void;
  mode: VoiceSecretaryCaptureMode;
  modes: Array<{ key: VoiceSecretaryCaptureMode; label: string; description?: string }>;
  onModeChange?: (mode: VoiceSecretaryCaptureMode) => void;
  language: string;
  languageDisabled: boolean;
  languages: Choice[];
  onLanguageChange: (language: string) => void;
  optimizeLabel: string;
  optimizeDisabled: boolean;
  /** 为 false 时隐藏润色按钮（例如输入框尚无文字时避免展示无效灰按钮）。 */
  optimizeVisible?: boolean;
  onOptimize: () => void;
  workspaceLabel: string;
  onWorkspace: () => void;
};

export function VoiceMobileMenu(props: Props) {
  const { open: controlledOpen, onOpenChange, disabled } = props;
  const { t } = useTranslation("chat");
  const [uncontrolledOpen, setUncontrolledOpen] = useState(false);
  const [languagesExpanded, setLanguagesExpanded] = useState(false);
  const open = controlledOpen !== undefined ? controlledOpen : uncontrolledOpen;
  const setOpen = (value: boolean) => {
    if (!value) setLanguagesExpanded(false);
    if (controlledOpen === undefined) setUncontrolledOpen(value);
    onOpenChange?.(value);
  };
  const triggerRef = useRef<HTMLButtonElement>(null);
  const choosingAction = useRef(false);
  useEffect(() => {
    if (disabled) {
      setLanguagesExpanded(false);
      if (controlledOpen === undefined) setUncontrolledOpen(false);
      onOpenChange?.(false);
    }
  }, [disabled, controlledOpen, onOpenChange]);
  useEffect(() => {
    const trigger = triggerRef.current;
    if (!open || !trigger) return;
    const observer = new ResizeObserver(() => {
      if (!trigger.getClientRects().length) {
        setLanguagesExpanded(false);
        if (controlledOpen === undefined) setUncontrolledOpen(false);
        onOpenChange?.(false);
      }
    });
    observer.observe(trigger);
    return () => observer.disconnect();
  }, [open, controlledOpen, onOpenChange]);
  const label = t("voiceSecretaryMobileOptions", { defaultValue: "Voice options" });
  const currentLanguageLabel =
    props.languages.find((item) => item.value === props.language)?.label ??
    props.languages[0]?.label ??
    "";
  const choose = (action: () => void) => {
    if (props.disabled) return;
    // Workspace and Document can open a modal. Give it a stable return target
    // and let it own focus after this popover closes.
    choosingAction.current = true;
    triggerRef.current?.focus();
    setOpen(false);
    action();
  };
  const showModeSegmented = Boolean(props.onModeChange) && props.modes.length > 1;
  const showAutoRefine = props.mode === "prompt";
  const showOptimize =
    props.mode === "prompt" && (props.optimizeVisible ?? !props.optimizeDisabled);
  const settingsDisabled = props.disabled || props.settingsLocked;

  return (
    <div
      className="voice-mobile-only"
      data-voice-menu-open={open && !props.disabled ? "true" : undefined}
    >
      <Popover
        open={open && !props.disabled}
        onOpenChange={(value) => {
          choosingAction.current = false;
          setOpen(value);
        }}
      >
        <PopoverTrigger asChild>
          <Button
            ref={triggerRef}
            variant="ghost"
            size="iconTouch"
            className="h-[44px] w-9 text-[var(--color-text-muted)] hover:text-[var(--color-text-primary)] @min-[600px]/composer:h-8 @min-[600px]/composer:w-5"
            disabled={props.disabled}
            aria-label={label}
            title={label}
          >
            <VoiceMoreIcon size={15} className="@min-[600px]/composer:hidden" aria-hidden="true" />
            <ChevronDownIcon
              size={13}
              className="hidden @min-[600px]/composer:block"
              aria-hidden="true"
            />
          </Button>
        </PopoverTrigger>
        <PopoverContent
          align="start"
          side="top"
          sideOffset={8}
          collisionPadding={12}
          className="voice-mobile-menu"
          aria-label={label}
          onCloseAutoFocus={(event) => {
            if (choosingAction.current) event.preventDefault();
          }}
        >
          {/* 1. 顶部极简 2 栏分段模式切换 */}
          {showModeSegmented ? (
            <fieldset disabled={settingsDisabled} className="mb-1.5 min-w-0">
              <legend className="sr-only">{t("voiceSecretaryModeSelector")}</legend>
              <div
                role="radiogroup"
                aria-label={t("voiceSecretaryModeSelector")}
                data-voice-mode-segmented
                className="grid gap-0.5 rounded-lg bg-black/[0.05] p-0.5 dark:bg-black/35"
                style={{ gridTemplateColumns: `repeat(${props.modes.length}, minmax(0, 1fr))` }}
              >
                {props.modes.map((mode) => {
                  const active = props.mode === mode.key;
                  return (
                    <button
                      key={mode.key}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      title={mode.description || mode.label}
                      data-voice-mode-option={mode.key}
                      onClick={() => props.onModeChange?.(mode.key)}
                      className={classNames(
                        "min-h-7 rounded-[7px] px-2 py-1 text-center text-[12.5px] leading-4 transition-colors pointer-coarse:min-h-9 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] disabled:opacity-50",
                        active
                          ? "bg-white font-medium text-[var(--color-text-primary)] shadow-[0_1px_2px_rgba(0,0,0,0.08)] ring-1 ring-black/[0.06] dark:bg-white/[0.12] dark:shadow-[0_1px_2px_rgba(0,0,0,0.45)] dark:ring-white/[0.08]"
                          : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-secondary)]",
                      )}
                    >
                      <span className="truncate">{mode.label}</span>
                    </button>
                  );
                })}
              </div>
            </fieldset>
          ) : null}

          {/* 2. 统一左文案 + 右控件区：自动润色开关（仅提示词模式）+ 识别语言 */}
          <div className="space-y-0.5">
            {showAutoRefine ? (
              <button
                type="button"
                role="switch"
                aria-checked={props.promptAutoRefine}
                disabled={settingsDisabled}
                data-voice-auto-refine-switch
                onClick={() => props.onPromptAutoRefineChange(!props.promptAutoRefine)}
                className="flex min-h-8 w-full items-center justify-between gap-3 rounded-lg px-2.5 py-1.5 text-left text-[12.5px] leading-4 text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)] pointer-coarse:min-h-10 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <span className="min-w-0 truncate">{t("voiceSecretaryPromptAutoRefine")}</span>
                <span
                  aria-hidden="true"
                  className={classNames(
                    "relative inline-flex h-[18px] w-8 shrink-0 items-center rounded-full p-0.5 transition-colors duration-150",
                    props.promptAutoRefine
                      ? "bg-[var(--color-text-primary)]"
                      : "bg-black/15 dark:bg-white/18",
                  )}
                >
                  <span
                    className={classNames(
                      "block h-3.5 w-3.5 rounded-full shadow-xs transition-transform duration-150",
                      props.promptAutoRefine
                        ? "translate-x-3.5 bg-[var(--color-bg-primary)]"
                        : "translate-x-0 bg-white dark:bg-white/80",
                    )}
                  />
                </span>
              </button>
            ) : null}

            <fieldset disabled={props.disabled || props.languageDisabled} className="min-w-0">
              <legend className="sr-only">{t("voiceSecretaryLanguage")}</legend>
              <button
                type="button"
                data-voice-language-toggle
                aria-expanded={languagesExpanded}
                onClick={() => setLanguagesExpanded((prev) => !prev)}
                className="flex min-h-8 w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[12.5px] leading-4 transition-colors hover:bg-[var(--glass-tab-bg-hover)] pointer-coarse:min-h-10 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)] disabled:opacity-50"
              >
                <span className="text-[var(--color-text-secondary)]">
                  {t("voiceSecretaryLanguage")}
                </span>
                <span className="flex min-w-0 items-center gap-1 font-medium text-[var(--color-text-primary)]">
                  <span className="truncate">{currentLanguageLabel}</span>
                  <ChevronDownIcon
                    size={12}
                    className={classNames(
                      "shrink-0 text-[var(--color-text-muted)] transition-transform duration-150",
                      languagesExpanded && "rotate-180",
                    )}
                    aria-hidden="true"
                  />
                </span>
              </button>
              <SmoothDisclosure open={languagesExpanded}>
                <div className="mt-1 grid grid-cols-2 gap-1 px-1 pb-0.5" data-voice-language-grid>
                  {props.languages.map((language) => {
                    const active = props.language === language.value;
                    return (
                      <button
                        key={language.value}
                        type="button"
                        aria-pressed={active}
                        onClick={() => choose(() => props.onLanguageChange(language.value))}
                        className={classNames(
                          "flex min-w-0 items-center justify-between gap-1 rounded-md px-2 py-1 text-left text-xs transition-colors pointer-coarse:min-h-9 focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]",
                          active
                            ? "bg-[var(--glass-tab-bg-active)] font-medium text-[var(--color-text-primary)]"
                            : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]",
                        )}
                      >
                        <span className="truncate">{language.label}</span>
                        {active ? (
                          <Check size={12} className="shrink-0" aria-hidden="true" />
                        ) : null}
                      </button>
                    );
                  })}
                </div>
              </SmoothDisclosure>
            </fieldset>
          </div>

          <hr className="mx-1.5 my-1.5 border-t border-[var(--glass-border-subtle)]/75" />

          {/* 3. 动作区：有文字才展示润色，常驻打开语音工作台 */}
          <div className="space-y-0.5">
            {showOptimize ? (
              <Button
                variant="ghost"
                className="voice-mobile-choice"
                data-voice-optimize-action
                disabled={props.optimizeDisabled}
                onClick={() => choose(props.onOptimize)}
              >
                <LcdIcon icon={Sparkles} glyph="sparkles" size={14} className="shrink-0" />
                {props.optimizeLabel}
              </Button>
            ) : null}
            <Button
              variant="ghost"
              className="voice-mobile-choice"
              data-voice-workspace-action
              onClick={() => choose(props.onWorkspace)}
            >
              <LcdIcon icon={Maximize} glyph="maximize" size={14} className="shrink-0" />
              {props.workspaceLabel}
            </Button>
          </div>
        </PopoverContent>
      </Popover>
    </div>
  );
}
