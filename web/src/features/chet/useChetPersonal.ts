import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ApiResponse } from "../../services/api/base";
import {
  fetchChetPersonal,
  restoreChetChange,
  saveChetFile,
  saveChetProactive,
  type ChetFileId,
  type ChetPersonal,
  type ChetProactiveSettings,
} from "../../services/api/chetPersonal";

const OPEN_POLL_MS = 30_000;
const CLOSED_POLL_MS = 60_000;

const seenKey = (chet?: string) => (chet ? `cccc.chets.${chet}.briefing` : "cccc.chet.briefing.v1");

function loadSeen(key: string): string {
  try {
    return window.localStorage.getItem(key) || "";
  } catch {
    return "";
  }
}

function saveSeen(key: string, id: string) {
  try {
    window.localStorage.setItem(key, id);
  } catch {
    // Without storage the mark only lasts as long as this page.
  }
}

/** Why a change was not saved; empty once it was. */
export type ChetSaveError = string;

/** Chet's own files, its reports, and whether it follows up by itself. */
export function useChetPersonal({
  chet,
  enabled,
  open,
}: {
  chet?: string;
  enabled: boolean;
  open: boolean;
}) {
  const [data, setData] = useState<ChetPersonal | null>(null);
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [switchTo, setSwitchTo] = useState<boolean | null>(null);
  const key = seenKey(chet);
  const [seen, setSeen] = useState(() => loadSeen(key));
  const mounted = useRef(true);
  /** Every write makes the reads requested before it stale. */
  const writes = useRef(0);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    const at = writes.current;
    const response = await fetchChetPersonal(chet);
    if (!mounted.current || at !== writes.current) return null;
    setFailed(!response.ok);
    if (!response.ok) return null;
    setData(response.result);
    return response.result;
  }, [chet]);

  const watching = data?.proactive.enabled === true;
  useEffect(() => {
    if (!enabled) return undefined;
    void refresh();
    // Closed, only a report can bring something new.
    if (!open && !watching) return undefined;
    const timer = window.setInterval(
      () => {
        if (document.visibilityState === "visible") void refresh();
      },
      open ? OPEN_POLL_MS : CLOSED_POLL_MS,
    );
    return () => window.clearInterval(timer);
  }, [enabled, open, refresh, watching]);

  const latest = data?.briefings[data.briefings.length - 1]?.id ?? "";
  useEffect(() => {
    if (!open || !latest || latest === seen) return;
    saveSeen(key, latest);
    setSeen(latest);
  }, [key, latest, open, seen]);

  const write = useCallback(
    async (send: () => Promise<ApiResponse<ChetPersonal>>): Promise<ChetSaveError> => {
      writes.current += 1;
      setBusy(true);
      const response = await send();
      if (!mounted.current) return "";
      writes.current += 1;
      setBusy(false);
      if (!response.ok) return response.error.code || "failed";
      setFailed(false);
      setData(response.result);
      return "";
    },
    [],
  );

  const saveFile = useCallback(
    (file: ChetFileId, text: string, base: string) =>
      write(() => saveChetFile(file, text, base, chet)),
    [chet, write],
  );

  /** Change a file as it is now, once more if Chet wrote to it meanwhile. */
  const editFile = useCallback(
    async (file: ChetFileId, edit: (text: string) => string | null): Promise<ChetSaveError> => {
      let files = data?.files;
      for (let attempt = 0; attempt < 2; attempt += 1) {
        const current = files?.find((item) => item.file === file);
        const next = current ? edit(current.text) : null;
        if (!current || next === null) return "chet_file_changed";
        const error = await saveFile(file, next, current.revision);
        if (error !== "chet_file_changed") return error;
        files = (await refresh())?.files;
      }
      return "chet_file_changed";
    },
    [data, refresh, saveFile],
  );

  const restore = useCallback(
    (id: string) => write(() => restoreChetChange(id, chet)),
    [chet, write],
  );

  const setProactive = useCallback(
    async (change: Partial<ChetProactiveSettings>): Promise<ChetSaveError> => {
      if (!data) return "failed";
      if (change.enabled !== undefined) setSwitchTo(change.enabled);
      const error = await write(() => saveChetProactive({ ...data.proactive, ...change }, chet));
      if (mounted.current) setSwitchTo(null);
      return error;
    },
    [chet, data, write],
  );

  return useMemo(
    () => ({
      data,
      failed,
      busy,
      /** Shows the switch where the user put it while that is being saved. */
      following: switchTo ?? watching,
      unread: !open && Boolean(latest) && latest !== seen,
      refresh,
      saveFile,
      editFile,
      restore,
      setProactive,
    }),
    [
      busy,
      data,
      editFile,
      failed,
      latest,
      open,
      refresh,
      restore,
      saveFile,
      seen,
      setProactive,
      switchTo,
      watching,
    ],
  );
}

export type ChetPersonalState = ReturnType<typeof useChetPersonal>;
