import { useEffect } from "react";
import type { Summary } from "./usePendingSummary";

/**
 * The number for the installed app's icon badge: requests that need the user,
 * across every group. Null when any group's count is not known right now,
 * so an uncertain moment never clears or changes the badge.
 */
export function appBadgeCount(summaries: Record<string, Summary>): number | null {
  let total = 0;
  for (const summary of Object.values(summaries)) {
    if (summary.state !== "fresh" || summary.pending === null) return null;
    const extra = summary.urgentExtra && summary.urgentExtra > 0 ? summary.urgentExtra : 0;
    if (!summary.unattended) {
      total += summary.pending + extra;
    } else if (summary.unattended.state === "fresh") {
      // With unattended mode, Chet answers some requests: count only the user's.
      total += summary.unattended.needsUser + extra;
    } else {
      return null;
    }
  }
  return total;
}

type BadgeNavigator = Navigator & {
  setAppBadge?: (count?: number) => Promise<void>;
  clearAppBadge?: () => Promise<void>;
};

/** Mirrors the "waiting for you" count on the app icon where browsers support it. */
export function useAppBadge(enabled: boolean, summaries: Record<string, Summary>): void {
  const count = enabled ? appBadgeCount(summaries) : 0;
  useEffect(() => {
    const badge = navigator as BadgeNavigator;
    if (typeof badge.setAppBadge !== "function" || count === null) return;
    const done = count > 0 ? badge.setAppBadge(count) : badge.clearAppBadge?.();
    void done?.catch(() => {});
  }, [count]);
}
