import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import type { ChetGroupContext } from "../../services/api/chet";
import type { FurtherChet } from "../../services/api/chets";
import { useCodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useCodexVoiceAnalystSettings } from "../codexVoice/useCodexVoiceAnalystSettings";
import { useChetConversation } from "./useChetConversation";

/**
 * One Chet on this page: its session, its Runtime draft and its conversation. `further` is one the
 * user added, and must stay the same while mounted; without it, the first Chet, whose controller
 * also holds this page's call.
 */
export function useChetSession({
  enabled,
  open,
  further,
}: {
  enabled: boolean;
  open: boolean;
  further?: FurtherChet;
}) {
  const [analystSettingsActive, setAnalystSettingsActive] = useState(false);
  const controller = useCodexVoiceSessionController(enabled, further?.id);
  const { owned: controllerOwned } = controller;
  const analystSettings = useCodexVoiceAnalystSettings(
    enabled && analystSettingsActive,
    controller,
    further,
  );
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const groupDoc = useGroupStore((state) => state.groupDoc);
  const groups = useGroupStore((state) => state.groups);
  // The open group, as a label Chet carries with a message; it grants nothing.
  const currentContext = useMemo<ChetGroupContext | null>(() => {
    const groupId = String(selectedGroupId || "").trim();
    if (!groupId) return null;
    const doc = groupDoc?.group_id === groupId ? groupDoc : null;
    const title =
      doc?.title?.trim() ||
      groups.find((group) => group.group_id === groupId)?.title?.trim() ||
      groupId;
    return { group_id: groupId, group_title: title, scope_key: doc?.active_scope_key || null };
  }, [groupDoc, groups, selectedGroupId]);
  // Attach the current Group by default when switching from a Group; users can dismiss the tag per turn.
  const [contextDismissed, setContextDismissed] = useState(false);
  const prevOpenRef = useRef(open);
  const currentGroupId = currentContext?.group_id ?? "";
  const prevGroupIdRef = useRef(currentGroupId);
  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    const groupChanged = currentGroupId !== prevGroupIdRef.current;
    prevOpenRef.current = open;
    prevGroupIdRef.current = currentGroupId;
    if (justOpened || groupChanged) {
      setContextDismissed(false);
    }
  }, [currentGroupId, open]);
  const attachedGroupContext = contextDismissed ? null : currentContext;
  const dismissGroupContext = useCallback(() => setContextDismissed(true), []);
  // Only a confirmed administrator's page reads Chet's history in the background; any other
  // page would be refused each time.
  const isWebAdmin = useUIStore((state) => state.isWebAdmin);
  const chet = useChetConversation({
    chet: further?.id,
    enabled,
    open,
    followClosed: isWebAdmin === true,
    currentContext: attachedGroupContext,
    // The first send can start the shared Analyst; read it so its status shows.
    onRegistered: () => void controller.refresh(false),
  });
  // Chet 默认开启：本页一拿到「从未启动」的状态就启动一次（失败不重试）；用户手动停止的不碰。
  // 用户另外新建的 Chet 等打开时才启动，免得一打开网页就把它们全部拉起。
  // 管理员页面在后台也读状态，所以不用先打开 Chet；其他页面在打开 Chet 时才读到。
  const addedId = further?.id;
  const autoStartedRef = useRef(false);
  const { lifecycle: chetLifecycle, lifecycleAction: chetAction, startChet } = chet;
  useEffect(() => {
    if (!enabled || autoStartedRef.current) return;
    if (addedId && !open) return;
    if (chetLifecycle !== "not_started" || chetAction !== null) return;
    autoStartedRef.current = true;
    void startChet();
  }, [addedId, chetAction, chetLifecycle, enabled, open, startChet]);
  // When Chet is started or stopped in the background (e.g., unattended mode), notice on each
  // confirmed `/api/v1/chet/status` tick without adding a new poll timer. Transient refresh
  // failures leave `controller.analyst?.generation` mismatched so the next status tick retries.
  const syncRefreshInFlightRef = useRef(false);
  const chetStatus = chet.status;
  const chetStatusSeq = chet.appliedStatusSeq;
  const analystGeneration = controller.analyst?.generation ?? null;
  const refreshController = controller.refresh;
  // This page's call with no Chet attached (it started with a member) takes Chet's own snapshot on
  // the same status reads, so a Chet that starts later, or new approvals, reach its console. A
  // call Chet is attached to gets Chet over its own socket instead.
  const callAnalystGeneration = controller.call?.analyst_generation ?? null;
  const syncUnboundAnalyst = controller.syncUnboundAnalyst;
  const pageAnalystGeneration = analystGeneration;
  useEffect(() => {
    if (!enabled || !controllerOwned || callAnalystGeneration || !chetStatus) return;
    // With no Chet on either side there is nothing to read.
    if (!chetStatus.generation && !pageAnalystGeneration) return;
    if (syncRefreshInFlightRef.current) return;
    syncRefreshInFlightRef.current = true;
    void Promise.resolve(syncUnboundAnalyst()).finally(() => {
      syncRefreshInFlightRef.current = false;
    });
  }, [
    callAnalystGeneration,
    chetStatus,
    chetStatusSeq,
    controllerOwned,
    enabled,
    pageAnalystGeneration,
    syncUnboundAnalyst,
  ]);
  useEffect(() => {
    if (!enabled || controllerOwned || !chetStatus || syncRefreshInFlightRef.current) return;
    const reportedGeneration = chetStatus.generation;
    if (reportedGeneration === analystGeneration) return;
    if (reportedGeneration === null && chetStatus.owner_busy) return;
    syncRefreshInFlightRef.current = true;
    void Promise.resolve(refreshController(false)).finally(() => {
      syncRefreshInFlightRef.current = false;
    });
  }, [analystGeneration, chetStatus, chetStatusSeq, controllerOwned, enabled, refreshController]);
  return {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    attachedGroupContext,
    dismissGroupContext,
  };
}
