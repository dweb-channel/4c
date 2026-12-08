import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vite-plus/test";

// Every locale ships the same namespaces and keys as English, and each
// translation keeps the English string's placeholders ({{value}}, <0>…</0>).
const LOCALES_DIR = new URL("./locales/", import.meta.url);
const BASELINE = "en";
const LOCALES = ["zh", "ja"];
const PLACEHOLDER = /\{\{\s*[^}]+\s*\}\}|<\/?\d+>/g;

type Tree = { [key: string]: unknown };

function namespaces(locale: string): string[] {
  return readdirSync(new URL(`${locale}/`, LOCALES_DIR))
    .filter((name) => name.endsWith(".json"))
    .sort();
}

function load(locale: string, namespace: string): Tree {
  return JSON.parse(readFileSync(new URL(`${locale}/${namespace}`, LOCALES_DIR), "utf8")) as Tree;
}

/** Leaf key paths, with the string value where the leaf is a string. */
function leaves(value: unknown, prefix = "", out = new Map<string, string | null>()) {
  if (value && typeof value === "object" && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value)) {
      leaves(child, prefix ? `${prefix}.${key}` : key, out);
    }
  } else {
    out.set(prefix, typeof value === "string" ? value : null);
  }
  return out;
}

const placeholders = (text: string | null | undefined) =>
  [...(text ?? "").matchAll(PLACEHOLDER)].map((match) => match[0]).sort();

describe("locale parity", () => {
  const baselineNamespaces = namespaces(BASELINE);

  it("has the English namespaces in every locale", () => {
    expect(baselineNamespaces.length).toBeGreaterThan(0);
    for (const locale of LOCALES) expect(namespaces(locale), locale).toEqual(baselineNamespaces);
  });

  it("has the same keys and placeholders as English", () => {
    for (const namespace of baselineNamespaces) {
      const baseline = leaves(load(BASELINE, namespace));
      for (const locale of LOCALES) {
        const translated = leaves(load(locale, namespace));
        const missing = [...baseline.keys()].filter((key) => !translated.has(key));
        const extra = [...translated.keys()].filter((key) => !baseline.has(key));
        expect(missing, `${locale}/${namespace} missing keys`).toEqual([]);
        expect(extra, `${locale}/${namespace} extra keys`).toEqual([]);
        for (const [key, text] of baseline) {
          if (text === null) continue;
          expect(placeholders(translated.get(key)), `${locale}/${namespace}:${key}`).toEqual(
            placeholders(text),
          );
        }
      }
    }
  });
});
