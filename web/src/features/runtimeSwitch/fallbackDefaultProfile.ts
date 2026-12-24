import type { ApiResponse } from "../../services/api";
import type { ProfileScope } from "../../services/api/actors";
import {
  isRetiredRuntime,
  isWebModelRuntime,
  type ActorProfile,
  type RuntimeInfo,
} from "../../types";
import { actorProfileIdentityKey } from "../../utils/actorProfiles";
import { runtimeDisplayLabel } from "./fallbackSwitch";

/** 下拉中「直接选本机运行时（保存时按需创建/复用默认 Profile）」的值前缀。 */
export const FALLBACK_RUNTIME_VALUE_PREFIX = "runtime:";
const DEFAULT_FALLBACK_PROFILE_ID_PREFIX = "fallback-default-";

export function encodeFallbackRuntimeValue(runtime: string): string {
  return `${FALLBACK_RUNTIME_VALUE_PREFIX}${String(runtime || "")
    .trim()
    .toLowerCase()}`;
}

export function isFallbackRuntimeValue(value: string | null | undefined): boolean {
  return String(value || "").startsWith(FALLBACK_RUNTIME_VALUE_PREFIX);
}

export function parseFallbackRuntimeValue(value: string | null | undefined): string {
  const raw = String(value || "").trim();
  if (!raw.startsWith(FALLBACK_RUNTIME_VALUE_PREFIX)) return "";
  return raw.slice(FALLBACK_RUNTIME_VALUE_PREFIX.length).trim().toLowerCase();
}

/** 稳定默认备用 Profile ID（不按名称匹配，避免重复创建或误覆盖用户修改）。 */
export function fallbackDefaultProfileId(runtime: string): string {
  const normalized = String(runtime || "")
    .trim()
    .toLowerCase();
  return `${DEFAULT_FALLBACK_PROFILE_ID_PREFIX}${normalized}`;
}

/**
 * 过滤可作为「额度用完时改用」直选的本机运行时：
 * - 本机已安装（available === true）；
 * - 排除 custom（需手写命令）、Web Model 与已退役运行时；
 * - 排除与当前主配置相同的运行时。
 */
export function fallbackEligibleRuntimes(
  runtimes: readonly RuntimeInfo[],
  primaryRuntime: string | null | undefined,
): RuntimeInfo[] {
  const primary = String(primaryRuntime || "")
    .trim()
    .toLowerCase();
  const seen = new Set<string>();
  const result: RuntimeInfo[] = [];
  for (const item of runtimes) {
    const rt = String(item.name || "")
      .trim()
      .toLowerCase();
    if (!rt || seen.has(rt)) continue;
    if (!item.available) continue;
    if (rt === "custom" || isWebModelRuntime(rt) || isRetiredRuntime(rt)) continue;
    if (primary && rt === primary) continue;
    seen.add(rt);
    result.push(item);
  }
  return result;
}

/** 从下拉选项值（`runtime:<rt>` 或 Profile 复合键）解析出对应的目标运行时。 */
export function resolveFallbackSelectionRuntime(
  value: string | null | undefined,
  profiles: readonly ActorProfile[],
): string {
  const trimmed = String(value || "").trim();
  if (!trimmed) return "";
  if (isFallbackRuntimeValue(trimmed)) {
    return parseFallbackRuntimeValue(trimmed);
  }
  const matched = profiles.find((item) => actorProfileIdentityKey(item) === trimmed);
  return String(matched?.runtime || "")
    .trim()
    .toLowerCase();
}

function isDefaultFallbackIdForRuntime(profileId: string, runtime: string): boolean {
  const baseId = fallbackDefaultProfileId(runtime);
  return profileId === baseId || profileId.startsWith(`${baseId}-`);
}

function matchesTargetScope(profile: ActorProfile, scope: ProfileScope, ownerId: string): boolean {
  const pScope = (profile.scope || "global") as ProfileScope;
  const pOwner = String(profile.owner_id || "").trim();
  if (pScope !== scope) return false;
  return scope === "global" ? true : pOwner === ownerId;
}

/**
 * 查找可复用的默认备用 Profile：
 * - 严格按稳定 ID 前缀匹配，且必须校验 `profile.runtime === runtime`；
 * - 优先匹配精确的 `fallback-default-<runtime>`，其次匹配带后缀的同运行时默认 Profile；
 * - 非管理员若全局已有同 ID 的默认 Profile 也可直接只读复用，不重复新建。
 */
export function findReusableDefaultFallbackProfile(
  profiles: readonly ActorProfile[],
  runtime: string,
  preferredScope: ProfileScope = "global",
  ownerId = "",
): ActorProfile | null {
  const normalizedRuntime = String(runtime || "")
    .trim()
    .toLowerCase();
  if (!normalizedRuntime) return null;
  const baseId = fallbackDefaultProfileId(normalizedRuntime);
  const candidates = profiles.filter((profile) => {
    const id = String(profile.id || "").trim();
    const rt = String(profile.runtime || "")
      .trim()
      .toLowerCase();
    return rt === normalizedRuntime && isDefaultFallbackIdForRuntime(id, normalizedRuntime);
  });
  if (candidates.length === 0) return null;

  const exactPreferred = candidates.find(
    (p) => p.id === baseId && matchesTargetScope(p, preferredScope, ownerId),
  );
  if (exactPreferred) return exactPreferred;

  const suffixedPreferred = candidates.find((p) => matchesTargetScope(p, preferredScope, ownerId));
  if (suffixedPreferred) return suffixedPreferred;

  // 非管理员在自己范围没找到时，可只读复用全局已有的默认备用 Profile。
  const exactGlobal = candidates.find(
    (p) => p.id === baseId && matchesTargetScope(p, "global", ""),
  );
  if (exactGlobal) return exactGlobal;

  return candidates.find((p) => matchesTargetScope(p, "global", "")) || null;
}

function nextNonConflictingDefaultId(
  profiles: readonly ActorProfile[],
  runtime: string,
  scope: ProfileScope,
  ownerId: string,
): string {
  const baseId = fallbackDefaultProfileId(runtime);
  const occupied = new Set(
    profiles
      .filter((p) => matchesTargetScope(p, scope, ownerId))
      .map((p) => String(p.id || "").trim()),
  );
  if (!occupied.has(baseId)) return baseId;
  for (let i = 2; i < 100; i += 1) {
    const candidate = `${baseId}-${i}`;
    if (!occupied.has(candidate)) return candidate;
  }
  return `${baseId}-${Date.now().toString(36).slice(-4)}`;
}

/**
 * 保存成员时按需复用或创建对应运行时的默认备用 Profile：
 * - 已存在（含本次失败重试缓存）时直接复用，绝不调用 saveProfile 覆盖用户修改；
 * - 如果原有 `fallback-default-<runtime>` 被用户手动改成了其他运行时，换用不冲突的新 ID 创建；
 * - 无全局权限的用户自动落在自己 `scope: "user"` 范围内。
 */
export async function resolveOrCreateDefaultFallbackProfile(args: {
  runtime: string;
  runtimes: readonly RuntimeInfo[];
  profiles: readonly ActorProfile[];
  ensuredCache?: Map<string, ActorProfile>;
  isWebAdmin: boolean | null;
  fetchWebAccessSession: () => Promise<
    ApiResponse<{
      web_access_session?: { user_id?: string | null; current_browser_signed_in?: boolean } | null;
    }>
  >;
  saveProfile: (
    profile: Record<string, unknown>,
    expectedRevision?: number,
  ) => Promise<ApiResponse<{ profile: ActorProfile }>>;
  myProfilesLoginRequiredMessage: string;
  createFailedMessage: string;
}): Promise<{ profile: ActorProfile; created: boolean }> {
  const {
    runtime,
    runtimes,
    profiles,
    ensuredCache,
    isWebAdmin,
    fetchWebAccessSession,
    saveProfile,
    myProfilesLoginRequiredMessage,
    createFailedMessage,
  } = args;
  const normalizedRuntime = String(runtime || "")
    .trim()
    .toLowerCase();
  if (!normalizedRuntime) {
    throw new Error(createFailedMessage);
  }

  // 合并服务器列表与本会话已创建缓存，避免成员保存失败重试时重复创建。
  const mergedProfiles: ActorProfile[] = [...profiles];
  if (ensuredCache) {
    const seenKeys = new Set(mergedProfiles.map((p) => actorProfileIdentityKey(p)));
    for (const cached of ensuredCache.values()) {
      const key = actorProfileIdentityKey(cached);
      if (!seenKeys.has(key)) {
        seenKeys.add(key);
        mergedProfiles.push(cached);
      }
    }
  }

  const scope: ProfileScope = isWebAdmin === false ? "user" : "global";
  let ownerId = "";
  if (scope === "user") {
    const sessionResp = await fetchWebAccessSession();
    const userId = sessionResp.ok
      ? String(sessionResp.result?.web_access_session?.user_id || "").trim()
      : "";
    if (!userId) {
      throw new Error(myProfilesLoginRequiredMessage);
    }
    ownerId = userId;
  }

  const existing = findReusableDefaultFallbackProfile(
    mergedProfiles,
    normalizedRuntime,
    scope,
    ownerId,
  );
  if (existing) {
    ensuredCache?.set(`${scope}:${ownerId}:${normalizedRuntime}`, existing);
    return { profile: existing, created: false };
  }

  const targetId = nextNonConflictingDefaultId(mergedProfiles, normalizedRuntime, scope, ownerId);
  const runtimeInfo = runtimes.find(
    (item) =>
      String(item.name || "")
        .trim()
        .toLowerCase() === normalizedRuntime,
  );
  const displayName =
    String(runtimeInfo?.display_name || "").trim() ||
    runtimeDisplayLabel(normalizedRuntime) ||
    normalizedRuntime;

  const resp = await saveProfile({
    id: targetId,
    name: displayName,
    scope,
    owner_id: ownerId,
    runtime: normalizedRuntime,
    command: "",
    submit: "enter",
    env: {},
  });
  if (!resp.ok || !resp.result?.profile) {
    throw new Error(resp.ok ? createFailedMessage : resp.error?.message || createFailedMessage);
  }
  const createdProfile = resp.result.profile;
  ensuredCache?.set(`${scope}:${ownerId}:${normalizedRuntime}`, createdProfile);
  return { profile: createdProfile, created: true };
}
