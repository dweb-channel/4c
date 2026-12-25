import { useEffect, useState } from "react";
import { fetchAcpPlugins, type AcpPluginSummary } from "../../../services/api/acpPlugins";

/**
 * 新建与编辑弹窗共用的本地 ACP 插件扫描 Hook：
 * 仅在弹窗打开且选中 `acp_plugin` 时请求，自动回退已持久化的插件 ID 或首个可用插件。
 */
export function useAcpPlugins({
  isOpen,
  runtime,
  persistedPluginId,
}: {
  isOpen: boolean;
  runtime: string;
  persistedPluginId?: string;
}) {
  const [acpPlugins, setAcpPlugins] = useState<AcpPluginSummary[]>([]);
  const [acpPluginsLoading, setAcpPluginsLoading] = useState(false);
  const [acpPluginId, setAcpPluginId] = useState(() => persistedPluginId || "");

  useEffect(() => {
    if (!isOpen || runtime !== "acp_plugin") return;
    let alive = true;
    const abort = new AbortController();
    setAcpPluginsLoading(true);
    void fetchAcpPlugins(abort.signal)
      .then((res) => {
        if (!alive) return;
        const list = res.ok && Array.isArray(res.result.plugins) ? res.result.plugins : [];
        setAcpPlugins(list);
        setAcpPluginId((prev) => {
          if (prev && list.some((item) => item.id === prev)) return prev;
          const persisted = String(persistedPluginId || "").trim();
          if (persisted) return persisted;
          return list.find((item) => item.available)?.id ?? list[0]?.id ?? "";
        });
      })
      .catch(() => {
        if (alive) setAcpPlugins([]);
      })
      .finally(() => {
        if (alive) setAcpPluginsLoading(false);
      });
    return () => {
      alive = false;
      abort.abort();
    };
  }, [isOpen, runtime, persistedPluginId]);

  return { acpPlugins, acpPluginsLoading, acpPluginId, setAcpPluginId };
}
