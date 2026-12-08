import { readFileSync } from "node:fs";
import { expect, it } from "vite-plus/test";

// The daemon serves the UI under /ui/ and the branded touch icon at the root.
it("links the shell assets through the registered UI base path", () => {
  const source = readFileSync(new URL("../index.html", import.meta.url), "utf8");
  expect(source).toContain('href="%BASE_URL%logo.svg"');
  expect(source).toContain('href="%BASE_URL%manifest.webmanifest"');
  expect(source).toContain('href="/apple-touch-icon.png"');
});
