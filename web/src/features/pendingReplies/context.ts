import { createContext } from "react";
import type { NeedsYouState, Summary } from "./usePendingSummary";

export const PendingSummaryContext = createContext<{
  summaries: Record<string, Summary>;
  needsYou?: NeedsYouState;
  refresh: () => void;
} | null>(null);
