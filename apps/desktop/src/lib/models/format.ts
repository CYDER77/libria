// Numbers as the models screens show them, in the UI's language: sizes,
// speeds, durations, counts. Intl does the translating ("Go" and "4,7" in
// French), so no unit here is written by hand.

import type { Locale } from '../i18n'

const KILO = 1_000
const MEGA = 1_000_000
const GIGA = 1_000_000_000

/** `value` in `unit` (an Intl unit such as "gigabyte"), with at most `decimals`. */
function inUnit(value: number, unit: string, decimals: number, locale: Locale): string {
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit,
    maximumFractionDigits: decimals,
  }).format(value)
}

/**
 * A size, in decimal units as Hugging Face gives them (1 GB is 10⁹ bytes),
 * so that the sizes shown match the model's page.
 */
export function formatBytes(bytes: number, locale: Locale): string {
  if (bytes >= GIGA) {
    return inUnit(bytes / GIGA, 'gigabyte', 1, locale)
  }
  if (bytes >= MEGA) {
    return inUnit(bytes / MEGA, 'megabyte', 0, locale)
  }
  return inUnit(bytes / KILO, 'kilobyte', 0, locale)
}

/** A download's speed. */
export function formatSpeed(bytesPerSecond: number, locale: Locale): string {
  if (bytesPerSecond >= MEGA) {
    return inUnit(bytesPerSecond / MEGA, 'megabyte-per-second', 1, locale)
  }
  return inUnit(bytesPerSecond / KILO, 'kilobyte-per-second', 0, locale)
}

/**
 * A wait, rounded up to its largest unit: "40 s", "2 min", "1 h 5 min".
 * Rounded up, since a wait that ends early is no harm.
 */
export function formatDuration(seconds: number, locale: Locale): string {
  if (seconds < 60) {
    return inUnit(Math.ceil(seconds), 'second', 0, locale)
  }
  const minutes = Math.ceil(seconds / 60)
  if (minutes < 60) {
    return inUnit(minutes, 'minute', 0, locale)
  }
  const hours = inUnit(Math.floor(minutes / 60), 'hour', 0, locale)
  const rest = minutes % 60
  return rest === 0 ? hours : `${hours} ${inUnit(rest, 'minute', 0, locale)}`
}

/** A number as it is, with at most two decimals: "16,384", "0.95". */
export function formatNumber(value: number, locale: Locale): string {
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 2 }).format(value)
}

/** A count of downloads, short: "1.2M". */
export function formatCount(count: number, locale: Locale): string {
  return new Intl.NumberFormat(locale, { notation: 'compact' }).format(count)
}

/**
 * A share, as a whole percentage rounded down: a download at 99.9 % is not
 * complete, so it must not say 100 %.
 */
export function formatPercent(fraction: number, locale: Locale): string {
  // The small amount keeps 0.29 at 29 %: 0.29 × 100 is 28.999… in floating point.
  const whole = Math.floor(fraction * 100 + 1e-9) / 100
  return new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(
    whole,
  )
}
