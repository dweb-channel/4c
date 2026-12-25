import { useTranslation } from "react-i18next";
import type { AcpPluginSummary } from "../../../services/api/acpPlugins";
import { useGroupStore } from "../../../stores";
import { SUPPORTED_RUNTIMES, type RuntimeMode, type SupportedRuntime } from "../../../types";
import {
  runtimeCatalogCategory,
  runtimeIsWebModel,
  runtimeSupportsModeSelection,
} from "../../../utils/runtimeCapabilities";
import { AcpPluginPicker } from "../AcpPluginPicker";
import { AcpRuntimeMode } from "../AcpRuntimeMode";
import { RuntimeModelPicker } from "../RuntimeModelPicker";
import { OpenCodeManagedModelHint } from "../RuntimeProfileControls";
import { RuntimeSelector } from "../RuntimeSelector";
import { isModelRuntime } from "../runtimeModelCommand";

/**
 * 新建与编辑弹窗共用的自定义运行时选择与模式配置收口组件：
 * 优先消费 `/api/v1/runtimes` 下发的单源能力元数据（`supported_modes` / `category`），
 * 冷启动或测试夹具未下发时自动回退到静态默认规则。
 */
export function ActorRuntimeFields({
  runtime,
  runtimeMode,
  category,
  modelCommand,
  disabled,
  acpPlugins,
  acpPluginsLoading,
  acpPluginId,
  onSelectRuntime,
  onChangeRuntimeMode,
  onChangeModelCommand,
  onChangeAcpPluginId,
}: {
  runtime: SupportedRuntime;
  runtimeMode: RuntimeMode;
  category: "managed" | "web";
  modelCommand: string;
  disabled: boolean;
  acpPlugins: AcpPluginSummary[];
  acpPluginsLoading: boolean;
  acpPluginId: string;
  onSelectRuntime: (next: SupportedRuntime) => void;
  onChangeRuntimeMode: (mode: RuntimeMode) => void;
  onChangeModelCommand: (command: string) => void;
  onChangeAcpPluginId: (id: string) => void;
}) {
  const { t } = useTranslation("actors");
  const runtimes = useGroupStore((s) => s.runtimes);
  const isPluginRuntime = runtimeCatalogCategory(runtime, runtimes) === "plugin";

  return (
    <div>
      <RuntimeSelector
        quietWhenDetected
        showHint={false}
        className="w-full rounded-lg border px-3 py-2 text-sm min-h-[44px] pointer-fine:min-h-9 pointer-fine:py-1.5 transition-colors glass-input text-[var(--color-text-primary)]"
        value={runtime}
        runtimeMode={runtimeMode}
        disabled={disabled}
        allowedRuntimes={SUPPORTED_RUNTIMES.filter(
          (item) => runtimeIsWebModel(item, runtimes) === (category === "web"),
        )}
        onChange={(value) => onSelectRuntime(value as SupportedRuntime)}
        ariaLabel={t("runtime")}
      />
      <OpenCodeManagedModelHint runtime={runtime} />
      {isModelRuntime(runtime) && (runtime === "antigravity" || runtimeMode !== "acp") ? (
        <RuntimeModelPicker
          runtime={runtime}
          command={modelCommand}
          disabled={disabled}
          onCommandChange={onChangeModelCommand}
        />
      ) : null}
      {isPluginRuntime ? (
        <AcpPluginPicker
          plugins={acpPlugins}
          loading={acpPluginsLoading}
          value={acpPluginId}
          disabled={disabled}
          onChange={onChangeAcpPluginId}
        />
      ) : (
        runtimeSupportsModeSelection(runtime, runtimes) && (
          <AcpRuntimeMode
            runtime={runtime}
            value={runtimeMode}
            onChange={onChangeRuntimeMode}
            disabled={disabled}
          />
        )
      )}
    </div>
  );
}
