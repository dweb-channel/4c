import QRCode from "qrcode";
import type { PairingSessionResponse } from "../../../services/api/companion";
import type { MembershipState, RemoteAccessState } from "../../../types";

const QR_QUIET_ZONE = 3;

export function buildQrSvgData(value: string): { size: number; path: string } | null {
  const content = value.trim();
  if (!content) return null;
  try {
    const qr = QRCode.create(content, { errorCorrectionLevel: "M" });
    const count = qr.modules.size;
    const parts: string[] = [];
    for (let row = 0; row < count; row += 1) {
      for (let col = 0; col < count; col += 1) {
        if (qr.modules.get(row, col)) {
          parts.push(`M${col + QR_QUIET_ZONE},${row + QR_QUIET_ZONE}h1v1h-1z`);
        }
      }
    }
    return { size: count + QR_QUIET_ZONE * 2, path: parts.join("") };
  } catch {
    return null;
  }
}

/**
 * 将后端返回的配对会话组装为 iOS / Android 双端通用的 `cccc://pair?...` 深度链接：
 * - 手机端点击该链接可直接唤起 App 并预填配对确认页；
 * - 粘贴到两端的手动输入框也可直接解析（无需用户手动搬运裸 JSON）。
 */
export function buildPairingDeepLink(session: PairingSessionResponse): string {
  const raw = session.qr_payload.trim();
  if (raw.toLowerCase().startsWith("cccc://pair")) {
    return raw;
  }

  let parsed: Record<string, unknown> | null = null;
  if (raw.startsWith("{")) {
    try {
      const obj = JSON.parse(raw);
      if (obj && typeof obj === "object" && !Array.isArray(obj)) {
        parsed = obj as Record<string, unknown>;
      }
    } catch {
      parsed = null;
    }
  }

  const pickStr = (key: string, fallback?: string | null): string => {
    const fromJson = parsed?.[key];
    if (typeof fromJson === "string" && fromJson.trim()) return fromJson.trim();
    return typeof fallback === "string" ? fallback.trim() : "";
  };

  const hostId = pickStr("host_id", session.host_id);
  const pairingId = pickStr("pairing_id", session.pairing_id);
  const pairingCode = pickStr("pairing_code", session.pairing_code);
  if (!hostId || !pairingId || !pairingCode) {
    return raw;
  }

  const params = new URLSearchParams();
  params.set("v", String(parsed?.v ?? 1));
  params.set("host_id", hostId);
  const hostPublicKey = pickStr("host_public_key", session.host_public_key);
  if (hostPublicKey) params.set("host_public_key", hostPublicKey);
  params.set("pairing_id", pairingId);
  params.set("pairing_code", pairingCode);

  const baseUrl = pickStr("base_url", session.base_url);
  if (baseUrl && session.lan_reachable !== false) {
    params.set("base_url", baseUrl);
  }
  const relayUrl = pickStr("relay_url", session.relay_url);
  if (relayUrl) params.set("relay_url", relayUrl);
  const hostE2eeKey = pickStr("host_e2ee_public_key", session.host_e2ee_public_key);
  if (hostE2eeKey) params.set("host_e2ee_public_key", hostE2eeKey);

  const label = pickStr("label", session.label);
  if (label) params.set("label", label);
  const scopes = Array.isArray(parsed?.scopes)
    ? parsed.scopes.filter((s): s is string => typeof s === "string" && s.trim().length > 0)
    : session.scopes;
  if (scopes.length > 0) params.set("scopes", scopes.join(","));

  const expiresAt = pickStr("expires_at", session.expires_at);
  if (expiresAt) params.set("expires_at", expiresAt);

  return `cccc://pair?${params.toString()}`;
}

/** 校验用户手动填写的手机访问地址：必须为非本机回环的 http:// 或 https:// 地址。 */
export function isValidPhoneReachableUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
    const host = parsed.hostname.replace(/^\[|\]$/g, "").toLowerCase();
    if (
      !host ||
      host === "localhost" ||
      host === "127.0.0.1" ||
      host === "::1" ||
      host === "0.0.0.0"
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

/** 判断当前实例是否已激活 CCCC Reach 通道（激活时修改局域网远程配置会被后端拒绝）。 */
export function isReachActive(
  remote: RemoteAccessState | null | undefined,
  membership?: MembershipState | null,
): boolean {
  const reachProvider = remote?.provider === "reach";
  const remoteReachRunning =
    reachProvider &&
    (remote.enabled ||
      remote.status === "running" ||
      Boolean(
        (remote.diagnostics as { reach_helper_running?: boolean } | null)?.reach_helper_running,
      ));
  const membershipReachActive = Boolean(
    membership &&
    (membership.reach_enabled ||
      membership.reach_status === "online" ||
      membership.reach_status === "connecting" ||
      membership.cloudflared?.running),
  );
  return remoteReachRunning || membershipReachActive;
}

/**
 * 自动从远程访问配置与 CCCC Reach 状态中提取手机可直接访问的非回环 URL：
 * - 优先使用已运行状态的 `endpoint`、已配置的 `web_public_url`、以及 Reach 的 `membership.web_url`；
 * - 跳过 `127.0.0.1` / `localhost` / `0.0.0.0` 等无效地址，保留原有局域网自动探测链路。
 */
export function resolveConfiguredReachableUrl(
  remote: RemoteAccessState | null | undefined,
  membership?: MembershipState | null,
): string | undefined {
  const candidates: Array<string | null | undefined> = [];
  const reachActive = isReachActive(remote, membership);

  if (remote) {
    if (remote.status === "running" && !remote.restart_required) {
      candidates.push(remote.endpoint);
    }
    if (remote.enabled || remote.status === "running" || reachActive) {
      candidates.push(
        remote.config?.web_public_url,
        remote.diagnostics?.web_public_url,
        remote.diagnostics?.live_remote_url,
        remote.diagnostics?.desired_remote_url,
      );
    }
  }

  if (membership && (reachActive || membership.in_reach || membership.reach_status === "online")) {
    candidates.push(membership.web_url);
  }

  for (const candidate of candidates) {
    if (typeof candidate === "string" && isValidPhoneReachableUrl(candidate)) {
      return candidate.trim().replace(/\/+$/, "");
    }
  }
  return undefined;
}

export function formatPairingCountdown(seconds: number): string {
  const clamped = Math.max(0, Math.floor(seconds));
  const mins = Math.floor(clamped / 60);
  const secs = clamped % 60;
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function secondsUntilIso(iso: string, nowMs: number): number {
  const target = Date.parse(iso);
  if (!Number.isFinite(target)) return 0;
  return Math.max(0, Math.ceil((target - nowMs) / 1000));
}
