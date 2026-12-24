import { useEffect, useState } from "react";
import { onLeave, routeFetch, routeState } from "./lanRoute";

/** Beyond this a page's memory matters more than speed: the browser streams the address itself. */
const LARGEST = 64 * 1024 * 1024;
const KEPT_BYTES = 128 * 1024 * 1024;
/**
 * What may live at an address of this page's own origin. Anything that could run a script,
 * an SVG or HTML under a media name, keeps the host's address with the host's restrictions.
 */
const MEDIA = /^(image\/(?!svg)|video\/|audio\/|application\/pdf\b)/i;

type Kept = { url: string; size: number; users: number; expiry?: ReturnType<typeof setTimeout> };
const kept = new Map<string, Kept>();
/** Long enough to scroll away and back; after that the host checks access again. */
const UNUSED_MS = 60_000;

function forget(href: string, entry: Kept) {
  clearTimeout(entry.expiry);
  if (kept.get(href) === entry) kept.delete(href);
  URL.revokeObjectURL(entry.url);
}

// What one person could see is not kept for the next.
onLeave(() => {
  for (const [href, entry] of [...kept]) forget(href, entry);
});

function trim() {
  let total = 0;
  for (const entry of kept.values()) total += entry.size;
  for (const [href, entry] of kept) {
    if (total <= KEPT_BYTES) return;
    if (entry.users) continue;
    forget(href, entry);
    total -= entry.size;
  }
}

function overLan(href: string): boolean {
  return routeState() === "lan" && new URL(href, window.location.href).pathname.startsWith("/api/");
}

/**
 * An address for an element that loads by itself, such as an image or a video, which cannot use
 * the LAN route. Over that route its content is fetched here first and the result is empty until
 * then; otherwise, or when it cannot be, the result is `href`. One shown stays as it is when the
 * route changes.
 */
export function useRouteResource(href: string): string {
  const [resource, setResource] = useState(() => initial(href));
  const current = resource.href === href ? resource : initial(href);
  useEffect(() => {
    if (!href) return;
    const ready = kept.get(href);
    if (!ready && !overLan(href)) {
      setResource({ href, url: href });
      return;
    }
    const controller = new AbortController();
    let used: Kept | null = null;
    const show = (entry: Kept) => {
      entry.users += 1;
      clearTimeout(entry.expiry);
      used = entry;
      // Most recently shown last.
      kept.delete(href);
      kept.set(href, entry);
      setResource({ href, url: entry.url });
      trim();
    };
    if (ready) show(ready);
    else
      void (async () => {
        try {
          const response = await routeFetch(href, { signal: controller.signal });
          const size = Number(response.headers.get("content-length") ?? Number.NaN);
          const type = response.headers.get("content-type") ?? "";
          if (!response.ok || !(size <= LARGEST) || !MEDIA.test(type)) {
            void response.body?.cancel();
            throw new Error("not kept here");
          }
          const blob = await response.blob();
          if (controller.signal.aborted) return;
          show(kept.get(href) ?? { url: URL.createObjectURL(blob), size: blob.size, users: 0 });
        } catch {
          // The element's own request shows what is wrong, or gets through.
          if (!controller.signal.aborted) setResource({ href, url: href });
        }
      })();
    return () => {
      controller.abort();
      if (!used) return;
      const entry = used;
      entry.users -= 1;
      if (entry.users) return;
      entry.expiry = setTimeout(() => forget(href, entry), UNUSED_MS);
      trim();
    };
  }, [href]);
  return current.url;
}

function initial(href: string) {
  return { href, url: kept.get(href)?.url ?? (href && overLan(href) ? "" : href) };
}
