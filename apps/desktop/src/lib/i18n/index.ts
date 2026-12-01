// The i18n layer. Components read every visible text from `i18n.m`, never
// from a literal; `i18n.locale` switches the language at run time.

export type { Messages } from './en'
export {
  i18n,
  initialLocale,
  LANGUAGE_NAMES,
  LOCALES,
  pickLocale,
  STORAGE_KEY,
  type Locale,
} from './locale.svelte'
