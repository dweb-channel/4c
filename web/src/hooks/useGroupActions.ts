// Explicit targets keep asynchronous Group actions independent of the current view.
import { useCallback, useRef, useState } from "react";
import { useGroupStore, useUIStore } from "../stores";
import * as api from "../services/api";
import type { DeleteGroupWorkspaceOptions, GroupDeletePreview } from "../services/api/groups";
import type { DeleteGroupDialogPhase } from "../components/modals/DeleteGroupConfirmModal";
import type { GroupControl } from "../utils/groupControls";
import i18n from "../i18n";
import { getCachedGroupActors } from "../stores/groupStoreCore";
import { formatDaemonError } from "../utils/daemonErrorText";
import { noticeGroupStart } from "./runtimeSessionReplacedNotice";

type Action = GroupControl | "delete";

export interface DeleteGroupDialogState {
  groupId: string;
  title: string;
  phase: DeleteGroupDialogPhase;
  preview: GroupDeletePreview | null;
  afterConfirm?: () => void;
}

export function useGroupActions() {
  const pending = useRef(false);
  const previewSeq = useRef(0);
  const [deleteDialog, setDeleteDialog] = useState<DeleteGroupDialogState | null>(null);

  const executeDelete = useCallback(
    async (
      gid: string,
      title: string,
      afterConfirm?: () => void,
      options?: DeleteGroupWorkspaceOptions,
    ) => {
      if (pending.current) return;
      afterConfirm?.();
      pending.current = true;
      const { setBusy, showError, showNotice } = useUIStore.getState();
      const busyKey = "group-delete";
      setBusy(busyKey);
      try {
        const response = options ? await api.deleteGroup(gid, options) : await api.deleteGroup(gid);
        if (!response.ok) {
          showError(`${title}: ${formatDaemonError(response.error)}`);
        } else {
          if (useGroupStore.getState().selectedGroupId === gid) {
            // This setter already clears the selected view and handles its draft.
            useGroupStore.getState().setSelectedGroupId("");
          }
          const wsStatus = response.result?.workspace?.status;
          if (wsStatus === "kept_changed") {
            showNotice({ message: i18n.t("modals:groupDelete.keptChangedNotice") });
          } else if (wsStatus === "delete_failed") {
            showNotice({ message: i18n.t("modals:groupDelete.deleteFailedNotice") });
          }
        }
      } catch {
        showError(i18n.t("layout:groupRun.failed", { group: title }));
      } finally {
        try {
          await useGroupStore.getState().refreshGroups();
        } finally {
          pending.current = false;
          if (useUIStore.getState().busy === busyKey) setBusy("");
        }
      }
    },
    [],
  );

  // `afterConfirm` runs only once the action will go ahead, so a dialog that asked for it can stay
  // open, with its edits, when the user cancels the confirmation.
  const run = useCallback(async (groupId: string, control: Action, afterConfirm?: () => void) => {
    const gid = groupId.trim();
    if (!gid || pending.current) return;
    const store = useGroupStore.getState();
    const title = store.groups.find((group) => group.group_id === gid)?.title || gid;
    if (control === "delete") {
      // Show the confirmation modal immediately in checking state so hashing or
      // waiting on the owner never makes the Delete button appear unresponsive.
      const seq = ++previewSeq.current;
      setDeleteDialog({ groupId: gid, title, phase: "checking", preview: null, afterConfirm });
      try {
        const preview = await api.previewDeleteGroup(gid);
        if (previewSeq.current !== seq) return;
        if (preview?.ok && preview.result) {
          setDeleteDialog({
            groupId: gid,
            title,
            phase: "ready",
            preview: preview.result,
            afterConfirm,
          });
        } else {
          setDeleteDialog({
            groupId: gid,
            title,
            phase: "preview_failed",
            preview: null,
            afterConfirm,
          });
        }
      } catch {
        if (previewSeq.current !== seq) return;
        setDeleteDialog({
          groupId: gid,
          title,
          phase: "preview_failed",
          preview: null,
          afterConfirm,
        });
      }
      return;
    }
    afterConfirm?.();
    pending.current = true;
    const { setBusy, showError } = useUIStore.getState();
    const busyKey = `group-${control === "launch" ? "start" : control}`;
    setBusy(busyKey);
    try {
      let response =
        control === "launch"
          ? await api.startGroup(gid)
          : control === "stop"
            ? await api.stopGroup(gid)
            : await api.setGroupState(gid, control === "pause" ? "paused" : "active");
      if (
        response.ok &&
        control === "activate" &&
        // An unobservable runtime is not a stopped one: never start agents on a guess.
        response.result.group.runtime_status?.available !== false &&
        (response.result.group.runtime_status?.runtime_running ?? response.result.group.running) ===
          false
      ) {
        response = await api.startGroup(gid);
      }
      if (!response.ok) showError(`${title}: ${formatDaemonError(response.error)}`);
      else if (control === "launch" || control === "activate") {
        const current = useGroupStore.getState();
        const actors = current.selectedGroupId === gid ? current.actors : getCachedGroupActors(gid);
        noticeGroupStart(
          (actorId) => actors.find((actor) => actor.id === actorId)?.title || actorId,
          response.result,
        );
      }
    } catch {
      showError(i18n.t("layout:groupRun.failed", { group: title }));
    } finally {
      try {
        // These store methods refresh by Group ID and guard navigation races.
        await useGroupStore.getState().refreshGroups();
        await useGroupStore.getState().refreshActors(gid);
      } finally {
        pending.current = false;
        if (useUIStore.getState().busy === busyKey) setBusy("");
      }
    }
  }, []);

  const confirmDeleteDialog = useCallback(
    async (workspaceAction?: "auto" | "delete" | "keep") => {
      const dialog = deleteDialog;
      if (!dialog || dialog.phase === "checking") return;
      previewSeq.current += 1;
      setDeleteDialog(null);
      if (!workspaceAction) {
        await executeDelete(dialog.groupId, dialog.title, dialog.afterConfirm);
        return;
      }
      await executeDelete(dialog.groupId, dialog.title, dialog.afterConfirm, {
        workspaceAction,
        workspaceFingerprint:
          workspaceAction === "keep" ? undefined : dialog.preview?.workspace_fingerprint,
      });
    },
    [deleteDialog, executeDelete],
  );

  const cancelDeleteDialog = useCallback(() => {
    previewSeq.current += 1;
    setDeleteDialog(null);
  }, []);

  const handleGroupControl = useCallback(
    (groupId: string, control: GroupControl) => run(groupId, control),
    [run],
  );
  const handleStartGroup = useCallback(
    () => run(useGroupStore.getState().selectedGroupId, "launch"),
    [run],
  );
  const handleDeleteGroup = useCallback(
    (groupId: string, afterConfirm?: () => void) => run(groupId, "delete", afterConfirm),
    [run],
  );
  return {
    handleStartGroup,
    handleGroupControl,
    handleDeleteGroup,
    deleteDialog,
    confirmDeleteDialog,
    cancelDeleteDialog,
  };
}
