import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { describe, expect, it, vi } from "vite-plus/test";

const script = readFileSync(new URL("../../../public/offline-sw.js", import.meta.url), "utf8");
const ORIGIN = "https://cccc.example";

type FetchEvent = {
  request: { url: string; mode: string; method: string };
  preloadResponse: Promise<unknown>;
  respondWith(response: Promise<Response>): void;
};

function worker(fetchImpl: (request: unknown) => Promise<Response>, language = "en-US") {
  const handlers = new Map<string, (event: never) => void>();
  runInNewContext(script, {
    self: {
      location: { origin: ORIGIN },
      navigator: { language },
      registration: { navigationPreload: { enable: vi.fn().mockResolvedValue(undefined) } },
      clients: { claim: vi.fn().mockResolvedValue(undefined) },
      skipWaiting: vi.fn(),
      addEventListener: (name: string, handler: (event: never) => void) => {
        handlers.set(name, handler);
      },
    },
    URL,
    Response,
    fetch: fetchImpl,
    String,
    JSON,
  });
  return (path: string, init: { mode?: string; method?: string; preload?: unknown } = {}) => {
    let response: Promise<Response> | undefined;
    const event: FetchEvent = {
      request: { url: ORIGIN + path, mode: init.mode ?? "navigate", method: init.method ?? "GET" },
      preloadResponse: Promise.resolve(init.preload),
      respondWith: (value) => {
        response = value;
      },
    };
    (handlers.get("fetch") as (event: FetchEvent) => void)(event);
    return response;
  };
}

describe("offline page worker", () => {
  it("leaves everything but Web UI page loads to the network", () => {
    const fetchImpl = vi.fn();
    const handle = worker(fetchImpl);
    expect(handle("/ui/assets/app.js", { mode: "no-cors" })).toBeUndefined();
    expect(handle("/api/v1/ready", { mode: "cors" })).toBeUndefined();
    expect(handle("/ui/push/sw.js")).toBeUndefined();
    expect(handle("/other/")).toBeUndefined();
    expect(handle("/ui/", { method: "POST" })).toBeUndefined();
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("passes every server answer through, errors included", async () => {
    const answer = new Response("busy", { status: 502 });
    const handle = worker(vi.fn().mockResolvedValue(answer));
    await expect(handle("/ui/")).resolves.toBe(answer);
    const preloaded = new Response("page");
    await expect(handle("/ui/", { preload: preloaded })).resolves.toBe(preloaded);
  });

  it("explains an unreachable server and reconnects by itself", async () => {
    const handle = worker(vi.fn().mockRejectedValue(new TypeError("Failed to fetch")), "zh-CN");
    const response = await handle("/ui/?group=g-1");
    expect(response?.status).toBe(503);
    expect(response?.headers.get("Cache-Control")).toBe("no-store");
    const html = await response!.text();
    expect(html).toContain("无法连接 CCCC");
    expect(html).toContain("<code>cccc</code>");
    expect(html).toContain('"/api/v1/ready"');
  });
});
