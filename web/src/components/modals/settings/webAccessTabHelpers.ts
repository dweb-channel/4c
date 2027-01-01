import type { MembershipState, RemoteAccessState } from "../../../types";
import {
  membershipOwnsReach,
  membershipPanelKind,
  membershipReachStatus,
} from "./reachMembershipModel";
import { httpUrl, isLoopbackHost, isWildcardHost } from "./webAccessReachabilityModel";

export type StatusTone = "neutral" | "good" | "warn";

export type ReachabilitySummary = { label: string; detail: string; tone: StatusTone };

export type RestartDialogState = {
  localUrl: string;
  remoteUrl: string | null;
  restartCommand: string;
  standaloneCommand: string;
};

export type WebAccessTranslate = (key: string, options?: Record<string, string>) => string;

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

export function statusChipClass(_isDark: boolean, tone: StatusTone) {
  if (tone === "good") {
    return "border-emerald-500/30 bg-emerald-500/15 text-emerald-600 dark:text-emerald-400";
  }
  if (tone === "warn") {
    return "border-amber-500/30 bg-amber-500/15 text-amber-600 dark:text-amber-400";
  }
  return "border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-secondary)]";
}

export function lcdStatusTone(tone: StatusTone) {
  return tone === "good" ? "ok" : tone === "warn" ? "warning" : undefined;
}

export function statusDotTone(tone: StatusTone): "attention" | undefined {
  return tone === "warn" ? "attention" : undefined;
}

export function resolveApplyRedirectUrl(
  remote: RemoteAccessState,
  targetLocalUrl?: string | null,
  targetRemoteUrl?: string | null,
): string {
  const configHost =
    String(remote.config?.web_host || remote.diagnostics?.web_host || "").trim() || "127.0.0.1";
  const configPort = remote.config?.web_port || remote.diagnostics?.web_port || 8848;
  const currentHost = String(window.location.hostname || "").trim();
  const publicUrl = String(
    remote.config?.web_public_url || remote.diagnostics?.web_public_url || "",
  ).trim();
  if (publicUrl) return publicUrl;
  if (!isLoopbackHost(currentHost)) {
    const usableRemoteUrl = String(targetRemoteUrl || "").trim();
    if (usableRemoteUrl && !usableRemoteUrl.includes("<your-lan-ip>")) {
      return usableRemoteUrl;
    }
    if (isWildcardHost(configHost)) {
      return httpUrl(currentHost, configPort);
    }
    if (!isLoopbackHost(configHost)) {
      return httpUrl(configHost, configPort);
    }
  }
  const usableLocalUrl = String(targetLocalUrl || "").trim();
  if (usableLocalUrl) return usableLocalUrl;
  const usableRemoteUrl = String(targetRemoteUrl || "").trim();
  if (usableRemoteUrl && !usableRemoteUrl.includes("<your-lan-ip>")) {
    return usableRemoteUrl;
  }
  return httpUrl(isLoopbackHost(configHost) ? "127.0.0.1" : configHost, configPort);
}

export function buildReachabilitySummary(params: {
  t: WebAccessTranslate;
  membership: MembershipState | null;
  membershipBusy: boolean;
  reachChecking: boolean;
  provider: "off" | "manual" | "tailscale" | "reach";
  savedProvider: string;
  remoteState: RemoteAccessState | null;
  restartRequired: boolean;
  applySupported: boolean;
  statusReason: string;
}): ReachabilitySummary {
  const {
    t,
    membership,
    membershipBusy,
    reachChecking,
    provider,
    savedProvider,
    remoteState,
    restartRequired,
    applySupported,
    statusReason,
  } = params;

  if (savedProvider === "reach" || membershipOwnsReach(membership)) {
    if (!membership) {
      return {
        label: t(
          membershipBusy ? "webAccess.reach.statusLoading" : "webAccess.reach.statusUnavailable",
        ),
        detail: t(membershipBusy ? "webAccess.reach.loading" : "webAccess.reach.loadFailed"),
        tone: "neutral",
      };
    }
    const kind = membershipPanelKind(membership);
    if (kind === "cut" || kind === "pending" || kind === "logged_out") {
      return {
        label: t(`account.status.${kind}`),
        detail: t(`webAccess.reach.${kind === "logged_out" ? "loggedOut" : kind}`),
        tone: "neutral",
      };
    }
    if (reachChecking) {
      return {
        label: t("webAccess.reach.checking"),
        detail: t("webAccess.reach.checkingHelp"),
        tone: "neutral",
      };
    }
    const state = membershipReachStatus(membership);
    return {
      label: t(`webAccess.reach.connectionStatus.${state}`),
      detail: t(`webAccess.reach.connectionHelp.${state}`),
      tone: state === "online" ? "good" : state === "off" ? "neutral" : "warn",
    };
  }
  if (!remoteState || provider === "off" || statusReason === "local_only") {
    return {
      label: t("webAccess.summary.localOnly"),
      detail: t("webAccess.summary.localOnlyHint"),
      tone: "neutral",
    };
  }
  if (restartRequired) {
    return {
      label: t("webAccess.summary.applyPending"),
      detail: applySupported
        ? t("webAccess.summary.applyPendingHint")
        : t("webAccess.summary.applyPendingHintManual"),
      tone: "warn",
    };
  }
  if (statusReason === "missing_access_token") {
    return {
      label: t("webAccess.summary.missingAccessToken"),
      detail: t("webAccess.summary.missingAccessTokenHint"),
      tone: "warn",
    };
  }
  if (statusReason === "binding_unreachable") {
    return {
      label: t("webAccess.summary.bindingUnreachable"),
      detail: t("webAccess.summary.bindingUnreachableHint"),
      tone: "warn",
    };
  }
  if (statusReason === "provider_not_authenticated") {
    return {
      label: t("webAccess.summary.providerAuthRequired"),
      detail: t("webAccess.summary.providerAuthRequiredHint"),
      tone: "warn",
    };
  }
  if (statusReason === "provider_not_installed") {
    return {
      label: t("webAccess.summary.providerNotInstalled"),
      detail: t("webAccess.summary.providerNotInstalledHint"),
      tone: "warn",
    };
  }
  if (remoteState.status === "running") {
    return {
      label: t("webAccess.summary.remoteEnabled"),
      detail:
        remoteState.endpoint ||
        t("webAccess.summary.remoteEnabledHint", {
          provider: provider === "tailscale" ? "Tailscale" : t("webAccess.providers.manual"),
        }),
      tone: "good",
    };
  }
  return {
    label: t("webAccess.summary.remoteNeedsAttention"),
    detail: t("webAccess.summary.remoteNeedsAttentionHint"),
    tone: "warn",
  };
}
