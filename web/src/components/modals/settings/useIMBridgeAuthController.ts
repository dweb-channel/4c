import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { IMPlatform, IMStatus } from "../../../types";
import * as api from "../../../services/api";
import { copyTextToClipboard } from "../../../utils/copy";
import { imRevokeKey, revokeIMChatAuthorization } from "./imBridgeRevoke";

const IM_PENDING_AUTO_REFRESH_MS = 12000;

interface UseIMBridgeAuthControllerParams {
  groupId?: string;
  imStatus: IMStatus | null;
  imPlatform: IMPlatform;
  weixinLoggedIn: boolean;
  usesAutomaticAuthorization: boolean;
  subscriptionGuide: (platform: string) => string;
}

export function useIMBridgeAuthController({
  groupId,
  imStatus,
  imPlatform,
  weixinLoggedIn,
  usesAutomaticAuthorization,
  subscriptionGuide,
}: UseIMBridgeAuthControllerParams) {
  const { t } = useTranslation("settings");
  const [authChats, setAuthChats] = useState<api.IMAuthorizedChat[]>([]);
  const [authLoading, setAuthLoading] = useState(false);
  const [authError, setAuthError] = useState("");
  const [authInfo, setAuthInfo] = useState("");
  const [revoking, setRevoking] = useState<string | null>(null);
  const [pausing, setPausing] = useState<string | null>(null);
  const [routing, setRouting] = useState<string | null>(null);
  // The saved answer until the next status read reports it; null follows the status.
  const [chatManagementOverride, setChatManagementOverride] = useState<boolean | null>(null);
  const [chatManagementSaving, setChatManagementSaving] = useState(false);
  const [pendingRequests, setPendingRequests] = useState<api.IMPendingRequest[]>([]);
  const [pendingLoading, setPendingLoading] = useState(false);
  const [pendingError, setPendingError] = useState("");
  const [pendingActionKey, setPendingActionKey] = useState<string | null>(null);
  const [showBindInput, setShowBindInput] = useState(false);
  const [bindKey, setBindKey] = useState("");
  const [binding, setBinding] = useState(false);

  const weixinAuthorizedChatCount = authChats.filter(
    (chat) =>
      String(chat.platform || "")
        .trim()
        .toLowerCase() === "weixin",
  ).length;

  const loadAuthorizedChats = useCallback(async () => {
    if (!groupId) return;
    setAuthLoading(true);
    setAuthError("");
    try {
      const resp = await api.fetchIMAuthorized(groupId);
      if (resp.ok) {
        setAuthChats(resp.result?.authorized ?? []);
      } else {
        setAuthError(resp.error?.message || t("imBridge.loadAuthorizedFailed"));
      }
    } catch {
      setAuthError(t("imBridge.loadAuthorizedFailed"));
    } finally {
      setAuthLoading(false);
    }
  }, [groupId, t]);

  const loadPendingRequests = useCallback(
    async (opts?: { silent?: boolean }) => {
      if (!groupId) return;
      const silent = !!opts?.silent;
      if (!silent) {
        setPendingLoading(true);
        setPendingError("");
      }
      try {
        const resp = await api.fetchIMPending(groupId);
        if (resp.ok) {
          setPendingRequests(resp.result?.pending ?? []);
        } else if (!silent) {
          setPendingError(resp.error?.message || t("imBridge.loadPendingFailed"));
        }
      } catch {
        if (!silent) {
          setPendingError(t("imBridge.loadPendingFailed"));
        }
      } finally {
        if (!silent) {
          setPendingLoading(false);
        }
      }
    },
    [groupId, t],
  );

  const loadIMAuthState = useCallback(async () => {
    if (usesAutomaticAuthorization) {
      await loadAuthorizedChats();
      return;
    }
    await Promise.all([loadAuthorizedChats(), loadPendingRequests()]);
  }, [loadAuthorizedChats, loadPendingRequests, usesAutomaticAuthorization]);

  useEffect(() => {
    if (imStatus?.configured) {
      void loadIMAuthState();
    }
  }, [imStatus?.configured, loadIMAuthState, weixinLoggedIn]);

  useEffect(() => {
    if (!imStatus?.configured || usesAutomaticAuthorization) return;
    const timer = window.setInterval(() => {
      if (typeof document !== "undefined" && document.visibilityState === "hidden") {
        return;
      }
      void loadPendingRequests({ silent: true });
    }, IM_PENDING_AUTO_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [imStatus?.configured, loadPendingRequests, usesAutomaticAuthorization]);

  const handleRevoke = async (chatId: string, threadId: number | string) => {
    if (!groupId) return;
    const key = imRevokeKey(chatId, threadId);
    setRevoking(key);
    setAuthError("");
    setAuthInfo("");
    try {
      const error = await revokeIMChatAuthorization({
        request: () => api.revokeIMChat(groupId, chatId, threadId),
        refresh: loadIMAuthState,
        fallbackError: t("imBridge.revokeError", "Failed to revoke chat authorization."),
      });
      if (error) setAuthError(error);
    } finally {
      setRevoking(null);
    }
  };

  const handleApprovePending = async (request: api.IMPendingRequest) => {
    if (!groupId) return;
    setPendingActionKey(`approve:${request.key}`);
    setPendingError("");
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.bindIMChat(groupId, request.key);
      if (resp.ok) {
        setAuthInfo(t("imBridge.pendingApproveSuccess", "Request approved and chat bound."));
      } else {
        const code = resp.error?.code;
        setPendingError(
          code === "invalid_key"
            ? t("imBridge.bindError", "Key does not exist or has expired")
            : resp.error?.message ||
                t("imBridge.pendingApproveError", "Failed to approve request."),
        );
      }
      await loadIMAuthState();
    } catch {
      setPendingError(t("imBridge.pendingApproveError", "Failed to approve request."));
      await loadPendingRequests();
    } finally {
      setPendingActionKey(null);
    }
  };

  const handleRejectPending = async (request: api.IMPendingRequest) => {
    if (!groupId) return;
    setPendingActionKey(`reject:${request.key}`);
    setPendingError("");
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.rejectIMPending(groupId, request.key);
      if (resp.ok) {
        setAuthInfo(t("imBridge.pendingRejectSuccess", "Pending request rejected."));
      } else {
        setPendingError(
          resp.error?.message || t("imBridge.pendingRejectError", "Failed to reject request."),
        );
      }
      await loadPendingRequests();
    } catch {
      setPendingError(t("imBridge.pendingRejectError", "Failed to reject request."));
    } finally {
      setPendingActionKey(null);
    }
  };

  const handleSetVerbose = async (chatId: string, threadId: number | string, verbose: boolean) => {
    if (!groupId) return;
    try {
      const resp = await api.setIMVerbose(groupId, chatId, verbose, threadId);
      if (resp.ok) {
        setAuthChats((prev) =>
          prev.map((c) =>
            c.chat_id === chatId && c.thread_id === threadId ? { ...c, verbose } : c,
          ),
        );
      }
    } catch (error) {
      setAuthError(error instanceof Error ? error.message : "Failed to update verbose mode.");
    }
  };

  const handleSetRoute = async (
    chatId: string,
    threadId: number | string,
    route: api.IMChatRoute,
  ) => {
    if (!groupId) return;
    const key = imRevokeKey(chatId, threadId);
    setRouting(key);
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.setIMRoute(groupId, chatId, route, threadId);
      if (resp.ok) {
        const saved = resp.result.route;
        setAuthChats((prev) =>
          prev.map((c) =>
            c.chat_id === chatId && c.thread_id === threadId ? { ...c, route: saved } : c,
          ),
        );
      } else if (resp.error?.code === "route_requires_direct_chat") {
        setAuthError(
          t(
            "imBridge.routeRequiresDirectChat",
            "Only direct chats can be routed to Chet. Group chats stay in this Group.",
          ),
        );
      } else {
        setAuthError(
          resp.error?.message || t("imBridge.routeUpdateFailed", "Failed to update chat routing."),
        );
      }
    } catch (error) {
      setAuthError(
        error instanceof Error
          ? error.message
          : t("imBridge.routeUpdateFailed", "Failed to update chat routing."),
      );
    } finally {
      setRouting(null);
    }
  };

  const handleSetPaused = async (chatId: string, threadId: number | string, paused: boolean) => {
    if (!groupId) return;
    const key = imRevokeKey(chatId, threadId);
    setPausing(key);
    try {
      const resp = await api.setIMPaused(groupId, chatId, paused, threadId);
      if (resp.ok) {
        const saved = resp.result.paused;
        setAuthChats((prev) =>
          prev.map((c) =>
            c.chat_id === chatId && c.thread_id === threadId ? { ...c, paused: saved } : c,
          ),
        );
      } else {
        setAuthError(
          resp.error?.message || t("imBridge.pauseFailed", "Couldn't pause or resume this chat."),
        );
      }
    } catch (error) {
      setAuthError(
        error instanceof Error
          ? error.message
          : t("imBridge.pauseFailed", "Couldn't pause or resume this chat."),
      );
    } finally {
      setPausing(null);
    }
  };

  // Only a status read for this Group counts; the tab is remounted for each Group.
  const statusAllowsChatManagement =
    imStatus && imStatus.group_id === groupId ? imStatus.allow_chat_management : undefined;
  const allowChatManagement = chatManagementOverride ?? statusAllowsChatManagement ?? true;

  useEffect(() => {
    setChatManagementOverride(null);
  }, [statusAllowsChatManagement]);

  const handleSetChatManagement = async (allowed: boolean) => {
    if (!groupId) return;
    setChatManagementSaving(true);
    try {
      const resp = await api.setIMChatManagement(groupId, allowed);
      if (resp.ok) {
        setChatManagementOverride(resp.result.allow_chat_management);
      } else {
        setAuthError(
          resp.error?.message ||
            t("imBridge.chatManagementSaveFailed", "Couldn't save this setting."),
        );
      }
    } catch (error) {
      setAuthError(
        error instanceof Error
          ? error.message
          : t("imBridge.chatManagementSaveFailed", "Couldn't save this setting."),
      );
    } finally {
      setChatManagementSaving(false);
    }
  };

  const handleRequestKey = async () => {
    setAuthError("");
    setPendingError("");
    const copied = await copyTextToClipboard("/subscribe");
    const instructions = t("imBridge.requestHint", {
      guide: subscriptionGuide(imStatus?.platform || imPlatform),
      bind: t("imBridge.bind"),
    });
    setAuthInfo(copied ? t("imBridge.requestCopied", { instructions }) : instructions);
  };

  const toggleBindInput = () => {
    setShowBindInput((v) => !v);
    setBindKey("");
    setAuthError("");
    setAuthInfo("");
  };

  const closeBindInput = () => {
    setShowBindInput(false);
    setBindKey("");
    setAuthError("");
    setAuthInfo("");
  };

  const handleBindChat = async () => {
    if (!groupId || !bindKey.trim()) return;
    setBinding(true);
    setAuthError("");
    setAuthInfo("");
    try {
      const resp = await api.bindIMChat(groupId, bindKey.trim());
      if (resp.ok) {
        setShowBindInput(false);
        setBindKey("");
        setAuthInfo(t("imBridge.bindSuccess", "Chat bound successfully."));
        await loadIMAuthState();
      } else {
        const code = resp.error?.code;
        setAuthError(
          code === "invalid_key"
            ? t("imBridge.bindError", "Key does not exist or has expired")
            : resp.error?.message || t("imBridge.bindFailed"),
        );
      }
    } catch {
      setAuthError(t("imBridge.bindError", "Key does not exist or has expired"));
    } finally {
      setBinding(false);
    }
  };

  return {
    authChats,
    authLoading,
    authError,
    authInfo,
    revoking,
    pausing,
    routing,
    allowChatManagement,
    chatManagementSaving,
    pendingRequests,
    pendingLoading,
    pendingError,
    pendingActionKey,
    showBindInput,
    bindKey,
    setBindKey,
    binding,
    weixinAuthorizedChatCount,
    loadIMAuthState,
    handleRevoke,
    handleApprovePending,
    handleRejectPending,
    handleSetVerbose,
    handleSetRoute,
    handleSetPaused,
    handleSetChatManagement,
    handleRequestKey,
    toggleBindInput,
    closeBindInput,
    handleBindChat,
  };
}
