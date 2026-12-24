import { createContext, useContext } from "react";
import type { FurtherChet } from "../../services/api/chets";

/** The Chet a panel shows, when it is one the user added; null for the first. */
export const ChetScopeContext = createContext<FurtherChet | null>(null);

export const useChetScope = () => useContext(ChetScopeContext);

export const useChetName = () => useContext(ChetScopeContext)?.name ?? "Chet";

/** Every Chet's panel stays mounted, so an added one's element IDs carry its own. */
export function useChetDomId(): (id: string) => string {
  const further = useContext(ChetScopeContext)?.id;
  return (id) => (further ? `${id}-${further}` : id);
}
