import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from "react";
import { apiJson } from "../../services/api";
import type { AgentsMdInfo } from "../../types";
import type { ContextModalView } from "./model";
import type { ContextModalTranslate, ModalVisit } from "./contextModalHelpers";

interface UseContextModalAgentsMdParams {
  groupId: string;
  isOpen: boolean;
  activeView: ContextModalView;
  modalVisitRef: MutableRefObject<ModalVisit>;
  tr: ContextModalTranslate;
}

export function useContextModalAgentsMd({
  groupId,
  isOpen,
  activeView,
  modalVisitRef,
  tr,
}: UseContextModalAgentsMdParams) {
  const [agentsMd, setAgentsMd] = useState<AgentsMdInfo | null>(null);
  const [agentsMdBusy, setAgentsMdBusy] = useState(false);
  const [agentsMdError, setAgentsMdError] = useState("");
  const [agentsMdNoScope, setAgentsMdNoScope] = useState(false);
  const [agentsMdNotice, setAgentsMdNotice] = useState("");
  const [editingAgentsMd, setEditingAgentsMd] = useState(false);
  const [agentsMdText, setAgentsMdText] = useState("");
  const [agentsMdExpanded, setAgentsMdExpanded] = useState(false);
  const [notifyAgents, setNotifyAgents] = useState(false);
  const [notifyError, setNotifyError] = useState("");
  const agentsMdReadSeqRef = useRef(0);

  const agentsMdPathLabel = useMemo(() => {
    const path = String(agentsMd?.path || "").trim();
    return path || "AGENTS.md";
  }, [agentsMd?.path]);

  const notifyMessage = useMemo(
    () =>
      tr(
        "context.agentsMdUpdatedNotify",
        "Repository instructions updated at {{path}}. Re-read this file if it applies to your work.",
        { path: agentsMdPathLabel },
      ),
    [agentsMdPathLabel, tr],
  );

  const hasAgentsMdUnsaved = useMemo(
    () => editingAgentsMd && agentsMdText !== String(agentsMd?.content || ""),
    [editingAgentsMd, agentsMd?.content, agentsMdText],
  );

  const loadAgentsMd = useCallback(
    async (force: boolean = false): Promise<AgentsMdInfo | null> => {
      if (!groupId) return null;
      if (!force && agentsMd !== null) return agentsMd;
      const visit = modalVisitRef.current;
      const seq = ++agentsMdReadSeqRef.current;
      const isCurrent = () => modalVisitRef.current === visit && agentsMdReadSeqRef.current === seq;
      setAgentsMdBusy(true);
      setAgentsMdError("");
      setAgentsMdNoScope(false);
      try {
        const resp = await apiJson<AgentsMdInfo>(
          `/api/v1/groups/${encodeURIComponent(groupId)}/agents_md`,
        );
        if (!isCurrent()) return null;
        if (!resp.ok) {
          setAgentsMd(null);
          if (resp.error?.code === "group_has_no_scope") {
            setAgentsMdNoScope(true);
            return null;
          }
          setAgentsMdError(
            resp.error?.message || tr("context.failedToLoadAgentsMd", "Failed to load AGENTS.md"),
          );
          return null;
        }
        setAgentsMd(resp.result);
        return resp.result ?? null;
      } catch {
        if (isCurrent()) {
          setAgentsMd(null);
          setAgentsMdError(tr("context.failedToLoadAgentsMd", "Failed to load AGENTS.md"));
        }
        return null;
      } finally {
        if (isCurrent()) setAgentsMdBusy(false);
      }
    },
    [agentsMd, groupId, modalVisitRef, tr],
  );

  useEffect(() => {
    if (!isOpen || !groupId) return;
    if (
      (activeView === "instructions" || editingAgentsMd) &&
      agentsMd === null &&
      !agentsMdBusy &&
      !agentsMdError &&
      !agentsMdNoScope
    ) {
      void loadAgentsMd();
    }
  }, [
    activeView,
    agentsMd,
    agentsMdBusy,
    agentsMdError,
    agentsMdNoScope,
    editingAgentsMd,
    groupId,
    isOpen,
    loadAgentsMd,
  ]);

  const handleEditAgentsMd = useCallback(async () => {
    const visit = modalVisitRef.current;
    const loaded = await loadAgentsMd(true);
    if (modalVisitRef.current !== visit || !loaded) return;
    setAgentsMdText(String(loaded.content || ""));
    setEditingAgentsMd(true);
  }, [loadAgentsMd, modalVisitRef]);

  const handleSaveAgentsMd = useCallback(async () => {
    if (!groupId || !agentsMd?.path) return;
    const visit = modalVisitRef.current;
    const isCurrent = () => modalVisitRef.current === visit;
    agentsMdReadSeqRef.current += 1;
    setAgentsMdBusy(true);
    setAgentsMdError("");
    setAgentsMdNotice("");
    setNotifyError("");
    try {
      const resp = await apiJson<AgentsMdInfo>(
        `/api/v1/groups/${encodeURIComponent(groupId)}/agents_md`,
        {
          method: "PUT",
          body: JSON.stringify({ content: agentsMdText, expected_path: agentsMd.path }),
        },
      );
      if (!resp.ok) {
        if (isCurrent()) {
          setAgentsMdError(
            resp.error?.message || tr("context.failedToSaveAgentsMd", "Failed to save AGENTS.md"),
          );
        }
        return;
      }
      if (isCurrent()) {
        setAgentsMd(resp.result);
        setEditingAgentsMd(false);
      }

      let notice = tr("context.agentsMdSaved", "AGENTS.md saved.");
      if (notifyAgents) {
        const notifyResp = await apiJson(`/api/v1/groups/${encodeURIComponent(groupId)}/send`, {
          method: "POST",
          body: JSON.stringify({
            text: notifyMessage,
            by: "user",
            to: ["@all"],
            message_mode: "send",
            path: "",
          }),
        });
        if (!notifyResp.ok) {
          if (isCurrent()) {
            setNotifyError(
              notifyResp.error?.message || tr("context.failedToNotify", "Failed to notify agents"),
            );
          }
          notice = tr(
            "context.agentsMdSavedNotifyFailed",
            "AGENTS.md saved, but chat notification failed.",
          );
        } else {
          notice = tr(
            "context.agentsMdSavedAndNotified",
            "AGENTS.md saved and the team was notified in chat.",
          );
        }
      }
      if (isCurrent()) {
        setAgentsMdNotice(notice);
        setNotifyAgents(false);
      }
    } finally {
      if (isCurrent()) setAgentsMdBusy(false);
    }
  }, [agentsMd?.path, agentsMdText, groupId, modalVisitRef, notifyAgents, notifyMessage, tr]);

  const cancelEditAgentsMd = useCallback(() => {
    setEditingAgentsMd(false);
    setAgentsMdText(String(agentsMd?.content || ""));
    setNotifyAgents(false);
  }, [agentsMd?.content]);

  const bumpAgentsMdReadSeq = useCallback(() => {
    agentsMdReadSeqRef.current += 1;
  }, []);

  const resetAgentsMdState = useCallback(() => {
    setAgentsMd(null);
    setAgentsMdBusy(false);
    setAgentsMdError("");
    setAgentsMdNoScope(false);
    setAgentsMdNotice("");
    setEditingAgentsMd(false);
    setAgentsMdText("");
    setAgentsMdExpanded(false);
    setNotifyError("");
    setNotifyAgents(false);
  }, []);

  const closeAgentsMdExpanded = useCallback(() => setAgentsMdExpanded(false), []);

  return {
    agentsMd,
    agentsMdBusy,
    agentsMdError,
    agentsMdNoScope,
    agentsMdNotice,
    agentsMdPathLabel,
    editingAgentsMd,
    agentsMdText,
    setAgentsMdText,
    agentsMdExpanded,
    setAgentsMdExpanded,
    closeAgentsMdExpanded,
    notifyAgents,
    setNotifyAgents,
    notifyError,
    hasAgentsMdUnsaved,
    loadAgentsMd,
    handleEditAgentsMd,
    handleSaveAgentsMd,
    cancelEditAgentsMd,
    bumpAgentsMdReadSeq,
    resetAgentsMdState,
  };
}
