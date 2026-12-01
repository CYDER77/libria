// The UI's current language. The file name ends in `.svelte.ts` so that it
// may use runes: `$state` makes the language reactive, and every text read
// through `i18n.m` changes on screen when the user switches language.

import { en, type Messages } from './en'
import { fr } from './fr'

const dictionaries = { en, fr } satisfies Record<string, Messages>

/** A language the UI is translated into. */
export type Locale = keyof typeof dictionaries

/** Every language of the UI, in the order the language switch shows them. */
export const LOCALES: readonly Locale[] = ['en', 'fr']

/**
 * The name of each language in that language: the same in every
 * translation, so that a reader finds their own language in the switch.
 */
export const LANGUAGE_NAMES: Readonly<Record<Locale, string>> = {
  en: 'English',
  fr: 'Français',
}

/** Where the user's last choice of language is kept between two runs. */
export const STORAGE_KEY = 'libria.locale'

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

// Storage can be missing or refused (private mode, sandbox): the choice is
// then simply not remembered.
function readStoredLocale(): Locale | null {
  try {
    const stored = localStorage.getItem(STORAGE_KEY)
    return stored !== null && isLocale(stored) ? stored : null
  } catch {
    return null
  }
}

function storeLocale(locale: Locale): void {
  try {
    localStorage.setItem(STORAGE_KEY, locale)
  } catch {
    // Not remembered; the UI still switches.
  }
}

/** The language to start with: the user's last choice, else the system's. */
export function initialLocale(preferred: readonly string[]): Locale {
  return readStoredLocale() ?? pickLocale(preferred)
}

/** The UI's current language and its texts. */
export class I18n {
  #locale = $state<Locale>('en')

  constructor(locale: Locale) {
    this.#locale = locale
  }

  /** The current language. */
  get locale(): Locale {
    return this.#locale
  }

  /** Switches the UI to `locale` and remembers the choice. */
  set locale(locale: Locale) {
    this.#locale = locale
    // Lets the webview pick the right fonts, hyphenation and screen-reader voice.
    document.documentElement.lang = locale
    storeLocale(locale)
  }

  /** Every text of the current language. */
  get m(): Messages {
    return dictionaries[this.#locale]
  }
}

/** The language of this session, shared by the whole UI. */
export const i18n = new I18n(initialLocale(navigator.languages))
