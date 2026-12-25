import { useTranslation } from "react-i18next";
import { EditIcon, PlayIcon, PlusIcon, RefreshIcon, StopIcon } from "../../components/Icons";
import { HeaderStatusMenu } from "../../components/layout/HeaderStatusMenu";
import type { GroupMenuActionItem } from "../../components/layout/useGroupMenu";
import { Switch } from "../../components/ui/switch";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { GROUP_STATUS_LABEL_KEYS, type GroupStatus } from "../../utils/groupStatus";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { chetLifecycleHeld, type ChetLifecycle } from "./chetLifecycle";
import { useChetName, useChetScope } from "./chetScope";
import { useChetRestart } from "./useChetRestart";
import type { ChetConversation } from "./useChetConversation";

type Props = { controller: CodexVoiceSessionController; chet: ChetConversation };

export function ChetUnattendedSwitch() {
  const { t } = useTranslation("modals");
  const unattended = useUnattendedStore((state) => state.unattended);
  const unattendedSaving = useUnattendedStore((state) => state.saving);
  const unattendedError = useUnattendedStore((state) => state.error);
  const setUnattended = useUnattendedStore((state) => state.setEnabled);
  return (
    <label
      className="flex shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap text-xs text-[var(--color-text-secondary)] sm:gap-2"
      title={
        unattendedError
          ? t("modals:chet.unattendedFailed", { error: unattendedError })
          : t("modals:chet.unattendedHint")
      }
      data-unattended={unattended?.enabled ? "on" : "off"}
    >
      <span className={unattendedError ? "text-rose-500" : undefined}>
        {t("modals:chet.unattended")}
      </span>
      <Switch
        checked={Boolean(unattended?.enabled)}
        disabled={!unattended || unattendedSaving}
        onChange={(event) => void setUnattended(event.target.checked)}
        aria-label={t("modals:chet.unattended")}
      />
    </label>
  );
}

function chetLifecycleToGroupStatus(
  lifecycle: ChetLifecycle,
  settledLifecycle: ChetLifecycle | null,
): GroupStatus {
  const shown = chetLifecycleHeld(lifecycle) ? (settledLifecycle ?? lifecycle) : lifecycle;
  switch (shown) {
    case "running":
      return { key: "run" };
    case "stopped":
      return { key: "stop" };
    case "not_started":
      return { key: "offline" };
    case "stop_pending":
    case "paused_busy":
      return { key: "paused" };
    default:
      return { key: "unknown" };
  }
}

/**
 * Chet header status pill and run-control menu, reusing the exact same HeaderStatusMenu
 * primitive as Group headers so both surfaces share status indicators, menu layout, and
 * keyboard interactions.
 */
export function ChetHeadActions({ controller, chet, onEdit }: Props & { onEdit?: () => void }) {
  const name = useChetName();
  const further = useChetScope();
  const { t } = useTranslation(["layout", "modals", "actors"]);
  const restart = useChetRestart(controller, chet);

  const held = chetLifecycleHeld(chet.lifecycle);
  const shown = held ? (chet.settledLifecycle ?? chet.lifecycle) : chet.lifecycle;
  const startingNew = Boolean(controller.startingNewAnalyst);
  const inFlight = chet.lifecycleAction !== null || startingNew;
  const busy = inFlight || held;

  const status = chetLifecycleToGroupStatus(chet.lifecycle, chet.settledLifecycle);
  const transitionLabel =
    chet.lifecycleAction === "start"
      ? t("actors:launching")
      : chet.lifecycleAction === "stop"
        ? t("modals:codexVoicePhase.stopping")
        : chet.lifecycleAction === "restart"
          ? t("modals:chet.restarting")
          : startingNew
            ? t("modals:chet.startingNewSession")
            : undefined;
  const stateWord = transitionLabel ?? t(`layout:${GROUP_STATUS_LABEL_KEYS[status.key]}`);
  const controlLabel = t("layout:groupRun.control", { group: name, state: stateWord });

  const callHint = controller.isEngaged ? t("modals:chet.callHoldsChet") : undefined;
  const newHint = chet.status?.restart_required
    ? t("modals:chet.edit.restartRequired")
    : (callHint ?? (controller.analystWorking ? t("modals:chet.newSessionWorking") : undefined));

  const actions: GroupMenuActionItem[] = [];
  if (onEdit) {
    actions.push({
      label: t("modals:chet.edit.menu"),
      itemKey: "edit",
      icon: <EditIcon size={15} />,
      section: "run",
      onClick: onEdit,
    });
  }
  if (shown === "stopped" || shown === "not_started") {
    actions.push({
      label: t("actors:launch"),
      itemKey: "start",
      icon: <PlayIcon size={15} />,
      disabled: busy,
      section: "run",
      onClick: () => void chet.startChet(),
    });
  } else if (shown === "stop_pending") {
    actions.push({
      label: t("modals:chet.lifecycle.retryStop"),
      itemKey: "stop",
      icon: <StopIcon size={15} />,
      disabled: busy,
      tone: "danger",
      section: "stop",
      onClick: () => void chet.stopChet(),
    });
  } else if (shown === "running") {
    if (controller.analyst) {
      actions.push({
        label: t("actors:newSession"),
        itemKey: "new-session",
        icon: <PlusIcon size={15} />,
        disabled:
          busy ||
          controller.isEngaged ||
          controller.analystWorking ||
          Boolean(chet.status?.restart_required),
        title: newHint,
        section: "run",
        onClick: () => {
          if (window.confirm(t("modals:codexVoiceNewAnalystConfirm"))) {
            void controller.startNewAnalyst();
          }
        },
      });
    }
    if (chet.status?.generation) {
      actions.push({
        label: t("actors:relaunch"),
        itemKey: "restart",
        icon: <RefreshIcon size={15} />,
        disabled: busy || controller.isEngaged,
        title: callHint,
        section: "run",
        onClick: restart,
      });
    }
    actions.push({
      label: t("modals:chet.lifecycle.stop", { name }),
      itemKey: "stop",
      icon: <StopIcon size={15} />,
      disabled: busy,
      tone: "danger",
      section: "stop",
      onClick: () => void chet.stopChet(),
    });
  }

  return (
    <HeaderStatusMenu
      controlId={further ? `chet:${further.id}` : "chet:default"}
      status={status}
      menuLabel={controlLabel}
      triggerLabel={controlLabel}
      labelOverride={transitionLabel}
      busy={busy}
      actions={actions}
    />
  );
}
