import { useCallback, useState } from "react";
import { create } from "zustand";

export const TURN_DISCLOSURE_MAX_ENTRIES = 64;

interface TurnDisclosureState {
  /** 按插入/访问顺序保存最近 64 条回合抽屉的展开态（尾端为最新）。 */
  entries: Map<string, boolean>;
  setOpen: (key: string, open: boolean) => void;
  clear: () => void;
}

/**
 * 生成实时流（InlineLiveTurn）与落盘消息（WorkRhythmBar）共享的回合展开键。
 * 仅在 groupId、actorId 与 turnEventId 均有效时返回非空键，避免无归属消息串台。
 */
export function buildTurnDisclosureKey(
  groupId: string | null | undefined,
  actorId: string | null | undefined,
  turnEventId: string | null | undefined,
): string | null {
  const g = String(groupId || "").trim();
  const a = String(actorId || "").trim();
  const t = String(turnEventId || "").trim();
  if (!g || !a || !t) return null;
  return `${g}:${a}:${t}`;
}

export const useTurnDisclosureStore = create<TurnDisclosureState>((set) => ({
  entries: new Map<string, boolean>(),
  setOpen: (key, open) =>
    set((state) => {
      const normalizedKey = String(key || "").trim();
      if (!normalizedKey) return state;
      const next = new Map(state.entries);
      // 刷新 LRU 顺序：先删后插使当前键移动到队尾。
      next.delete(normalizedKey);
      next.set(normalizedKey, open);
      while (next.size > TURN_DISCLOSURE_MAX_ENTRIES) {
        const oldestKey = next.keys().next().value;
        if (oldestKey === undefined) break;
        next.delete(oldestKey);
      }
      return { entries: next };
    }),
  clear: () => set({ entries: new Map<string, boolean>() }),
}));

/**
 * 跨实时态与落盘态共享单个回合的思考/步骤抽屉展开状态；
 * 若无有效 key（例如老历史无轮次 ID），则自动退化为组件本地 state。
 */
export function useTurnDisclosure(
  key: string | null | undefined,
  defaultOpen = false,
): [boolean, (next: boolean | ((prev: boolean) => boolean)) => void] {
  const normalizedKey = key ? String(key).trim() : "";
  const [localOpen, setLocalOpen] = useState(defaultOpen);
  const storedOpen = useTurnDisclosureStore((state) =>
    normalizedKey ? state.entries.get(normalizedKey) : undefined,
  );
  const setStoredOpen = useTurnDisclosureStore((state) => state.setOpen);

  const open = normalizedKey ? (storedOpen ?? defaultOpen) : localOpen;
  const setOpen = useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      if (!normalizedKey) {
        setLocalOpen((prev) => (typeof next === "function" ? next(prev) : next));
        return;
      }
      const current = useTurnDisclosureStore.getState().entries.get(normalizedKey) ?? defaultOpen;
      const resolved = typeof next === "function" ? next(current) : next;
      setStoredOpen(normalizedKey, resolved);
    },
    [defaultOpen, normalizedKey, setStoredOpen],
  );

  return [open, setOpen];
}
