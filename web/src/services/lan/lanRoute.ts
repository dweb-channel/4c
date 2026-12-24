import { useSyncExternalStore } from "react";
import { readFrameProof } from "../../features/connect/protocol";
import { LanLink, LanRouteLostError } from "./lanLink";

/**
 * A page opened from the public address asks the host for a direct connection in the
 * background. While one is open, `routeFetch` and `openRouteSocket` use it; whenever it is
 * not, they are the browser's own. Signing in and out always is.
 */
export type RouteState = "none" | "public" | "lan";

const OFFER_URL = "/api/v1/lan_route";
const GATHER_MS = 1500;
const OFFER_MS = 10_000;
const CONNECT_MS = 6000;
/** After a failed try. The page also tries when the network or the page itself comes back. */
const RETRY_MS = [15_000, 60_000, 300_000, 600_000];
/** Between tries that the page or the network asks for. */
const RETRY_SOON_MS = 5000;
/** A socket the route refused opens on the public one, which gives the browser's own answer. */
const REFUSED_MS = 60_000;
const LEFT_CHANNEL = "cccc.lan-route";

let state: RouteState = "none";
let link: LanLink | null = null;
let peer: RTCPeerConnection | null = null;
let run = 0;
let failures = 0;
let triedAt = 0;
let retry: ReturnType<typeof setTimeout> | null = null;
let trying = false;
let authHeaders: () => Record<string, string> = () => ({});
const refused = new Map<string, number>();
const listeners = new Set<() => void>();

function publish(next: RouteState) {
  if (state === next) return;
  state = next;
  for (const listener of [...listeners]) listener();
}

export function routeState(): RouteState {
  return state;
}

export function subscribeRoute(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useRouteState(): RouteState {
  return useSyncExternalStore(subscribeRoute, routeState, routeState);
}

const leftListeners = new Set<() => void>();
/** Called when the person signed in here leaves or changes. */
export function onLeave(listener: () => void) {
  leftListeners.add(listener);
}

/** Loopback and private addresses are already the short way. */
export function isPublicHost(hostname: string): boolean {
  const host = hostname.replace(/^\[|\]$/g, "").toLowerCase();
  if (host === "localhost" || host.endsWith(".localhost") || host.endsWith(".local")) return false;
  if (!host.includes(".") && !host.includes(":")) return false;
  if (host.includes(":")) return !/^(::1?$|f[cd]|fe[89ab]|::ffff:)/.test(host);
  const parts = host.split(".").map(Number);
  if (parts.length !== 4 || parts.some((part) => !Number.isInteger(part))) return true;
  const [a, b] = parts;
  return !(
    a === 127 ||
    a === 10 ||
    a === 0 ||
    (a === 172 && b >= 16 && b < 32) ||
    (a === 192 && b === 168) ||
    (a === 169 && b === 254) ||
    (a === 100 && b >= 64 && b < 128)
  );
}

function wanted(): boolean {
  return (
    typeof RTCPeerConnection === "function" &&
    isPublicHost(window.location.hostname) &&
    // An embedded page's access ends with its frame, which only the ordinary route knows.
    !readFrameProof(window.location)
  );
}

/** Start once the browser is signed in. Returns how to stop. */
export function startLanRoute(headers: () => Record<string, string>): () => void {
  if (!wanted()) return () => undefined;
  const mine = ++run;
  authHeaders = headers;
  failures = 0;
  triedAt = 0;
  publish("public");
  const again = () => {
    if (document.visibilityState === "hidden") return;
    if (link) link.probe();
    else soon();
  };
  window.addEventListener("online", again);
  document.addEventListener("visibilitychange", again);
  // Another tab signed out or changed who is signed in: this route still carries the old one.
  const tabs = typeof BroadcastChannel === "function" ? new BroadcastChannel(LEFT_CHANNEL) : null;
  tabs?.addEventListener("message", () => {
    for (const listener of [...leftListeners]) listener();
    drop();
  });
  void attempt(mine);
  return () => {
    window.removeEventListener("online", again);
    document.removeEventListener("visibilitychange", again);
    tabs?.close();
    if (mine !== run) return;
    run += 1;
    if (retry) clearTimeout(retry);
    retry = null;
    trying = false;
    drop();
    publish("none");
  };
}

/** Who is signed in has changed, so the route opened for the previous one must not go on. */
export function leaveLanRoute() {
  for (const listener of [...leftListeners]) listener();
  if (state === "none") return;
  drop();
  if (typeof BroadcastChannel !== "function") return;
  const tabs = new BroadcastChannel(LEFT_CHANNEL);
  tabs.postMessage("left");
  tabs.close();
}

function drop() {
  link?.close();
  peer?.close();
  peer = null;
}

function soon() {
  if (trying || state !== "public") return;
  if (retry) clearTimeout(retry);
  const mine = run;
  retry = setTimeout(() => void attempt(mine), Math.max(0, triedAt + RETRY_SOON_MS - Date.now()));
}

async function attempt(mine: number) {
  if (mine !== run || trying || link) return;
  if (retry) clearTimeout(retry);
  retry = null;
  trying = true;
  triedAt = Date.now();
  const connection = new RTCPeerConnection();
  peer = connection;
  let outcome: "open" | "failed" | "refused" = "failed";
  try {
    outcome = await connect(connection, mine);
  } catch {
    // Not on the same network, or the host could not be asked. The page works as it is.
  }
  if (mine !== run) {
    connection.close();
    return;
  }
  trying = false;
  if (outcome === "open") {
    failures = 0;
    return;
  }
  connection.close();
  if (peer === connection) peer = null;
  // The host has the route turned off or is older: nothing to wait for on this page.
  if (outcome === "refused") return;
  const wait = RETRY_MS[Math.min(failures, RETRY_MS.length - 1)];
  failures += 1;
  retry = setTimeout(() => void attempt(mine), wait);
}

async function connect(
  connection: RTCPeerConnection,
  mine: number,
): Promise<"open" | "failed" | "refused"> {
  const channel = connection.createDataChannel("cccc", { ordered: true });
  const opened = new Promise<void>((resolve, reject) => {
    channel.addEventListener("open", () => resolve(), { once: true });
    channel.addEventListener("close", () => reject(new Error("closed")), { once: true });
    connection.addEventListener("connectionstatechange", () => {
      if (connection.connectionState === "failed") reject(new Error("failed"));
    });
  });
  // Handled below; a failure while the host is still being asked is not a separate error.
  opened.catch(() => undefined);
  await connection.setLocalDescription();
  await gathered(connection);
  const sdp = connection.localDescription?.sdp ?? "";
  // Some browsers and extensions withhold every local address: the host could not answer.
  if (!/^a=candidate:/m.test(sdp)) return "failed";
  const response = await fetch(OFFER_URL, {
    method: "POST",
    headers: { "content-type": "application/json", ...authHeaders() },
    body: JSON.stringify({ sdp }),
    signal: AbortSignal.timeout(OFFER_MS),
  });
  if ([403, 404, 405].includes(response.status)) return "refused";
  if (!response.ok) return "failed";
  const answer = (await response.json()) as { result?: { sdp?: string } };
  if (mine !== run || !answer.result?.sdp) return "failed";
  await connection.setRemoteDescription({ type: "answer", sdp: answer.result.sdp });
  await within(opened, CONNECT_MS);
  if (mine !== run || peer !== connection) return "failed";
  link = new LanLink(channel, () => {
    link = null;
    connection.close();
    if (peer === connection) peer = null;
    if (mine !== run) return;
    publish("public");
    soon();
  });
  publish("lan");
  return "open";
}

function gathered(connection: RTCPeerConnection): Promise<void> {
  if (connection.iceGatheringState === "complete") return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, GATHER_MS);
    connection.addEventListener("icegatheringstatechange", () => {
      if (connection.iceGatheringState !== "complete") return;
      clearTimeout(timer);
      resolve();
    });
  });
}

function within<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timed out")), ms);
    promise.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

const PUBLIC_ONLY = [
  "/api/v1/web_access",
  "/api/v1/access-tokens",
  "/api/v1/membership",
  OFFER_URL,
];

/** The path to ask the LAN route for, or null when this address is not one it carries. */
function carried(address: string | URL): string | null {
  const url = new URL(address, window.location.href);
  if (url.host !== window.location.host || !url.pathname.startsWith("/api/v1/")) return null;
  if (PUBLIC_ONLY.some((prefix) => url.pathname.startsWith(prefix))) return null;
  return url.pathname + url.search;
}

/** Small answers are read whole here, so one that is cut off can be asked for again. */
const WHOLE_ANSWER = 4 * 1024 * 1024;

/** `fetch` for this instance's API, over the shortest route there is. */
export async function routeFetch(address: string | URL, init: RequestInit = {}): Promise<Response> {
  const over = link;
  const path = over?.open ? carried(address) : null;
  if (!over || path === null) return fetch(address, init);
  const method = (init.method || "GET").toUpperCase();
  const readOnly = method === "GET" || method === "HEAD";
  // The browser's own encoding of a form or text, with the type it gives it.
  const encoded = init.body == null ? null : new Response(init.body);
  const headers = new Headers(init.headers);
  const type = encoded?.headers.get("content-type");
  if (type && !headers.has("content-type")) headers.set("content-type", type);
  try {
    const body = encoded ? await encoded.blob() : null;
    const response = await over.request(path, method, [...headers], body, init.signal);
    // A cookie renewed since the route opened, or a redirect: the browser's own request knows
    // better. Neither has done anything yet.
    if (response.status === 401) {
      over.close();
      return await fetch(address, init);
    }
    if (response.status >= 300 && response.status < 400 && response.status !== 304 && readOnly) {
      void response.body?.cancel();
      return await fetch(address, init);
    }
    const length = Number(response.headers.get("content-length") ?? Number.NaN);
    const json = /^application\/json\b/i.test(response.headers.get("content-type") ?? "");
    if (!readOnly || !response.body || !(json || length <= WHOLE_ANSWER)) return response;
    return new Response(await response.arrayBuffer(), {
      status: response.status,
      headers: response.headers,
    });
  } catch (error) {
    // A change whose answer was lost may have been made; its sender decides, as after any
    // broken connection. A message names itself, so the host never posts it twice.
    if (error instanceof LanRouteLostError && (readOnly || namesItself(init.body)))
      return fetch(address, init);
    throw error;
  }
}

/**
 * Ask and read a large answer, which `routeFetch` hands over as it arrives. One that is cut off
 * with the LAN route is asked for again on the public one.
 */
export async function routeRead<T>(
  address: string,
  init: RequestInit,
  read: (response: Response) => Promise<T>,
): Promise<T> {
  try {
    return await read(await routeFetch(address, init));
  } catch (error) {
    if (!(error instanceof LanRouteLostError)) throw error;
    return read(await fetch(address, init));
  }
}

function namesItself(body: RequestInit["body"]): boolean {
  if (body instanceof FormData) return Boolean(body.get("client_id"));
  if (typeof body !== "string" || !body.includes('"client_id"')) return false;
  try {
    return Boolean((JSON.parse(body) as { client_id?: unknown }).client_id);
  } catch {
    return false;
  }
}

/** A WebSocket to this instance, over the shortest route there is. */
export function openRouteSocket(address: string): WebSocket {
  const path = link?.open ? carried(address) : null;
  if (!link || path === null || (refused.get(path.split("?")[0]) ?? 0) > Date.now())
    return new WebSocket(address);
  const socket = link.socket(path);
  let opened = false;
  socket.addEventListener("open", () => {
    opened = true;
  });
  socket.addEventListener("error", () => {
    if (!opened) refused.set(path.split("?")[0], Date.now() + REFUSED_MS);
  });
  return socket as unknown as WebSocket;
}
