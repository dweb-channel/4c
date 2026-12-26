import { useCallback, useEffect, useRef, useState } from "react";
import { fetchAutomation, manageAutomation } from "../../services/api/context";
import type { GroupAutomation } from "../../types";

const REFRESH_MS = 20_000;

type Loaded = {
  automation: GroupAutomation | null;
  failed: boolean;
  /** Milliseconds the Host's clock is ahead of this page's. */
  clockAhead: number;
};

function loaded(automation: GroupAutomation): Loaded {
  const serverNow = Date.parse(automation.server_now ?? "");
  return {
    automation,
    failed: false,
    clockAhead: Number.isNaN(serverNow) ? 0 : serverNow - Date.now(),
  };
}

/** The timers of some Groups, kept current while they are on screen. */
export function useGroupTimers(groupIds: readonly string[]) {
  const key = groupIds.join("\n");
  const [byGroup, setByGroup] = useState<Record<string, Loaded>>({});
  const [saveFailed, setSaveFailed] = useState(false);
  const mounted = useRef(true);
  /** A read that started before a write must not undo it. */
  const writes = useRef(0);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    const at = writes.current;
    await Promise.all(
      key
        .split("\n")
        .filter(Boolean)
        .map(async (groupId) => {
          const response = await fetchAutomation(groupId);
          if (!mounted.current || at !== writes.current) return;
          setByGroup((current) => ({
            ...current,
            [groupId]: response.ok
              ? loaded(response.result)
              : {
                  automation: current[groupId]?.automation ?? null,
                  failed: true,
                  clockAhead: current[groupId]?.clockAhead ?? 0,
                },
          }));
        }),
    );
  }, [key]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const setEnabled = useCallback(
    async (groupId: string, ruleId: string, enabled: boolean) => {
      const show = (value: boolean) =>
        setByGroup((current) => {
          const automation = current[groupId]?.automation;
          if (!automation) return current;
          const rules = automation.ruleset.rules.map((rule) =>
            rule.id === ruleId ? { ...rule, enabled: value } : rule,
          );
          return {
            ...current,
            [groupId]: {
              ...current[groupId],
              automation: { ...automation, ruleset: { ...automation.ruleset, rules } },
            },
          };
        });
      writes.current += 1;
      setSaveFailed(false);
      show(enabled);
      const response = await manageAutomation(groupId, [
        { type: "set_rule_enabled", rule_id: ruleId, enabled },
      ]);
      if (!mounted.current) return;
      writes.current += 1;
      if (!response.ok) {
        show(!enabled);
        setSaveFailed(true);
      }
      // The next run is worked out by the daemon.
      void refresh();
    },
    [refresh],
  );

  return { byGroup, saveFailed, refresh, setEnabled };
}
