import { beforeEach, describe, expect, it } from 'vitest'

import { en } from './en'
import { fr } from './fr'
import { i18n, initialLocale, pickLocale, STORAGE_KEY } from '.'

beforeEach(() => {
  localStorage.clear()
  i18n.locale = 'en'
  localStorage.clear()
})

describe('pickLocale', () => {
  it('takes the first preferred language the UI speaks, ignoring the region', () => {
    expect(pickLocale(['de-DE', 'fr-CA', 'en'])).toBe('fr')
  })

  it('falls back to English', () => {
    expect(pickLocale(['de', 'ja'])).toBe('en')
  })
})

describe('initialLocale', () => {
  it('follows the system language when the user has not chosen one', () => {
    expect(initialLocale(['fr-FR'])).toBe('fr')
  })

  it('prefers the language the user chose last time', () => {
    localStorage.setItem(STORAGE_KEY, 'fr')
    expect(initialLocale(['en-US'])).toBe('fr')
  })

  it('ignores a stored value that is not a known language', () => {
    localStorage.setItem(STORAGE_KEY, 'klingon')
    expect(initialLocale(['en-US'])).toBe('en')
  })
})

describe('switching the language', () => {
  it('switches every text, the page language and the stored choice', () => {
    expect(i18n.m).toBe(en)

    i18n.locale = 'fr'

    expect(i18n.m).toBe(fr)
    expect(document.documentElement.lang).toBe('fr')
    expect(localStorage.getItem(STORAGE_KEY)).toBe('fr')
  })
})
