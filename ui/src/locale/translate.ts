import { en } from "./en.ts";
import { zh } from "./zh.ts";
import type { LocaleKey } from "./zh.ts";

export type Locale = "zh" | "en";

export const LOCALE_KEY = "xgrass.locale";

export type Translator = (
  key: string,
  vars?: Record<string, string | number>,
) => string;

/** Unknown or missing values fall back to Chinese, the app's source language. */
export function normalizeLocale(value: unknown): Locale {
  return value === "en" ? "en" : "zh";
}

/** Look a key up in `locale`, falling back to Chinese when it is missing. */
export function translate(
  locale: Locale,
  key: string,
  vars?: Record<string, string | number>,
): string {
  const dictionary = (locale === "en" ? en : zh) as Record<string, string>;
  const fallback = zh as Record<string, string>;
  let template = dictionary[key] ?? fallback[key];
  // `count` selects the plural form first, then the base key.
  if (typeof vars?.count === "number") {
    const plural = vars.count === 1 ? "one" : "other";
    const pluralKey = `${key}.${plural}`;
    template = dictionary[pluralKey] ?? fallback[pluralKey] ?? template;
  }
  if (template === undefined) return key;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = vars?.[name];
    return value === undefined ? match : String(value);
  });
}

/** Read the persisted locale, tolerating unavailable storage. */
export function detectLocale(): Locale {
  try {
    return normalizeLocale(localStorage.getItem(LOCALE_KEY));
  } catch {
    return "zh";
  }
}

export type { LocaleKey };
