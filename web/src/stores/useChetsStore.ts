import { create } from "zustand";
import { fetchChets, type FurtherChet } from "../services/api/chets";
import type { ChetDim } from "../features/chet/chetLifecycle";

/** What one Chet's row in the list shows. */
export type ChetSummary = {
  working: boolean;
  attention: boolean;
  unread: boolean;
  dim: ChetDim | null;
};

interface ChetsState {
  /** The Chets the user added, in the order they were added. */
  chets: FurtherChet[];
  /** By Chet ID, as each one's own session on this page last reported. */
  summaries: Record<string, ChetSummary>;
  refresh: () => Promise<void>;
  report: (id: string, summary: ChetSummary) => void;
}

// Reads overlap; an earlier one that returns last must not undo a newer list.
let requested = 0;
let applied = 0;

export const useChetsStore = create<ChetsState>((set) => ({
  chets: [],
  summaries: {},
  refresh: async () => {
    const read = ++requested;
    const response = await fetchChets();
    if (!response.ok || read < applied) return;
    applied = read;
    const { chets } = response.result;
    const ids = new Set(chets.map((chet) => chet.id));
    set((state) => ({
      chets,
      summaries: Object.fromEntries(Object.entries(state.summaries).filter(([id]) => ids.has(id))),
    }));
  },
  report: (id, summary) => set((state) => ({ summaries: { ...state.summaries, [id]: summary } })),
}));
