// Answers a Web UI page load only when the CCCC server cannot be reached,
// with a page that says so and reconnects by itself. Everything else goes to
// the network untouched: this worker never caches, so it cannot serve a stale
// UI. Notifications have their own worker in /ui/push/.

const READY_PATH = "/api/v1/ready";

self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      // Page loads start while the worker boots instead of waiting for it.
      if (self.registration.navigationPreload) {
        await self.registration.navigationPreload.enable().catch(() => {});
      }
      await self.clients.claim();
    })(),
  );
});

function isAppPage(request) {
  if (request.mode !== "navigate" || request.method !== "GET") return false;
  const url = new URL(request.url);
  return (
    url.origin === self.location.origin &&
    url.pathname.startsWith("/ui/") &&
    !url.pathname.startsWith("/ui/push/")
  );
}

self.addEventListener("fetch", (event) => {
  if (!isAppPage(event.request)) return;
  event.respondWith(
    (async () => {
      try {
        const preloaded = await event.preloadResponse;
        if (preloaded) return preloaded;
        return await fetch(event.request);
      } catch {
        // Only a network failure lands here; any HTTP answer passes through.
        return unreachablePage();
      }
    })(),
  );
});

const TEXT = {
  en: {
    title: "CCCC is not reachable",
    body: "The CCCC server is not running or cannot be reached from this device.",
    hint: "If it runs on this computer, start it with:",
    retrying: "Reconnecting automatically…",
    retry: "Try again",
  },
  zh: {
    title: "无法连接 CCCC",
    body: "CCCC 服务没有运行，或者这台设备连不上它。",
    hint: "如果 CCCC 在这台电脑上，可以用这条命令启动：",
    retrying: "正在自动重连…",
    retry: "重试",
  },
  ja: {
    title: "CCCC に接続できません",
    body: "CCCC サーバーが起動していないか、このデバイスから接続できません。",
    hint: "このコンピューターで動かしている場合は、次のコマンドで起動できます：",
    retrying: "自動的に再接続しています…",
    retry: "再試行",
  },
};

function escapeHtml(value) {
  return String(value).replace(
    /[&<>"']/g,
    (character) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[character],
  );
}

function unreachablePage() {
  const language = String(self.navigator.language || "en").toLowerCase();
  const key = language.startsWith("zh") ? "zh" : language.startsWith("ja") ? "ja" : "en";
  const text = TEXT[key];
  const html = `<!doctype html>
<html lang="${key}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="theme-color" content="#0f172a">
<title>${escapeHtml(text.title)}</title>
<style>
  :root { color-scheme: light dark; }
  body { margin: 0; min-height: 100vh; display: grid; place-items: center;
    font: 15px/1.6 system-ui, -apple-system, "Segoe UI", sans-serif;
    background: #0f172a; color: #e2e8f0;
    padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left); }
  main { max-width: 28rem; padding: 24px; }
  h1 { font-size: 20px; margin: 0 0 8px; }
  p { margin: 8px 0; color: #94a3b8; }
  code { display: block; margin: 8px 0 16px; padding: 10px 12px; border-radius: 8px;
    background: #1e293b; color: #e2e8f0; font: 14px ui-monospace, Menlo, monospace; user-select: all; }
  button { font: inherit; padding: 8px 14px; border-radius: 8px; border: 1px solid #334155;
    background: #1e293b; color: #e2e8f0; cursor: pointer; }
</style>
</head>
<body>
<main>
  <h1>${escapeHtml(text.title)}</h1>
  <p>${escapeHtml(text.body)}</p>
  <p>${escapeHtml(text.hint)}</p>
  <code>cccc</code>
  <p role="status">${escapeHtml(text.retrying)}</p>
  <button type="button" onclick="location.reload()">${escapeHtml(text.retry)}</button>
</main>
<script>
  // Reload once the server answers again; back off to at most 10 seconds.
  let delay = 1000;
  async function check() {
    try {
      const response = await fetch(${JSON.stringify(READY_PATH)}, { cache: "no-store" });
      if (response.ok) { location.reload(); return; }
    } catch {}
    delay = Math.min(delay * 1.5, 10000);
    setTimeout(check, delay);
  }
  setTimeout(check, delay);
  addEventListener("online", () => location.reload());
</script>
</body>
</html>`;
  return new Response(html, {
    status: 503,
    headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" },
  });
}
