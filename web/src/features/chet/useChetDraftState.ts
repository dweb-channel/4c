import { useCallback, useEffect, useRef, useState } from "react";
import {
  pruneComposerGroupMentionTokens,
  type ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import type { ChetAttachment } from "../../services/api/chet";
import {
  loadChetDraft,
  loadChetGroupTokens,
  parseChetGroupTokens,
  saveChetDraft,
  saveChetGroupTokens,
  type ChetStorageKeys,
} from "./chetDraft";
import {
  partitionChetFiles,
  uploadChetAttachments,
  type ChetUploadProgress,
} from "./chetDraftAttachments";

export type ChetFileFormatters = {
  folders?: (files: File[]) => string;
  tooLarge?: (files: File[]) => string;
  overflow?: (count: number) => string;
};

/**
 * Per-Chet composer state: persisted text + @group tokens in localStorage,
 * plus in-memory pending files, upload progress, and already-uploaded file cache.
 */
export function useChetDraftState(keys: ChetStorageKeys, onStorageUnavailable: () => void) {
  const [draft, setDraft] = useState(() => loadChetDraft(keys) ?? "");
  const [groupTokens, setGroupTokensState] = useState<ComposerGroupMentionToken[]>(() => {
    const initialDraft = loadChetDraft(keys) ?? "";
    return pruneComposerGroupMentionTokens({
      text: initialDraft,
      tokens: loadChetGroupTokens(keys),
    });
  });
  const [files, setFiles] = useState<File[]>([]);
  const [uploading, setUploading] = useState<ChetUploadProgress | null>(null);
  const [attachmentNotice, setAttachmentNotice] = useState("");

  const mountedRef = useRef(true);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const groupTokensRef = useRef(groupTokens);
  groupTokensRef.current = groupTokens;
  const filesRef = useRef(files);
  filesRef.current = files;
  const uploadedByFileRef = useRef(new WeakMap<File, ChetAttachment>());
  const uploadingRef = useRef(false);
  const uploadAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      uploadAbortRef.current?.abort();
      uploadAbortRef.current = null;
    };
  }, []);

  /** Cancels an in-flight attachment upload without clearing text, mentions, or files. */
  const cancelUpload = useCallback(() => {
    uploadAbortRef.current?.abort();
  }, []);

  const uploadPendingFiles = useCallback(
    async (pendingFiles: readonly File[], chet: string | undefined) => {
      const abortController = new AbortController();
      uploadAbortRef.current = abortController;
      uploadingRef.current = true;
      setAttachmentNotice("");
      try {
        return await uploadChetAttachments(
          pendingFiles,
          uploadedByFileRef.current,
          chet,
          (progress) => {
            if (mountedRef.current) setUploading(progress);
          },
          abortController.signal,
        );
      } finally {
        if (uploadAbortRef.current === abortController) uploadAbortRef.current = null;
        uploadingRef.current = false;
        if (mountedRef.current) setUploading(null);
      }
    },
    [],
  );

  const updateDraft = useCallback(
    (change: (current: string) => string) => {
      const next = change(loadChetDraft(keys) ?? draftRef.current);
      draftRef.current = next;
      setDraft(next);
      if (!saveChetDraft(next, keys)) onStorageUnavailable();
    },
    [keys, onStorageUnavailable],
  );

  const setGroupTokens = useCallback(
    (
      next:
        | ComposerGroupMentionToken[]
        | ((current: ComposerGroupMentionToken[]) => ComposerGroupMentionToken[]),
    ) => {
      const resolved = typeof next === "function" ? next(groupTokensRef.current) : next;
      groupTokensRef.current = resolved;
      setGroupTokensState(resolved);
      if (!saveChetGroupTokens(resolved, keys)) onStorageUnavailable();
    },
    [keys, onStorageUnavailable],
  );

  const replaceFiles = useCallback((next: File[]) => {
    filesRef.current = next;
    setFiles(next);
  }, []);

  const appendFiles = useCallback(
    async (incoming: readonly File[], formatters?: ChetFileFormatters) => {
      const result = await partitionChetFiles(incoming, filesRef.current.length);
      if (!mountedRef.current) return;
      if (result.accepted.length) {
        replaceFiles([...filesRef.current, ...result.accepted]);
      }
      if (result.folders.length) {
        setAttachmentNotice(
          formatters?.folders?.(result.folders) ||
            `Folders cannot be attached: ${result.folders.map((file) => file.name).join(", ")}`,
        );
      } else if (result.tooLarge.length) {
        setAttachmentNotice(
          formatters?.tooLarge?.(result.tooLarge) ||
            `Files exceed size limit: ${result.tooLarge.map((file) => file.name).join(", ")}`,
        );
      } else if (result.overflow.length) {
        setAttachmentNotice(
          formatters?.overflow?.(result.overflow.length) ||
            `At most 10 attachments per message (${result.overflow.length} skipped).`,
        );
      } else if (result.accepted.length) {
        setAttachmentNotice("");
      }
    },
    [replaceFiles],
  );

  const removeFile = useCallback(
    (index: number) => {
      const next = filesRef.current.filter((_, idx) => idx !== index);
      replaceFiles(next);
      if (!next.length) setAttachmentNotice("");
    },
    [replaceFiles],
  );

  const syncFromStorageEvent = useCallback(
    (event: StorageEvent) => {
      if (event.key === null) {
        draftRef.current = "";
        setDraft("");
        groupTokensRef.current = [];
        setGroupTokensState([]);
        return;
      }
      if (event.key === keys.draft) {
        const next = event.newValue ?? "";
        draftRef.current = next;
        setDraft(next);
      } else if (event.key === keys.groups) {
        const next = parseChetGroupTokens(event.newValue);
        groupTokensRef.current = next;
        setGroupTokensState(next);
      }
    },
    [keys.draft, keys.groups],
  );

  return {
    draft,
    draftRef,
    updateDraft,
    groupTokens,
    groupTokensRef,
    setGroupTokens,
    files,
    filesRef,
    replaceFiles,
    appendFiles,
    removeFile,
    uploading,
    uploadingRef,
    cancelUpload,
    uploadPendingFiles,
    attachmentNotice,
    setAttachmentNotice,
    syncFromStorageEvent,
  };
}
