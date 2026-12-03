import { beforeEach, describe, expect, it } from 'vitest'

import type { DownloadFailure, ErrorCode } from '../api'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import { fr } from '../i18n/fr'
import { failureMessage } from './failure'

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
    'access_denied',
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
