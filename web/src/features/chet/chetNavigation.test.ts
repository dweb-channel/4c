// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vite-plus/test";
import {
  buildChetUrl,
  buildGroupReturnUrl,
  DEFAULT_CHET_URL_VALUE,
  parseChetUrlTarget,
  syncChetHistoryUrl,
} from "./chetNavigation";

describe("chetNavigation", () => {
  afterEach(() => {
    window.history.replaceState({}, "", "/");
  });

  it("parses default and named Chet URL targets", () => {
    expect(parseChetUrlTarget("")).toEqual({ active: false, furtherId: null });
    expect(parseChetUrlTarget("?group=g_1")).toEqual({ active: false, furtherId: null });
    expect(parseChetUrlTarget(`?chet=${DEFAULT_CHET_URL_VALUE}`)).toEqual({
      active: true,
      furtherId: null,
    });
    expect(parseChetUrlTarget("?chet=ops&lang=zh")).toEqual({ active: true, furtherId: "ops" });
  });

  it("builds mutual-exclusive URLs for Chet and Group while preserving unrelated params", () => {
    expect(buildChetUrl(null, "http://localhost/ui/?group=g_1&event=e_2&lang=zh")).toBe(
      "/ui/?lang=zh&chet=default",
    );
    expect(buildChetUrl("ops", "http://localhost/ui/?chet=default&lang=en")).toBe(
      "/ui/?chet=ops&lang=en",
    );
    expect(buildGroupReturnUrl("g_1", "http://localhost/ui/?chet=ops&lang=ja")).toBe(
      "/ui/?lang=ja&group=g_1",
    );
  });

  it("pushes and replaces browser history without duplicating identical URLs", () => {
    const startLen = window.history.length;
    syncChetHistoryUrl({ active: true, furtherId: null }, "push");
    expect(window.location.search).toBe("?chet=default");
    syncChetHistoryUrl({ active: true, furtherId: null }, "push");
    expect(window.history.length).toBe(startLen + 1);
    syncChetHistoryUrl({ active: false, groupId: "g_alpha" }, "replace");
    expect(window.location.search).toBe("?group=g_alpha");
  });
});
