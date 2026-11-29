// The i18n layer: picks the user's language once, at start-up, and exposes
// its texts as `m`. Components read every visible text from `m`, never
// from a literal.

import { en, type Messages } from './en'
import { fr } from './fr'

const dictionaries = { en, fr } satisfies Record<string, Messages>

/** A language the UI is translated into. */
export type Locale = keyof typeof dictionaries

function isLocale(language: string): language is Locale {
  return Object.hasOwn(dictionaries, language)
}

/**
 * The first of the user's preferred languages (most preferred first, as
 * in `navigator.languages`) that the UI speaks, or English.
 */
export function pickLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    // `fr-CA` and `fr` both get French.
    const language = tag.split('-')[0].toLowerCase()
    if (isLocale(language)) {
      return language
    }
  }
  return 'en'
}

/** The language of this session. */
export const locale: Locale = pickLocale(navigator.languages)

/** The texts of this session's language. */
export const m: Messages = dictionaries[locale]
