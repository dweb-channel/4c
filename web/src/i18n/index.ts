import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import LanguageDetector from "i18next-browser-languagedetector";
import { createLocaleBackend, type LocaleModuleLoaders } from "./localeBackend";
import { SUPPORTED_LANGUAGES, normalizeLanguageCode } from "./languages";

const localeLoaders = import.meta.glob("./locales/*/*.json") as LocaleModuleLoaders;
const SUPPORTED_LANGUAGE_SET = new Set<string>(SUPPORTED_LANGUAGES);

function fallbackLanguagesFor(code: string): string[] {
  const base =
    String(code || "")
      .trim()
      .toLowerCase()
      .split("-")[0] || "";
  // 每种已支持语言（en/zh/ja）均由 localesParity.test.ts 保证键集合与英文完全对等，
  // 避免中文/日文首屏重复并行拉取英文 fallback 语言包；仅未支持语言回退到英文。
  return SUPPORTED_LANGUAGE_SET.has(base) ? [] : ["en"];
}

// Register before init: the first detected language must be on the document
// before main.tsx renders, as well as after later preference changes.
i18n.on("languageChanged", (lng) => {
  const normalized = normalizeLanguageCode(lng);
  if (typeof document !== "undefined") {
    document.documentElement.lang = normalizeLanguageCode(i18n.resolvedLanguage ?? normalized);
  }
  if (lng !== normalized) {
    void i18n.changeLanguage(normalized);
  }
});

export const i18nReady = i18n
  .use(createLocaleBackend(localeLoaders))
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    fallbackLng: fallbackLanguagesFor,
    defaultNS: "common",
    // 首屏预加载工作区与语音/侧栏直接使用的命名空间；体积最大的 settings（137-189 KB）由设置页与更新提示按需加载。
    ns: ["common", "layout", "chat", "actors", "modals"],
    load: "languageOnly",
    interpolation: {
      escapeValue: false, // React already escapes
    },
    detection: {
      order: ["querystring", "localStorage", "navigator"],
      lookupQuerystring: "lang",
      lookupLocalStorage: "cccc-language",
      caches: ["localStorage"],
      convertDetectedLanguage: (lng: string) => {
        const lower = String(lng || "")
          .trim()
          .toLowerCase();
        if (lower.startsWith("zh")) return "zh";
        if (lower.startsWith("ja")) return "ja";
        if (lower.startsWith("en")) return "en";
        return lng;
      },
    },
    supportedLngs: SUPPORTED_LANGUAGES,
    nonExplicitSupportedLngs: true,
    cleanCode: true,
  });

export default i18n;
