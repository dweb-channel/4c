import * as api from "../../services/api";
import {
  isRetiredRuntime,
  isWebModelRuntime,
  RUNTIME_INFO,
  type Actor,
  type ActorProfile,
  type SupportedRuntime,
} from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { getTerminalProgramReport } from "../../utils/terminalProgramStatus";
import { joinRuntimeSentences, runtimeSwitchErrorMessage } from "./runtimeSwitchOutcome";
import { refreshRuntimeSwitchGroup } from "./runtimeSwitchState";

export type FallbackTranslate = (key: string, params?: Record<string, unknown>) => string;

/** 成员是否支持配置备用 Runtime Profile（首版仅托管型非 Web Model 成员支持）。 */
export function actorSupportsFallback(
  actor: Pick<Actor, "external_session_id" | "runtime" | "fallback_active"> | null | undefined,
): boolean {
  if (!actor) return false;
  if (actor.fallback_active) return true;
  if (String(actor.external_session_id || "").trim()) return false;
  return !isWebModelRuntime(actor.runtime);
}

/** 成员是否已绑定备用 Profile。 */
export function actorHasFallbackProfile(
  actor: Pick<Actor, "fallback_profile_id"> | null | undefined,
): boolean {
  return Boolean(String(actor?.fallback_profile_id || "").trim());
}

/** 构造成员当前绑定备用 Profile 的唯一复合键（与 SelectCombobox value 对齐）。 */
export function actorFallbackProfileKey(
  actor:
    | Pick<Actor, "fallback_profile_id" | "fallback_profile_scope" | "fallback_profile_owner">
    | null
    | undefined,
): string {
  const id = String(actor?.fallback_profile_id || "").trim();
  if (!id) return "";
  return actorProfileIdentityKey({
    id,
    scope: actor?.fallback_profile_scope || "global",
    owner_id: actor?.fallback_profile_owner || "",
  });
}

/**
 * 过滤可作为备用的 Runtime Profile：
 * - 排除 Web Model（非托管进程）与已退役运行时；
 * - 首版要求备用与主配置的 runtime 不同，避免同运行时会话目录冲突。
 */
export function fallbackProfileCandidates(
  profiles: readonly ActorProfile[],
  primaryRuntime: string | null | undefined,
): ActorProfile[] {
  const primary = String(primaryRuntime || "")
    .trim()
    .toLowerCase();
  return profiles.filter((profile) => {
    const rt = String(profile.runtime || "")
      .trim()
      .toLowerCase();
    if (!rt || isWebModelRuntime(rt) || isRetiredRuntime(rt)) return false;
    if (primary && rt === primary) return false;
    return true;
  });
}

/** 成员是否正处于工作状态（此时切换会中断当前这一轮）。 */
export function isActorCurrentlyWorking(
  actor:
    | Pick<
        Actor,
        | "running"
        | "effective_working_state"
        | "effective_working_reason"
        | "terminal_program_status"
      >
    | null
    | undefined,
): boolean {
  if (!actor) return false;
  if (
    String(actor.effective_working_state || "")
      .trim()
      .toLowerCase() === "working"
  ) {
    return true;
  }
  return getTerminalProgramReport(actor)?.state === "working";
}

/** 成员当前用量窗口中是否已有任一窗口达到上限（100% / reached）。 */
export function hasReachedUsageLimit(
  actor: Pick<Actor, "usage_limits"> | null | undefined,
): boolean {
  const windows = actor?.usage_limits?.windows;
  if (!Array.isArray(windows) || windows.length === 0) return false;
  return windows.some((window) => Boolean(window?.reached));
}

/** 解析运行时的可读标签（优先 RUNTIME_INFO）。 */
export function runtimeDisplayLabel(runtime: string | null | undefined): string {
  const key = String(runtime || "").trim() as SupportedRuntime;
  if (!key) return "";
  return RUNTIME_INFO[key]?.label || key;
}

const DEFAULT_FALLBACK_ID_PREFIX = "fallback-default-";

/**
 * 同步从稳定默认备用 Profile ID（`fallback-default-<runtime>`）兜底推断可读名称；
 * 自定义 Profile ID 返回空串，避免把内部 ID 暴露给用户。
 */
export function inferFallbackProfileLabel(fallbackProfileId: string | null | undefined): string {
  const id = String(fallbackProfileId || "")
    .trim()
    .toLowerCase();
  if (!id.startsWith(DEFAULT_FALLBACK_ID_PREFIX)) return "";
  const rest = id.slice(DEFAULT_FALLBACK_ID_PREFIX.length);
  if (!rest) return "";
  const runtimeKey = Object.keys(RUNTIME_INFO)
    .sort((a, b) => b.length - a.length)
    .find((rt) => rest === rt || rest.startsWith(`${rt}-`));
  if (!runtimeKey) return "";
  if (runtimeKey === "antigravity") return "Antigravity";
  return runtimeDisplayLabel(runtimeKey);
}

/**
 * 将后端提供的 RFC 3339 恢复时间格式化为用户本地时区短时间：
 * - 与当前日期同日：仅显示 `HH:MM`（如 `10:40`）；
 * - 跨日同一年：带月日（中文/日文 `12月26日 20:00`，英文 `Dec 26, 20:00`），避免 7 天额度窗口误判为今天；
 * - 跨年：带年份（如 `2027年1月2日 08:00`）。
 */
export function formatFallbackResetLocalTime(
  isoStr: string | null | undefined,
  options?: { now?: Date; locale?: string },
): string {
  const raw = String(isoStr || "").trim();
  if (!raw) return "";
  const date = new Date(raw);
  if (Number.isNaN(date.getTime())) return "";
  const now = options?.now ?? new Date();
  const locale = String(
    options?.locale ||
      (typeof document !== "undefined" ? document.documentElement?.lang : "") ||
      (typeof navigator !== "undefined" ? navigator.language : "") ||
      "en",
  ).trim();
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  const timePart = `${hh}:${mm}`;

  const sameYear = date.getFullYear() === now.getFullYear();
  const sameDay =
    sameYear && date.getMonth() === now.getMonth() && date.getDate() === now.getDate();
  if (sameDay) {
    return timePart;
  }

  const lowerLocale = locale.toLowerCase();
  if (lowerLocale.startsWith("zh") || lowerLocale.startsWith("ja")) {
    const monthDay = `${date.getMonth() + 1}月${date.getDate()}日`;
    return sameYear ? `${monthDay} ${timePart}` : `${date.getFullYear()}年${monthDay} ${timePart}`;
  }

  const datePart = new Intl.DateTimeFormat(locale || "en", {
    ...(sameYear ? {} : { year: "numeric" }),
    month: "short",
    day: "numeric",
  }).format(date);
  return `${datePart}, ${timePart}`;
}

export interface FallbackHeaderStatus {
  tone: "sky" | "emerald" | "amber";
  text: string;
  compactText: string;
  recovered: boolean;
}

/**
 * 依据后端投影字段生成顶栏备用原因或恢复提醒（不在前端自行推算恢复时间）：
 * - 手动切换且未进入恢复提醒时返回 null，不显示额度原因；
 * - billing_error（余额用完）不显示恢复时间，也不显示已恢复提醒；
 * - usage_limit 自动切换显示「<主引擎> 额度用完，10:40 恢复」（跨日带日期），恢复后在同一位置变为可切回提醒。
 */
export function describeFallbackHeaderStatus(
  actor:
    | Pick<
        Actor,
        | "fallback_active"
        | "primary_runtime"
        | "fallback_trigger"
        | "fallback_reason"
        | "fallback_resets_at"
        | "fallback_primary_recovered"
      >
    | null
    | undefined,
  t: FallbackTranslate,
  options?: { now?: Date; locale?: string },
): FallbackHeaderStatus | null {
  if (!actor?.fallback_active) return null;
  const primary = runtimeDisplayLabel(actor.primary_runtime) || t("fallback.restorePrimary");

  if (actor.fallback_primary_recovered && actor.fallback_reason !== "billing_error") {
    return {
      tone: "emerald",
      text: t("fallback.primaryRecovered", { primary }),
      compactText: t("fallback.primaryRecoveredCompact"),
      recovered: true,
    };
  }

  if (actor.fallback_trigger !== "auto") {
    return null;
  }

  if (actor.fallback_reason === "billing_error") {
    return {
      tone: "amber",
      text: t("fallback.autoBillingError", { primary }),
      compactText: t("fallback.autoBillingCompact"),
      recovered: false,
    };
  }

  const resetTime = formatFallbackResetLocalTime(actor.fallback_resets_at, options);
  if (resetTime) {
    return {
      tone: "sky",
      text: t("fallback.autoQuotaResetsAt", { primary, time: resetTime }),
      compactText: t("fallback.autoQuotaResetsCompact", { time: resetTime }),
      recovered: false,
    };
  }

  return {
    tone: "sky",
    text: t("fallback.autoQuotaExhausted", { primary }),
    compactText: t("fallback.activeBadge"),
    recovered: false,
  };
}

/** 将后端返回的备用切换错误码映射为清晰的人话提示。 */
export function fallbackSwitchErrorMessage(
  error: { code?: string; message?: string },
  t: FallbackTranslate,
): string {
  switch (error.code) {
    case "fallback_not_configured":
      return t("fallback.errors.notConfigured");
    case "fallback_same_runtime":
      return t("fallback.errors.sameRuntime");
    case "fallback_active":
      return t("fallback.errors.activeReadOnly");
    case "fallback_primary_unavailable":
      return t("fallback.errors.primaryUnavailable");
    default: {
      const switchMsg = runtimeSwitchErrorMessage(
        { code: String(error.code || ""), message: String(error.message || "") },
        t,
      );
      if (switchMsg && switchMsg !== String(error.message || "").trim()) return switchMsg;
      return formatDaemonError({
        code: String(error.code || ""),
        message: String(error.message || ""),
      });
    }
  }
}

/** 备用切换已写入但新引擎未启动时的精简结果与原始错误详情。 */
export interface FallbackStartError {
  summary: string;
  detail?: string;
}

/** 按需解析备用 Profile 的可读名称；取不到时退回默认 ID 推断或空串，避免把内部 ID 暴露给用户。 */
export async function resolveFallbackProfileName(
  actor: Pick<Actor, "fallback_profile_id" | "fallback_profile_scope" | "fallback_profile_owner">,
): Promise<string> {
  const id = String(actor.fallback_profile_id || "").trim();
  if (!id) return "";
  try {
    const resp = await api.getProfile(id, {
      scope: actor.fallback_profile_scope || "global",
      ownerId: actor.fallback_profile_owner || "",
    });
    if (!resp.ok) return inferFallbackProfileLabel(id);
    return String(resp.result?.profile?.name || "").trim() || inferFallbackProfileLabel(id);
  } catch {
    return inferFallbackProfileLabel(id);
  }
}

/** 提取后端启动失败的原始详情，折叠在「查看详情」中展示。 */
function formatStartErrorDetail(
  startError: { code?: string; message?: string } | null | undefined,
): string | undefined {
  const message = String(startError?.message || "").trim();
  const code = String(startError?.code || "").trim();
  if (message) return message;
  if (code) return code;
  return undefined;
}

/**
 * 执行一键「切至备用」或「切回主配置」，统一刷新群组成员状态并给出清晰反馈。
 * 供终端顶栏、成员菜单与编辑弹窗共用，避免多处重复状态处理。
 */
export async function executeActorFallbackSwitch(args: {
  groupId: string;
  actor: Actor;
  active: boolean;
  expectedProfileRevision?: number;
  start?: boolean;
  targetLabel?: string;
  t: FallbackTranslate;
  onSuccess?: (result: api.ActorFallbackSwitchResult) => void;
}): Promise<
  | { ok: true; notice: string; startError?: FallbackStartError }
  | { ok: false; error: string; code?: string }
> {
  const { groupId, actor, active, expectedProfileRevision, start, targetLabel, t, onSuccess } =
    args;
  const response = await api.switchActorFallback(groupId, actor.id, {
    active,
    ...(expectedProfileRevision !== undefined
      ? { expected_profile_revision: expectedProfileRevision }
      : {}),
    ...(typeof start === "boolean" ? { start } : {}),
  });
  if (!response.ok) {
    return {
      ok: false,
      code: response.error.code,
      error: fallbackSwitchErrorMessage(response.error, t),
    };
  }

  const trimmedTargetLabel = String(targetLabel || "").trim();
  const [, resolvedProfileName] = await Promise.all([
    refreshRuntimeSwitchGroup(groupId),
    active && !trimmedTargetLabel ? resolveFallbackProfileName(actor) : Promise.resolve(""),
  ]);
  onSuccess?.(response.result);

  const label =
    trimmedTargetLabel ||
    (active ? resolvedProfileName : runtimeDisplayLabel(actor.primary_runtime));

  const primaryNotice =
    response.result.completion === "pending"
      ? t("runtimeSwitch.pending")
      : active
        ? label
          ? t("fallback.switchedToFallbackNamed", { name: label })
          : t("fallback.switchedToFallback")
        : label
          ? t("fallback.restoredPrimaryNamed", { name: label })
          : t("fallback.restoredPrimary");

  if (response.result.start === "error" || response.result.start_error) {
    const summary = active
      ? label
        ? t("fallback.switchedStartFailedNamed", { name: label })
        : t("fallback.switchedStartFailed")
      : label
        ? t("fallback.restoredStartFailedNamed", { name: label })
        : t("fallback.restoredStartFailed");
    const detail = formatStartErrorDetail(response.result.start_error);
    return { ok: true, notice: summary, startError: { summary, ...(detail ? { detail } : {}) } };
  }

  const notices = [primaryNotice];
  if (response.result.start === "pending") {
    notices.push(t("runtimeSwitch.startPending"));
  }
  return { ok: true, notice: joinRuntimeSentences(notices) };
}
