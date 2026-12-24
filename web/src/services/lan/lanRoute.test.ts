// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  FRAME_CHUNK,
  FRAME_WINDOW,
  FrameKind,
  creditPayload,
  decodeFrame,
  encodeFrame,
  jsonPayload,
  parsePayload,
} from "./frame";
import { isPublicHost, openRouteSocket, routeFetch, routeState, startLanRoute } from "./lanRoute";

type Sent = { stream: number; kind: number; payload: Uint8Array };

class Channel extends EventTarget {
  readyState = "connecting";
  bufferedAmount = 0;
  bufferedAmountLowThreshold = 0;
  binaryType = "blob";
  sent: Sent[] = [];
  send(frame: Uint8Array<ArrayBuffer>) {
    const decoded = decodeFrame(frame.slice().buffer);
    if (decoded && decoded.kind !== FrameKind.ping) this.sent.push(decoded);
  }
  close() {
    this.readyState = "closed";
  }
  open() {
    this.readyState = "open";
    this.dispatchEvent(new Event("open"));
  }
  host(stream: number, kind: number, payload?: Uint8Array) {
    const data = encodeFrame(stream, kind, payload).buffer;
    this.dispatchEvent(new MessageEvent("message", { data }));
  }
}

let channel: Channel;
let publicFetch: ReturnType<typeof vi.fn>;
let stop: () => void;

class Peer extends EventTarget {
  iceGatheringState = "complete";
  connectionState = "new";
  localDescription = { sdp: "v=0\r\na=candidate:1 1 udp 1 x.local 5000 typ host\r\n" };
  createDataChannel() {
    channel = new Channel();
    return channel;
  }
  async setLocalDescription() {}
  async setRemoteDescription() {
    queueMicrotask(() => channel.open());
  }
  close() {}
}

const settle = () => vi.advanceTimersByTimeAsync(0);

beforeEach(async () => {
  vi.useFakeTimers();
  vi.stubGlobal("RTCPeerConnection", Peer);
  vi.stubGlobal("location", new URL("https://d-1.example/ui/"));
  publicFetch = vi.fn(async (address: string) =>
    address === "/api/v1/lan_route"
      ? Response.json({ ok: true, result: { sdp: "answer" } })
      : new Response("public"),
  );
  vi.stubGlobal("fetch", publicFetch);
  stop = startLanRoute(() => ({ Authorization: "Bearer mine" }));
  await settle();
  publicFetch.mockClear();
});
afterEach(() => {
  stop();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const text = (value: string) => new TextEncoder().encode(value);
const head = (status = 200, headers: [string, string][] = []) => jsonPayload({ status, headers });

it("knows which addresses are already the short way", () => {
  for (const host of ["localhost", "127.0.0.1", "192.168.1.9", "172.30.1.2", "mac.local", "[::1]"])
    expect(isPublicHost(host), host).toBe(false);
  for (const host of ["d-1.example", "8.8.8.8", "172.32.0.1"])
    expect(isPublicHost(host), host).toBe(true);
});

it("asks the host over the open route and leaves signing in to the browser", async () => {
  expect(routeState()).toBe("lan");
  const asked = routeFetch("/api/v1/groups?x=1", { headers: { Authorization: "Bearer mine" } });
  await settle();
  const { stream, kind, payload } = channel.sent[0];
  expect(kind).toBe(FrameKind.head);
  expect(parsePayload(payload)).toMatchObject({ method: "GET", path: "/api/v1/groups?x=1" });
  channel.host(stream, FrameKind.head, head(200, [["content-length", "4"]]));
  channel.host(stream, FrameKind.data, text("da"));
  channel.host(stream, FrameKind.data, text("ta"));
  channel.host(stream, FrameKind.end);
  expect(await (await asked).text()).toBe("data");
  expect(publicFetch).not.toHaveBeenCalled();

  for (const path of ["/api/v1/web_access/session", "/ui/x.js", "https://other.example/api/v1/a"])
    await routeFetch(path);
  expect(publicFetch).toHaveBeenCalledTimes(3);
});

it("goes on over the public route when the direct one goes silent", async () => {
  const read = routeFetch("/api/v1/groups");
  const message = routeFetch("/api/v1/groups/g/send", {
    method: "POST",
    body: JSON.stringify({ text: "hi", client_id: "c1" }),
  });
  const change = routeFetch("/api/v1/groups/g/start", { method: "POST", body: "{}" });
  const refused = expect(change).rejects.toThrow("LAN route was lost");
  await vi.advanceTimersByTimeAsync(2500);
  expect(await (await read).text()).toBe("public");
  // The host posts a message with a known client_id once, however often it is asked.
  expect(await (await message).text()).toBe("public");
  await refused;
  expect(publicFetch.mock.calls.map(([path]) => path)).not.toContain("/api/v1/groups/g/start");
  await vi.advanceTimersByTimeAsync(5000);
  expect(routeState()).toBe("lan");
});

it("notices a lost route while nothing is asked", async () => {
  const lost = channel;
  await vi.advanceTimersByTimeAsync(9000);
  expect(lost.readyState).toBe("closed");
});

it("lets the browser ask again when the route's sign-in is no longer the current one", async () => {
  const asked = routeFetch("/api/v1/groups");
  await settle();
  channel.host(channel.sent[0].stream, FrameKind.head, head(401));
  expect(await (await asked).text()).toBe("public");
  expect(routeState()).toBe("public");
});

it("sends a file no faster than the host reads it", async () => {
  const size = FRAME_WINDOW + 2 * FRAME_CHUNK;
  const upload = routeFetch("/api/v1/groups/g/upload", {
    method: "POST",
    body: new Blob([new Uint8Array(size)]),
  });
  const bytes = () =>
    channel.sent
      .filter((frame) => frame.kind === FrameKind.data)
      .reduce((total, frame) => total + frame.payload.length, 0);
  await vi.waitFor(() => expect(bytes()).toBe(FRAME_WINDOW));
  await settle();
  const { stream, payload } = channel.sent[0];
  expect(parsePayload(payload)).toMatchObject({ body: size });
  expect(channel.sent.at(-1)?.kind).toBe(FrameKind.data);
  channel.host(stream, FrameKind.credit, creditPayload(2 * FRAME_CHUNK));
  await vi.waitFor(() => expect(channel.sent.at(-1)?.kind).toBe(FrameKind.end));
  expect(bytes()).toBe(size);
  channel.host(stream, FrameKind.head, head(204));
  channel.host(stream, FrameKind.end);
  expect((await upload).status).toBe(204);
});

it("keeps a slow upload going, and gives up once the network takes nothing more", async () => {
  // Every send waits; the network takes some at each step while the upload refills it.
  const send = channel.send.bind(channel);
  channel.send = (frame) => {
    channel.bufferedAmount += frame.length;
    send(frame);
  };
  const upload = routeFetch("/api/v1/groups/g/upload", {
    method: "POST",
    body: new Blob([new Uint8Array(900 * 1024)]),
  });
  const lost = expect(upload).rejects.toThrow("LAN route was lost");
  for (let step = 0; step < 24; step += 1) {
    await vi.advanceTimersByTimeAsync(500);
    channel.bufferedAmount = Math.max(1, channel.bufferedAmount - 30 * 1024);
    channel.dispatchEvent(new Event("bufferedamountlow"));
  }
  expect(routeState()).toBe("lan");
  await vi.advanceTimersByTimeAsync(8000);
  await lost;
});

it("gives a socket its messages whole and closes it with the route", async () => {
  const socket = openRouteSocket("wss://d-1.example/api/v1/events/ws");
  socket.binaryType = "arraybuffer";
  const seen: unknown[] = [];
  // Not onopen and so on: Happy DOM would call those a second time.
  socket.addEventListener("open", () => seen.push("open"));
  socket.addEventListener("message", (event) => seen.push(event.data));
  socket.addEventListener("close", (event) => seen.push(event.code));
  const { stream } = channel.sent[0];
  channel.host(stream, FrameKind.socket);
  socket.send("a".repeat(FRAME_CHUNK + 1));
  expect(channel.sent.slice(1).map((frame) => [frame.kind, frame.payload.length])).toEqual([
    [FrameKind.textPart, FRAME_CHUNK],
    [FrameKind.text, 1],
  ]);
  channel.host(stream, FrameKind.textPart, text("he"));
  channel.host(stream, FrameKind.text, text("llo"));
  channel.dispatchEvent(new Event("close"));
  expect(seen).toEqual(["open", "hello", 1006]);
});
