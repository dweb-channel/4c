import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { GroupMeta, RemoteAccessState, WebAccessSession } from "../../../types";
import * as api from "../../../services/api";
import { endConnectFrame } from "../../../features/connect/protocol";
import { unbindBeforeSignOut } from "../../../features/pushNotifications/subscription";
import { useMembershipController } from "./useMembershipController";
import { membershipOwnsReach } from "./reachMembershipModel";
import { useReachWebLogin } from "./useReachWebLogin";
import { useWebAccessSessionSummaries } from "./useWebAccessSessionSummaries";
import { useWebAccessTokensController } from "./useWebAccessTokensController";
import {
  httpUrl,
  inferAccessGoal,
  isLoopbackHost,
  isRemoteAccessBlockedByMissingAdminToken,
  isWildcardHost,
  keepsActiveReach,
  webApplyErrorText,
  type AccessGoal,
  type ReachabilityAction,
} from "./webAccessReachabilityModel";
import {
  buildReachabilitySummary,
  resolveApplyRedirectUrl,
  sleep,
  type RestartDialogState,
} from "./webAccessTabHelpers";

export function useWebAccessController(isActive: boolean) {
  const { t } = useTranslation("settings");
  const membershipController = useMembershipController(isActive);
  const {
    membership,
    membershipBusy,
    membershipError,
    membershipPollReady,
    reachBusy,
    reachAction,
    reachChecking,
    reachCheckExpired,
    checkReach,
    refresh: refreshMembership,
    connect: connectMembership,
    poll: pollMembership,
    startReach,
    stopReach,
  } = membershipController;
  const reachSectionRef = useRef<HTMLElement | null>(null);
  const advancedDisclosureRef = useRef<HTMLDivElement | null>(null);

  const [remoteState, setRemoteState] = useState<RemoteAccessState | null>(null);
  const remoteStateRef = useRef<RemoteAccessState | null>(null);
  const remoteMutationSeqRef = useRef(0);
  const loadSeqRef = useRef(0);
  const commitRemoteState = (next: RemoteAccessState | null, fromMutation = false) => {
    if (fromMutation) remoteMutationSeqRef.current += 1;
    remoteStateRef.current = next;
    setRemoteState(next);
  };
  const [accessTokens, setAccessTokens] = useState<api.AccessTokenEntry[]>([]);
  const [session, setSession] = useState<WebAccessSession | null>(null);
  const [groups, setGroups] = useState<GroupMeta[]>([]);

  const [busy, setBusy] = useState(false);
  const [saveBusy, setSaveBusy] = useState(false);
  const [applyBusy, setApplyBusy] = useState(false);
  const [startBusy, setStartBusy] = useState(false);
  const [stopBusy, setStopBusy] = useState(false);
  const [signOutBusy, setSignOutBusy] = useState(false);
  const [error, setError] = useState("");
  const [hint, setHint] = useState("");
  const createReachWebLogin = useReachWebLogin(setError);

  const [provider, setProvider] = useState<"off" | "manual" | "tailscale" | "reach">("off");
  const [mode, setMode] = useState("tailnet_only");
  const [webHost, setWebHost] = useState("127.0.0.1");
  const [webPort, setWebPort] = useState("8848");
  const [webPublicUrl, setWebPublicUrl] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [selectedAccessGoal, setSelectedAccessGoal] = useState<AccessGoal>("local");
  const [restartDialog, setRestartDialog] = useState<RestartDialogState | null>(null);

  const accessTokenCount = accessTokens.length;
  const hasAdminToken = accessTokens.some((item) => item.is_admin);
  const knownAccessTokenCount =
    typeof session?.access_token_count === "number" ? session.access_token_count : accessTokenCount;
  const loginActive = Boolean(session?.login_active ?? knownAccessTokenCount > 0);
  const canSignOutCurrentBrowser = Boolean(
    session?.current_browser_signed_in && session.principal_kind !== "local",
  );
  const canAccessGlobalSettings = Boolean(session?.can_access_global_settings ?? !loginActive);
  const publicAccessTokenConfigured = hasAdminToken;
  const { accessSummary, currentBrowserSummary } = useWebAccessSessionSummaries(
    knownAccessTokenCount,
    loginActive,
    session,
  );

  const reloadRef = useRef<() => Promise<void>>(async () => {});
  const tokens = useWebAccessTokensController({
    t,
    session,
    setSession,
    hasAdminToken,
    knownAccessTokenCount,
    canAccessGlobalSettings,
    setError,
    reload: () => reloadRef.current(),
  });

  const pushHint = useCallback((value: string) => {
    setHint(value);
    window.setTimeout(() => setHint(""), 1800);
  }, []);

  const closeRestartDialog = useCallback(() => {
    setRestartDialog(null);
  }, []);

  const load = async () => {
    if (!isActive) return;
    const seq = ++loadSeqRef.current;
    const remoteMutationAtStart = remoteMutationSeqRef.current;
    const isCurrentLoad = () => loadSeqRef.current === seq;
    setBusy(true);
    setError("");
    try {
      const sessionResp = await api.fetchWebAccessSession();
      if (!isCurrentLoad()) return;
      let sessionState: WebAccessSession | null = null;
      if (sessionResp.ok && sessionResp.result?.web_access_session) {
        sessionState = sessionResp.result.web_access_session;
        setSession(sessionState);
      } else {
        setError(sessionResp.error?.message || t("webAccess.loadFailed"));
        return;
      }
      if (sessionState.bootstrap_required) {
        setAccessTokens([]);
        setGroups([]);
        tokens.clearTokenSelectionState();
        return;
      }
      const [remoteResp, groupsResp] = await Promise.all([
        api.fetchRemoteAccessState(),
        api.fetchGroups(),
      ]);
      if (!isCurrentLoad()) return;
      if (
        remoteResp.ok &&
        remoteResp.result?.remote_access &&
        remoteMutationSeqRef.current === remoteMutationAtStart
      ) {
        const state = remoteResp.result.remote_access;
        const prevRemote = remoteStateRef.current;
        commitRemoteState(state);
        // Status refreshes must not replace a pending access configuration.
        const sync = <T>(current: T, previous: T, next: T): T =>
          !prevRemote || Object.is(current, previous) ? next : current;
        setProvider((current) =>
          sync(
            current,
            (prevRemote?.provider as "off" | "manual" | "tailscale" | "reach") || "off",
            (state.provider as "off" | "manual" | "tailscale" | "reach") || "off",
          ),
        );
        setMode((current) =>
          sync(
            current,
            String(prevRemote?.mode || "tailnet_only"),
            String(state.mode || "tailnet_only"),
          ),
        );
        setWebHost((current) =>
          sync(
            current,
            String(
              prevRemote?.config?.web_host || prevRemote?.diagnostics?.web_host || "127.0.0.1",
            ),
            String(state.config?.web_host || state.diagnostics?.web_host || "127.0.0.1"),
          ),
        );
        setWebPort((current) =>
          sync(
            current,
            String(prevRemote?.config?.web_port || prevRemote?.diagnostics?.web_port || 8848),
            String(state.config?.web_port || state.diagnostics?.web_port || 8848),
          ),
        );
        setWebPublicUrl((current) =>
          sync(
            current,
            String(
              prevRemote?.config?.web_public_url || prevRemote?.diagnostics?.web_public_url || "",
            ),
            String(state.config?.web_public_url || state.diagnostics?.web_public_url || ""),
          ),
        );
      } else if (!remoteResp.ok && remoteMutationSeqRef.current === remoteMutationAtStart) {
        setError(remoteResp.error?.message || t("webAccess.loadFailed"));
      }
      if (groupsResp.ok && groupsResp.result?.groups) {
        setGroups(groupsResp.result.groups);
      }
      const canAccessGlobal = Boolean(
        sessionState?.can_access_global_settings ?? !(sessionState?.login_active ?? false),
      );
      if (canAccessGlobal && !sessionState?.bootstrap_required) {
        const tokensResp = await api.fetchAccessTokens();
        if (!isCurrentLoad()) return;
        if (tokensResp.ok && tokensResp.result?.access_tokens) {
          setAccessTokens(tokensResp.result.access_tokens);
        } else if (!tokensResp.ok) {
          setError(tokensResp.error?.message || t("webAccess.loadFailed"));
        }
      } else {
        setAccessTokens([]);
        tokens.clearTokenSelectionState();
      }
    } catch {
      if (isCurrentLoad()) setError(t("webAccess.loadFailed"));
    } finally {
      if (isCurrentLoad()) setBusy(false);
    }
  };
  reloadRef.current = load;

  useEffect(() => {
    void load();
    return () => {
      loadSeqRef.current += 1;
      setBusy(false);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive]);

  const restartRequired = Boolean(remoteState?.restart_required);
  const applySupported = Boolean(
    remoteState?.apply_supported ?? remoteState?.diagnostics?.apply_supported,
  );
  const desiredLocalUrl = String(
    remoteState?.diagnostics?.desired_local_url || httpUrl("127.0.0.1", webPort),
  );
  const desiredRemoteUrl = remoteState?.diagnostics?.desired_remote_url || null;
  const liveBindingHost = remoteState?.diagnostics?.live_runtime_host || null;
  const liveBindingPort = remoteState?.diagnostics?.live_runtime_port || null;
  const liveBindingLabel =
    liveBindingHost && liveBindingPort ? `${liveBindingHost}:${liveBindingPort}` : null;
  const liveLocalUrl = remoteState?.diagnostics?.live_local_url || null;
  const liveRemoteUrl = remoteState?.diagnostics?.live_remote_url || null;
  const liveRuntimePresent = Boolean(remoteState?.diagnostics?.live_runtime_present);
  const lastApplyError = remoteState?.diagnostics?.last_apply_error || null;
  const statusReason = String(remoteState?.status_reason || "");
  const runningInWsl = Boolean(remoteState?.diagnostics?.running_in_wsl);
  const savedProvider = String(remoteState?.provider || "off");
  const savedMode = String(remoteState?.mode || "tailnet_only");
  const savedRequireAccessToken = Boolean(remoteState?.require_access_token ?? true);
  const savedWebHost = String(
    remoteState?.config?.web_host || remoteState?.diagnostics?.web_host || "127.0.0.1",
  );
  const savedWebPort = String(
    remoteState?.config?.web_port || remoteState?.diagnostics?.web_port || 8848,
  );
  const savedWebPublicUrl = String(
    remoteState?.config?.web_public_url || remoteState?.diagnostics?.web_public_url || "",
  );

  const reachOwned = membership
    ? membershipOwnsReach(membership)
    : remoteState?.provider === "reach" && remoteState.enabled;

  const reachabilitySummary = useMemo(
    () =>
      buildReachabilitySummary({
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
      }),
    [
      applySupported,
      membership,
      membershipBusy,
      reachChecking,
      provider,
      remoteState,
      restartRequired,
      savedProvider,
      statusReason,
      t,
    ],
  );

  const accessGoal = selectedAccessGoal;
  const remoteMethodValue: "manual" | "tailscale" =
    provider === "tailscale" ? "tailscale" : "manual";
  const savedAccessGoal = useMemo<AccessGoal>(
    () => inferAccessGoal(savedProvider, savedWebHost, savedWebPublicUrl),
    [savedProvider, savedWebHost, savedWebPublicUrl],
  );

  const exposureClass = useMemo<"local" | "private" | "public">(() => {
    if (webPublicUrl.trim()) return "public";
    if (isLoopbackHost(webHost)) return "local";
    return "private";
  }, [webHost, webPublicUrl]);

  const effectiveRequireAccessToken = exposureClass !== "local";
  const isTailscaleProvider = accessGoal === "lan" && provider === "tailscale";
  const reachabilityDirty = useMemo(() => {
    if (!remoteState) return false;
    return (
      provider !== savedProvider ||
      mode !== savedMode ||
      (accessGoal !== "local" && !savedRequireAccessToken) ||
      webHost.trim() !== savedWebHost.trim() ||
      webPort.trim() !== savedWebPort.trim() ||
      webPublicUrl.trim() !== savedWebPublicUrl.trim()
    );
  }, [
    accessGoal,
    mode,
    provider,
    remoteState,
    savedMode,
    savedProvider,
    savedRequireAccessToken,
    savedWebHost,
    savedWebPort,
    savedWebPublicUrl,
    webHost,
    webPort,
    webPublicUrl,
  ]);
  const primaryReachabilityAction: ReachabilityAction = reachabilityDirty
    ? "save"
    : restartRequired && applySupported
      ? "apply"
      : "idle";
  const draftRemoteAccessBlocked = isRemoteAccessBlockedByMissingAdminToken(
    accessGoal,
    hasAdminToken,
  );
  const savedRemoteAccessBlocked = isRemoteAccessBlockedByMissingAdminToken(
    savedAccessGoal,
    hasAdminToken,
  );
  const actionHintKey = isTailscaleProvider
    ? "webAccess.actionHintTailscale"
    : statusReason === "missing_access_token"
      ? "webAccess.actionHintMissingAccessToken"
      : restartRequired
        ? applySupported
          ? "webAccess.actionHintApplyReady"
          : "webAccess.actionHintManualRestart"
        : "webAccess.actionHintManual";

  useEffect(() => {
    if (provider === "tailscale" || Boolean(lastApplyError)) {
      setShowAdvanced(true);
    }
  }, [lastApplyError, provider]);

  const previousSavedAccessGoal = useRef<AccessGoal | null>(null);
  useEffect(() => {
    if (!remoteState) return;
    const previous = previousSavedAccessGoal.current;
    // The goal is part of the connection draft, not a live status indicator.
    setSelectedAccessGoal((current) =>
      previous === null || current === previous ? savedAccessGoal : current,
    );
    previousSavedAccessGoal.current = savedAccessGoal;
  }, [remoteState, savedAccessGoal]);

  const revealAdvancedDisclosure = useCallback(() => {
    window.setTimeout(() => {
      advancedDisclosureRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
    }, 30);
  }, []);

  const toggleAdvanced = useCallback(() => {
    setShowAdvanced((prev) => {
      const next = !prev;
      if (next) {
        revealAdvancedDisclosure();
      }
      return next;
    });
  }, [revealAdvancedDisclosure]);

  const applyAccessGoal = useCallback(
    (goal: AccessGoal) => {
      setSelectedAccessGoal(goal);
      setMode("tailnet_only");
      if (goal === "local") {
        setProvider("off");
        setWebHost("127.0.0.1");
        setWebPublicUrl("");
        return;
      }
      if (goal === "lan") {
        setProvider(provider === "tailscale" ? "tailscale" : "manual");
        setWebHost("0.0.0.0");
        setWebPublicUrl("");
        return;
      }
      setProvider("manual");
      setWebHost("127.0.0.1");
    },
    [provider],
  );

  const handleWebPublicUrlChange = useCallback((nextValue: string) => {
    setWebPublicUrl(nextValue);
    if (nextValue.trim()) {
      setSelectedAccessGoal("public");
    }
  }, []);

  const handleWebHostChange = useCallback(
    (nextHost: string) => {
      setWebHost(nextHost);
      if (selectedAccessGoal !== "public" && !webPublicUrl.trim()) {
        setSelectedAccessGoal(
          provider === "tailscale" ? "lan" : isLoopbackHost(nextHost) ? "local" : "lan",
        );
      }
    },
    [provider, selectedAccessGoal, webPublicUrl],
  );

  const handleSignOut = async () => {
    setError("");
    setSignOutBusy(true);
    try {
      // While still signed in: the server stops notifying this browser for it.
      await unbindBeforeSignOut();
      const resp = await api.logoutWebAccess();
      if (!resp.ok) {
        setError(resp.error?.message || t("webAccess.loadFailed"));
        return;
      }
    } catch {
      setError(t("webAccess.loadFailed"));
      return;
    } finally {
      api.setForceTokenLogin();
      api.clearAuthToken();
      document.cookie = "cccc_access_token=; path=/; max-age=0";
    }
    setSession((prev) =>
      prev
        ? {
            ...prev,
            current_browser_signed_in: false,
            principal_kind: "anonymous",
            user_id: "",
            is_admin: false,
            allowed_groups: [],
            can_access_global_settings: false,
          }
        : prev,
    );
    pushHint(t("webAccess.signOutSuccess"));
    if (endConnectFrame()) return;
    window.setTimeout(() => {
      window.location.replace(
        window.location.pathname + window.location.search + window.location.hash,
      );
    }, 60);
  };

  const handleSaveReachability = async () => {
    if (draftRemoteAccessBlocked) {
      setError(t("webAccess.remoteAdminTokenRequiredHint"));
      return;
    }
    setSaveBusy(true);
    setError("");
    try {
      const parsedPort = Number.parseInt(webPort, 10);
      if (!Number.isFinite(parsedPort) || parsedPort <= 0 || parsedPort > 65535) {
        setError(t("webAccess.invalidPort"));
        return;
      }
      const trimmedHost = webHost.trim();
      const trimmedPublicUrl = webPublicUrl.trim();
      const keepReach = keepsActiveReach({
        savedProvider,
        draftProvider: provider,
        goal: selectedAccessGoal,
        savedMode,
        draftMode: mode,
        savedHost: savedWebHost,
        draftHost: trimmedHost,
        savedPort: savedWebPort,
        draftPort: String(parsedPort),
        savedPublicUrl: savedWebPublicUrl,
        draftPublicUrl: trimmedPublicUrl,
      });
      if (selectedAccessGoal === "public" && !trimmedPublicUrl && !keepReach) {
        setError(t("webAccess.publicUrlRequired"));
        return;
      }
      if (savedProvider === "reach" && !keepReach) {
        if (!(await stopReach())) return;
      }
      const effectiveProvider =
        selectedAccessGoal === "local"
          ? "off"
          : selectedAccessGoal === "public"
            ? "manual"
            : remoteMethodValue;
      if (
        effectiveProvider === "off" &&
        (!isLoopbackHost(trimmedHost) || Boolean(trimmedPublicUrl))
      ) {
        setError(t("webAccess.offProviderConflict"));
        return;
      }
      const manualEnabled =
        effectiveProvider === "manual" &&
        (!isLoopbackHost(trimmedHost) || Boolean(trimmedPublicUrl));
      const resp = await api.updateRemoteAccessConfig(
        keepReach
          ? { mode, requireAccessToken: true, webHost, webPort: parsedPort }
          : {
              provider: effectiveProvider,
              mode,
              enabled:
                effectiveProvider === "manual"
                  ? manualEnabled
                  : effectiveProvider === "off"
                    ? false
                    : undefined,
              requireAccessToken: true,
              webHost,
              webPort: parsedPort,
              webPublicUrl,
            },
      );
      if (!resp.ok || !resp.result?.remote_access) {
        setError(resp.error?.message || t("webAccess.saveFailed"));
        return;
      }
      commitRemoteState(resp.result.remote_access, true);
      if (resp.result.remote_access.restart_required) {
        if (resp.result.remote_access.apply_supported) {
          pushHint(t("webAccess.applyReady"));
        } else {
          const effectiveHost = String(
            resp.result.remote_access.config?.web_host || trimmedHost || "127.0.0.1",
          );
          const effectivePort = String(resp.result.remote_access.config?.web_port || parsedPort);
          setRestartDialog({
            localUrl: httpUrl("127.0.0.1", effectivePort),
            remoteUrl: isLoopbackHost(effectiveHost)
              ? null
              : httpUrl(
                  isWildcardHost(effectiveHost) ? "<your-lan-ip>" : effectiveHost,
                  effectivePort,
                ),
            restartCommand: "cccc",
            standaloneCommand: "cccc web",
          });
          pushHint(t("webAccess.restartRequired"));
        }
      } else {
        pushHint(t("common:saved"));
      }
    } catch {
      setError(t("webAccess.saveFailed"));
    } finally {
      setSaveBusy(false);
    }
  };

  const handleApplyReachability = async () => {
    if (savedRemoteAccessBlocked) {
      setError(t("webAccess.remoteAdminTokenRequiredHint"));
      return;
    }
    setApplyBusy(true);
    setError("");
    try {
      const resp = await api.applyRemoteAccess();
      if (!resp.ok || !resp.result?.remote_access) {
        setError(webApplyErrorText(t, resp.error));
        return;
      }
      commitRemoteState(resp.result.remote_access, true);
      if (!resp.result.accepted) {
        pushHint(t("webAccess.applyNotNeeded"));
        return;
      }
      pushHint(t("webAccess.applying"));
      if (endConnectFrame()) return;
      const targetUrl = resolveApplyRedirectUrl(
        resp.result.remote_access,
        resp.result.target_local_url || desiredLocalUrl,
        resp.result.target_remote_url || desiredRemoteUrl,
      );
      let targetOrigin = "";
      try {
        targetOrigin = targetUrl ? new URL(targetUrl).origin : "";
      } catch {
        targetOrigin = "";
      }
      const sameOrigin = Boolean(targetOrigin) && targetOrigin === window.location.origin;
      if (!sameOrigin && targetUrl) {
        window.setTimeout(() => {
          window.location.replace(targetUrl);
        }, 1500);
        return;
      }
      for (let attempt = 0; attempt < 30; attempt += 1) {
        await sleep(400);
        const ping = await api.fetchPing();
        if (ping.ok) {
          window.location.reload();
          return;
        }
      }
      window.location.reload();
    } catch {
      setError(t("webAccess.applyFailed"));
    } finally {
      setApplyBusy(false);
    }
  };

  const handleStart = async () => {
    setStartBusy(true);
    setError("");
    try {
      const resp = await api.startRemoteAccess();
      if (!resp.ok || !resp.result?.remote_access) {
        setError(resp.error?.message || t("webAccess.startFailed"));
        return;
      }
      commitRemoteState(resp.result.remote_access, true);
      pushHint(t("webAccess.started"));
    } catch {
      setError(t("webAccess.startFailed"));
    } finally {
      setStartBusy(false);
    }
  };

  const handleStop = async () => {
    setStopBusy(true);
    setError("");
    try {
      const resp = await api.stopRemoteAccess();
      if (!resp.ok || !resp.result?.remote_access) {
        setError(resp.error?.message || t("webAccess.stopFailed"));
        return;
      }
      commitRemoteState(resp.result.remote_access, true);
      pushHint(t("webAccess.stopped"));
    } catch {
      setError(t("webAccess.stopFailed"));
    } finally {
      setStopBusy(false);
    }
  };

  return {
    t,
    reachSectionRef,
    advancedDisclosureRef,
    membership,
    membershipBusy,
    membershipError,
    membershipPollReady,
    reachBusy,
    reachAction,
    reachChecking,
    reachCheckExpired,
    checkReach,
    refreshMembership,
    connectMembership,
    pollMembership,
    startReach,
    stopReach,
    createReachWebLogin,
    remoteState,
    accessTokens,
    session,
    groups,
    busy,
    saveBusy,
    applyBusy,
    startBusy,
    stopBusy,
    signOutBusy,
    error,
    hint,
    setError,
    pushHint,
    provider,
    setProvider,
    webHost,
    webPort,
    setWebPort,
    webPublicUrl,
    showAdvanced,
    toggleAdvanced,
    restartDialog,
    hasAdminToken,
    knownAccessTokenCount,
    loginActive,
    canSignOutCurrentBrowser,
    canAccessGlobalSettings,
    publicAccessTokenConfigured,
    accessSummary,
    currentBrowserSummary,
    reachOwned,
    reachabilitySummary,
    accessGoal,
    remoteMethodValue,
    savedAccessGoal,
    exposureClass,
    effectiveRequireAccessToken,
    isTailscaleProvider,
    primaryReachabilityAction,
    actionHintKey,
    restartRequired,
    desiredLocalUrl,
    desiredRemoteUrl,
    liveBindingLabel,
    liveLocalUrl,
    liveRemoteUrl,
    liveRuntimePresent,
    lastApplyError,
    runningInWsl,
    savedWebHost,
    savedWebPort,
    load,
    closeRestartDialog,
    applyAccessGoal,
    handleWebPublicUrlChange,
    handleWebHostChange,
    handleSignOut,
    handleSaveReachability,
    handleApplyReachability,
    handleStart,
    handleStop,
    ...tokens,
  };
}
