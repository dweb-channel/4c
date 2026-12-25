import { useEffect, useMemo, useState } from "react";
import * as api from "../../services/api";
import type { Actor, ActorProfile } from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { resolveFallbackSelectionRuntime } from "./fallbackDefaultProfile";

/**
 * 在新增/编辑智能体弹窗中实时只读检查 AGY 对当前选定启动目录的信任状态：
 * - 选中 AGY（无论是本机默认项还是已有 AGY Profile）立即查询；
 * - 切换启动目录或切换备用选项时自动重查，并用 AbortController 防止慢响应覆盖新状态；
 * - 非 AGY 运行时直接返回 undefined，不发请求；
 * - 后端返回 trusted / unknown 时按原值透传，由展示层仅在 untrusted 时提示。
 */
export function useFallbackWorkspaceTrust({
  enabled,
  groupId,
  fallbackValue,
  profiles,
  scopeKey,
  initialTrust,
}: {
  enabled: boolean;
  groupId?: string;
  fallbackValue: string;
  profiles: readonly ActorProfile[];
  scopeKey?: string;
  initialTrust?: Actor["fallback_workspace_trust"];
}): Actor["fallback_workspace_trust"] | undefined {
  const normalizedGroupId = String(groupId || "").trim();
  const selectedProfile = useMemo(
    () => profiles.find((profile) => actorProfileIdentityKey(profile) === fallbackValue) || null,
    [fallbackValue, profiles],
  );
  const targetRuntime = useMemo(
    () => resolveFallbackSelectionRuntime(fallbackValue, profiles),
    [fallbackValue, profiles],
  );
  const shouldInspect = Boolean(enabled && normalizedGroupId && targetRuntime === "antigravity");
  const normalizedScopeKey = String(scopeKey || "").trim();
  const queryKey = shouldInspect
    ? JSON.stringify([
        normalizedGroupId,
        normalizedScopeKey,
        selectedProfile?.id || "",
        selectedProfile?.scope || "",
        selectedProfile?.owner_id || "",
      ])
    : "";

  const [resolved, setResolved] = useState<{
    key: string;
    trust: Actor["fallback_workspace_trust"] | undefined;
  } | null>(null);

  useEffect(() => {
    if (!shouldInspect || !queryKey) return;
    let cancelled = false;
    const controller = new AbortController();

    void api
      .fetchFallbackWorkspaceTrust(
        normalizedGroupId,
        {
          runtime: "antigravity",
          scopeKey: normalizedScopeKey || undefined,
          ...(selectedProfile
            ? {
                profileId: selectedProfile.id,
                profileScope: selectedProfile.scope || "global",
                profileOwner: selectedProfile.owner_id || "",
              }
            : {}),
        },
        { signal: controller.signal },
      )
      .then((resp) => {
        if (cancelled) return;
        if (!resp.ok) {
          setResolved({ key: queryKey, trust: "unknown" });
          return;
        }
        const trust = resp.result?.trust;
        setResolved({
          key: queryKey,
          trust:
            trust === "trusted" || trust === "untrusted" || trust === "unknown" ? trust : undefined,
        });
      })
      .catch(() => {
        if (cancelled) return;
        setResolved({ key: queryKey, trust: "unknown" });
      });

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [normalizedGroupId, normalizedScopeKey, queryKey, selectedProfile, shouldInspect]);

  if (!shouldInspect) return undefined;
  if (resolved && resolved.key === queryKey) return resolved.trust;
  return initialTrust;
}
