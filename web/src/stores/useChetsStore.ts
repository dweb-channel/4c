import { create } from "zustand";
import { fetchChets, type FurtherChet } from "../services/api/chets";
import type { ChetDim, ChetLifecycle } from "../features/chet/chetLifecycle";

/** Fixed control-map key for the default first Chet. */
export const DEFAULT_CHET_CONTROL_KEY = "__default__";

/** What one Chet's row in the list shows. */
export type ChetSummary = {
  working: boolean;
  attention: boolean;
  unread: boolean;
  dim: ChetDim | null;
};

/** Action handles registered by each mounted Chet session for the sidebar row menu. */
export type ChetRowControls = {
  lifecycle: ChetLifecycle;
  busy: boolean;
  starting: boolean;
  stopping: boolean;
  restarting: boolean;
  startingNewSession?: boolean;
  callEngaged: boolean;
  restartRequired: boolean;
  analystWorking: boolean;
  hasSession: boolean;
  hasAnalyst: boolean;
  start: () => void;
  stop: () => void;
  restart: () => void;
  newSession: () => void;
  edit: () => void;
};

interface ChetsState {
  /** The Chets the user added, in the order they were added. */
  chets: FurtherChet[];
  /** True after at least one list fetch completes, distinguishing loading from deleted deep links. */
  loaded: boolean;
  /** Mirrors useCodexVoiceShell.chetPanelOpen so outer shell hooks know when Chet owns the main area. */
  active: boolean;
  /** By Chet ID, as each one's own session on this page last reported. */
  summaries: Record<string, ChetSummary>;
  /** Live control actions exposed by each mounted Chet to the sidebar menu. */
  controls: Record<string, ChetRowControls>;
  refresh: () => Promise<void>;
  report: (id: string, summary: ChetSummary) => void;
  setActive: (active: boolean) => void;
  setControls: (key: string, controls: ChetRowControls) => void;
  clearControls: (key: string) => void;
}

// Reads overlap; an earlier one that returns last must not undo a newer list.
let requested = 0;
let applied = 0;

export const useChetsStore = create<ChetsState>((set) => ({
  chets: [],
  loaded: false,
  active: false,
  summaries: {},
  controls: {},
  refresh: async () => {
    const read = ++requested;
    const response = await fetchChets();
    if (!response.ok || read < applied) return;
    applied = read;
    const { chets } = response.result;
    const ids = new Set(chets.map((chet) => chet.id));
    set((state) => ({
      chets,
      loaded: true,
      summaries: Object.fromEntries(Object.entries(state.summaries).filter(([id]) => ids.has(id))),
      controls: Object.fromEntries(
        Object.entries(state.controls).filter(
          ([key]) => key === DEFAULT_CHET_CONTROL_KEY || ids.has(key),
        ),
      ),
    }));
  },
  report: (id, summary) => set((state) => ({ summaries: { ...state.summaries, [id]: summary } })),
  setActive: (active) => set((state) => (state.active === active ? state : { active })),
  setControls: (key, controls) =>
    set((state) => ({ controls: { ...state.controls, [key]: controls } })),
  clearControls: (key) =>
    set((state) => {
      if (!(key in state.controls)) return state;
      const next = { ...state.controls };
      delete next[key];
      return { controls: next };
    }),
}));
