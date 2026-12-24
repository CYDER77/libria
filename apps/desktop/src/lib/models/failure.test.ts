import { beforeEach, describe, expect, it } from 'vitest'

import { failureOf, type DownloadFailure, type ErrorCode } from '../api'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import { fr } from '../i18n/fr'
import { errorMessage, failureMessage } from './failure'

const plain = (text: string) => text.replace(/\s/g, ' ')

function failure(code: ErrorCode, more: Partial<DownloadFailure> = {}): DownloadFailure {
  return { code, neededBytes: null, availableBytes: null, retryAfterSeconds: null, ...more }
}

beforeEach(() => {
  i18n.locale = 'en'
})

describe('failureMessage', () => {
  it('says how much space is needed and how much is left', () => {
    const full = failure('not_enough_disk_space', {
      neededBytes: 4_700_000_000,
      availableBytes: 2_100_000_000,
    })

    i18n.locale = 'fr'

    expect(plain(failureMessage(full))).toBe(
      'Pas assez de place sur le disque : il faut 4,7 Go libres et il en reste 2,1 Go. Libérez de la place, ou retirez des modèles dont vous ne vous servez plus.',
    )
  })

  it('says how long to wait when Hugging Face said', () => {
    expect(plain(failureMessage(failure('rate_limited', { retryAfterSeconds: 120 })))).toBe(
      'Hugging Face is limiting requests for now. Try again in 2 min.',
    )
    expect(failureMessage(failure('rate_limited'))).toBe(en.errors.rate_limited)
  })

  it.each([
    'offline',
    'token_missing',
    'token_refused',
    'terms_not_accepted',
    'timed_out',
    'remote_file_not_found',
    'network_failure',
    'checksum_mismatch',
    'download_storage_failure',
  ] as const)('gives the message of %s in the current language', (code) => {
    expect(failureMessage(failure(code))).toBe(en.errors[code])
    i18n.locale = 'fr'
    expect(failureMessage(failure(code))).toBe(fr.errors[code])
  })
})

describe('errorMessage', () => {
  it('advises to let the model think when an empty reply came without it', () => {
    const empty = failureOf('empty_reply')

    expect(errorMessage(empty, { advice: 'think' })).toBe(en.chat.emptyWithoutThinking)
    expect(errorMessage(empty, { advice: 'harder' })).toBe(en.chat.emptyWithLittleEffort)
    expect(errorMessage(empty, { advice: null })).toBe(en.errors.empty_reply)
    expect(errorMessage(failureOf('busy'), { advice: 'think' })).toBe(en.errors.busy)
  })

  it('says how much memory a model needs and how much is free', () => {
    const tooLarge = failureOf({
      code: 'not_enough_memory',
      neededBytes: 28_800_000_000,
      availableBytes: 12_100_000_000,
    })

    i18n.locale = 'fr'

    expect(plain(errorMessage(tooLarge))).toBe(
      'Pas assez de mémoire libre pour charger ce modèle : il lui faut au moins 28,8 Go et il y en a 12,1 Go. Fermez d’autres programmes, ou choisissez un modèle plus petit.',
    )
  })

  it.each([
    ['missing_model_file', 'tokenizer.json'],
    ['unsupported_architecture', 'mamba'],
    ['unsupported_quantization', '145'],
  ] as const)('names what %s is about, in both languages', (code, name) => {
    for (const locale of ['en', 'fr'] as const) {
      i18n.locale = locale
      expect(errorMessage(failureOf({ code, name }))).toContain(name)
    }
  })

  it('points to the technical details when the engine gave some', () => {
    const failed = failureOf({ code: 'engine_failure', details: 'invalid vector subscript' })

    expect(errorMessage(failed)).toBe(en.models.loadFailed)
    expect(errorMessage(failureOf('engine_failure'))).toBe(en.errors.engine_failure)
  })

  it.each(['not_enough_memory', 'missing_model_file', 'companion_file', 'damaged_file', 'offline'] as const)(
    'gives the message of %s when nothing more is known',
    (code) => {
      expect(errorMessage(failureOf(code))).toBe(en.errors[code])
      i18n.locale = 'fr'
      expect(errorMessage(failureOf(code))).toBe(fr.errors[code])
    },
  )
})
