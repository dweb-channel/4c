import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from "react";
import type { WebAccessSession } from "../../../types";
import * as api from "../../../services/api";
import { endConnectFrame } from "../../../features/connect/protocol";
import { copyTextToClipboard } from "../../../utils/copy";
import type { WebAccessTranslate } from "./webAccessTabHelpers";

interface UseWebAccessTokensControllerParams {
  t: WebAccessTranslate;
  session: WebAccessSession | null;
  setSession: Dispatch<SetStateAction<WebAccessSession | null>>;
  hasAdminToken: boolean;
  knownAccessTokenCount: number;
  canAccessGlobalSettings: boolean;
  setError: Dispatch<SetStateAction<string>>;
  reload: () => Promise<void>;
}

export function useWebAccessTokensController({
  t,
  session,
  setSession,
  hasAdminToken,
  knownAccessTokenCount,
  canAccessGlobalSettings,
  setError,
  reload,
}: UseWebAccessTokensControllerParams) {
  const [userId, setUserId] = useState("");
  const [customToken, setCustomToken] = useState("");
  const [bootstrapToken, setBootstrapToken] = useState("");
  const [isAdmin, setIsAdmin] = useState(false);
  const [selectedGroups, setSelectedGroups] = useState<Set<string>>(new Set());
  const [createBusy, setCreateBusy] = useState(false);
  const [createError, setCreateError] = useState("");
  const [createDialogOpen, setCreateDialogOpen] = useState(false);
  const [newToken, setNewToken] = useState<string | null>(null);
  const [newTokenAutoBound, setNewTokenAutoBound] = useState(false);
  const [copiedNewToken, setCopiedNewToken] = useState(false);

  const [editingTokenId, setEditingTokenId] = useState<string | null>(null);
  const [editGroups, setEditGroups] = useState<Set<string>>(new Set());
  const [editBusy, setEditBusy] = useState(false);
  const [pendingDeleteTokenId, setPendingDeleteTokenId] = useState<string | null>(null);
  const [deleteBusyTokenId, setDeleteBusyTokenId] = useState<string | null>(null);
  const [copiedTokenId, setCopiedTokenId] = useState<string | null>(null);

  const resetCreateDraft = useCallback(() => {
    setCreateError("");
    setNewToken(null);
    setNewTokenAutoBound(false);
    setCopiedNewToken(false);
    setUserId("");
    setCustomToken("");
    setBootstrapToken("");
    setIsAdmin(false);
    setSelectedGroups(new Set());
  }, []);

  const openCreateDialog = useCallback(() => {
    resetCreateDraft();
    setCreateDialogOpen(true);
  }, [resetCreateDraft]);

  const closeCreateDialog = useCallback(() => {
    setCreateDialogOpen(false);
    resetCreateDraft();
  }, [resetCreateDraft]);

  const clearTokenSelectionState = useCallback(() => {
    setEditingTokenId(null);
    setPendingDeleteTokenId(null);
  }, []);

  useEffect(() => {
    if (!hasAdminToken || isAdmin) {
      setSelectedGroups(new Set());
    }
  }, [hasAdminToken, isAdmin]);

  useEffect(() => {
    if (!canAccessGlobalSettings && !newToken) {
      setCreateDialogOpen(false);
      setNewToken(null);
      setCopiedNewToken(false);
    }
  }, [canAccessGlobalSettings, newToken]);

  const handleCreateAccessToken = async () => {
    const trimmedUserId = userId.trim();
    if (!trimmedUserId) {
      setCreateError(t("webAccess.userIdRequired"));
      return;
    }
    setCreateBusy(true);
    setCreateError("");
    try {
      const effectiveAdmin = !hasAdminToken || isAdmin;
      if (!effectiveAdmin && selectedGroups.size === 0) {
        setCreateError(t("webAccess.groupSelectionRequired"));
        return;
      }
      const allowedGroups = effectiveAdmin ? [] : [...selectedGroups];
      const shouldAdoptCreatedToken =
        knownAccessTokenCount === 0 && !session?.current_browser_signed_in;
      const resp = await api.createAccessToken(
        trimmedUserId,
        effectiveAdmin,
        allowedGroups,
        customToken.trim() || undefined,
        bootstrapToken.trim() || undefined,
      );
      if (!resp.ok || !resp.result?.access_token) {
        setCreateError(resp.error?.message || t("webAccess.createFailed"));
        return;
      }
      const created = resp.result.access_token;
      setNewTokenAutoBound(shouldAdoptCreatedToken);
      if (created.token) {
        setNewToken(created.token);
        setCreateDialogOpen(true);
      }
      if (shouldAdoptCreatedToken && created.token) {
        // 首个管理员口令已由响应下发 HttpOnly Cookie；先用内存口令走 session 确认并清掉内存明文。
        api.setAuthToken(created.token);
        const sessionCheck = await api.fetchWebAccessSession();
        api.clearTransientAuthToken?.();
        const cookieCheck = await api.fetchWebAccessSession();
        if (!cookieCheck.ok || !cookieCheck.result?.web_access_session?.current_browser_signed_in) {
          // 仅在浏览器拦截第三方/非安全 Cookie 时保留纯内存回退（绝不写 sessionStorage）。
          if (sessionCheck.ok) api.setAuthToken(created.token);
        }
        setSession({
          login_active: true,
          current_browser_signed_in: true,
          principal_kind: "user",
          user_id: trimmedUserId,
          is_admin: effectiveAdmin,
          allowed_groups: allowedGroups,
          access_token_count: Math.max(knownAccessTokenCount + 1, 1),
          can_access_global_settings: true,
        });
      }
      await reload();
    } catch {
      setCreateError(t("webAccess.createFailed"));
    } finally {
      setCreateBusy(false);
    }
  };

  const handleDeleteAccessToken = async (tokenId: string) => {
    if (!tokenId) return;
    setDeleteBusyTokenId(tokenId);
    setError("");
    try {
      const resp = await api.deleteAccessToken(tokenId);
      if (!resp.ok) {
        setError(resp.error?.message || t("webAccess.deleteFailed"));
        return;
      }
      setPendingDeleteTokenId(null);
      if (resp.result?.deleted_current_session || !resp.result?.access_tokens_remain) {
        document.cookie = "cccc_access_token=; path=/; max-age=0";
        api.clearAuthToken();
        if (!endConnectFrame()) window.location.reload();
        return;
      }
      await reload();
    } catch {
      setError(t("webAccess.deleteFailed"));
    } finally {
      setDeleteBusyTokenId(null);
    }
  };

  const startEdit = (entry: api.AccessTokenEntry) => {
    if (entry.is_admin) return;
    setPendingDeleteTokenId(null);
    setEditingTokenId(entry.token_id || null);
    setEditGroups(new Set(entry.allowed_groups || []));
  };

  const cancelEdit = () => {
    setEditingTokenId(null);
    setEditGroups(new Set());
  };

  const saveEdit = async () => {
    if (!editingTokenId) return;
    if (editGroups.size === 0) {
      setError(t("webAccess.groupSelectionRequired"));
      return;
    }
    setEditBusy(true);
    try {
      const resp = await api.updateAccessToken(editingTokenId, { allowed_groups: [...editGroups] });
      if (!resp.ok) {
        setError(resp.error?.message || t("webAccess.updateFailed"));
        return;
      }
      setEditingTokenId(null);
      setEditGroups(new Set());
      await reload();
    } catch {
      setError(t("webAccess.updateFailed"));
    } finally {
      setEditBusy(false);
    }
  };

  const revealAndCopy = async (tokenId: string) => {
    try {
      const resp = await api.revealAccessToken(tokenId);
      if (!resp.ok || !resp.result?.token) {
        setError(resp.error?.message || t("webAccess.revealFailed"));
        return;
      }
      const ok = await copyTextToClipboard(resp.result.token);
      if (ok) {
        setCopiedTokenId(tokenId);
        window.setTimeout(() => setCopiedTokenId(null), 1500);
      } else {
        setError(t("common:copyFailed"));
      }
    } catch {
      setError(t("webAccess.revealFailed"));
    }
  };

  const copyNewToken = async () => {
    if (!newToken) return;
    const ok = await copyTextToClipboard(newToken);
    if (ok) {
      setCopiedNewToken(true);
      window.setTimeout(() => setCopiedNewToken(false), 1500);
    } else {
      setError(t("common:copyFailed"));
    }
  };

  const toggleSelectedGroup = useCallback((groupId: string, checked: boolean) => {
    setSelectedGroups((prev) => {
      const next = new Set(prev);
      if (checked) next.add(groupId);
      else next.delete(groupId);
      return next;
    });
  }, []);

  const toggleEditGroup = useCallback((groupId: string, checked: boolean) => {
    setEditGroups((prev) => {
      const next = new Set(prev);
      if (checked) next.add(groupId);
      else next.delete(groupId);
      return next;
    });
  }, []);

  const togglePendingDelete = useCallback((tokenId: string) => {
    setEditingTokenId(null);
    setPendingDeleteTokenId((prev) => (prev === tokenId ? null : tokenId));
  }, []);

  return {
    userId,
    setUserId,
    customToken,
    setCustomToken,
    bootstrapToken,
    setBootstrapToken,
    isAdmin,
    setIsAdmin,
    selectedGroups,
    toggleSelectedGroup,
    createBusy,
    createError,
    createDialogShown: (canAccessGlobalSettings || Boolean(newToken)) && createDialogOpen,
    newToken,
    newTokenAutoBound,
    copiedNewToken,
    editingTokenId,
    editGroups,
    toggleEditGroup,
    editBusy,
    pendingDeleteTokenId,
    setPendingDeleteTokenId,
    togglePendingDelete,
    deleteBusyTokenId,
    copiedTokenId,
    openCreateDialog,
    closeCreateDialog,
    clearTokenSelectionState,
    handleCreateAccessToken,
    handleDeleteAccessToken,
    startEdit,
    cancelEdit,
    saveEdit,
    revealAndCopy,
    copyNewToken,
  };
}
