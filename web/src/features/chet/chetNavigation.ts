export const DEFAULT_CHET_URL_VALUE = "default";

export type ChetUrlTarget = {
  active: boolean;
  /** Null refers to the default Chet; a non-empty string refers to an admin-created Chet ID. */
  furtherId: string | null;
};

/** Parse the Chet navigation target (?chet=default or ?chet=<id>) from a URL query string. */
export function parseChetUrlTarget(search?: string): ChetUrlTarget {
  const rawSearch =
    search !== undefined ? search : typeof window !== "undefined" ? window.location.search : "";
  const params = new URLSearchParams(rawSearch);
  const raw = String(params.get("chet") || "").trim();
  if (!raw) return { active: false, furtherId: null };
  if (raw === DEFAULT_CHET_URL_VALUE) return { active: true, furtherId: null };
  return { active: true, furtherId: raw };
}

/** Build the URL for entering a Chet workspace, clearing Group/message params while keeping others like lang. */
export function buildChetUrl(furtherId: string | null, currentHref?: string): string {
  const href =
    currentHref !== undefined
      ? currentHref
      : typeof window !== "undefined"
        ? window.location.href
        : "http://localhost/";
  const url = new URL(href);
  url.searchParams.delete("group");
  url.searchParams.delete("event");
  url.searchParams.delete("tab");
  url.searchParams.set("chet", furtherId || DEFAULT_CHET_URL_VALUE);
  return `${url.pathname}${url.search}${url.hash}`;
}

/** Build the URL for leaving Chet back to a Group workspace, removing chet and restoring group if provided. */
export function buildGroupReturnUrl(groupId: string, currentHref?: string): string {
  const href =
    currentHref !== undefined
      ? currentHref
      : typeof window !== "undefined"
        ? window.location.href
        : "http://localhost/";
  const url = new URL(href);
  url.searchParams.delete("chet");
  const gid = String(groupId || "").trim();
  if (gid) url.searchParams.set("group", gid);
  return `${url.pathname}${url.search}${url.hash}`;
}

/** Sync a Chet navigation change to browser history without pushing duplicate URLs. */
export function syncChetHistoryUrl(
  target: { active: true; furtherId: string | null } | { active: false; groupId?: string },
  mode: "push" | "replace" = "push",
): void {
  if (typeof window === "undefined" || !window.history) return;
  const next = target.active
    ? buildChetUrl(target.furtherId)
    : buildGroupReturnUrl(target.groupId || "");
  const current = `${window.location.pathname}${window.location.search}${window.location.hash}`;
  if (next === current) return;
  if (mode === "push") window.history.pushState({ ccccChet: target.active }, "", next);
  else window.history.replaceState({ ccccChet: target.active }, "", next);
}
