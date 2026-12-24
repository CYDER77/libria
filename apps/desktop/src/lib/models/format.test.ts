import { describe, expect, it } from 'vitest'

import {
  formatBytes,
  formatCount,
  formatDuration,
  formatNumber,
  formatPercent,
  formatSpeed,
} from './format'

/** The text with its no-break spaces, which French puts before units, made plain. */
const plain = (text: string) => text.replace(/\s/g, ' ')

describe('formatBytes', () => {
  it('gives gigabytes with one decimal, as Hugging Face shows sizes', () => {
    expect(plain(formatBytes(4_683_073_984, 'en'))).toBe('4.7 GB')
    expect(plain(formatBytes(4_683_073_984, 'fr'))).toBe('4,7 Go')
  })

  it('gives megabytes and kilobytes below a gigabyte', () => {
    expect(plain(formatBytes(512_400_000, 'en'))).toBe('512 MB')
    expect(plain(formatBytes(512_400_000, 'fr'))).toBe('512 Mo')
    expect(plain(formatBytes(12_300, 'fr'))).toBe('12 ko')
    expect(plain(formatBytes(0, 'en'))).toBe('0 kB')
  })
})

describe('formatSpeed', () => {
  it('gives megabytes per second, or kilobytes when slow', () => {
    expect(plain(formatSpeed(3_420_000, 'en'))).toBe('3.4 MB/s')
    expect(plain(formatSpeed(3_420_000, 'fr'))).toBe('3,4 Mo/s')
    expect(plain(formatSpeed(84_000, 'en'))).toBe('84 kB/s')
  })
})

describe('formatDuration', () => {
  it('gives seconds, then minutes, then hours and minutes, rounded up', () => {
    expect(plain(formatDuration(40, 'fr'))).toBe('40 s')
    expect(plain(formatDuration(61, 'fr'))).toBe('2 min')
    expect(plain(formatDuration(120, 'en'))).toBe('2 min')
    expect(plain(formatDuration(3_900, 'fr'))).toBe('1 h 5 min')
    expect(plain(formatDuration(7_200, 'fr'))).toBe('2 h')
  })
})

describe('formatNumber', () => {
  it('writes a number as the language does, with two decimals at most', () => {
    expect(plain(formatNumber(16_384, 'en'))).toBe('16,384')
    expect(plain(formatNumber(16_384, 'fr'))).toBe('16 384')
    // 0.95 as a 32-bit number gives it.
    expect(plain(formatNumber(0.949999988079071, 'fr'))).toBe('0,95')
    expect(plain(formatNumber(1, 'en'))).toBe('1')
  })
})

describe('formatCount', () => {
  it('gives large counts in short form', () => {
    expect(plain(formatCount(1_234_567, 'en'))).toBe('1.2M')
    expect(plain(formatCount(1_234_567, 'fr'))).toBe('1,2 M')
    expect(plain(formatCount(950, 'fr'))).toBe('950')
  })
})

describe('formatPercent', () => {
  it('rounds down, so that a download shows 100 % only once complete', () => {
    expect(plain(formatPercent(0.425, 'en'))).toBe('42%')
    expect(plain(formatPercent(0.999, 'fr'))).toBe('99 %')
    expect(plain(formatPercent(1, 'fr'))).toBe('100 %')
    expect(plain(formatPercent(0.29, 'en'))).toBe('29%')
  })
})
