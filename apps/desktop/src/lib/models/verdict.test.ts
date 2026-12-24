import { beforeEach, describe, expect, it } from 'vitest'

import type { ReasonCode, Verdict } from '../api'
import { i18n } from '../i18n'
import { en } from '../i18n/en'
import { fr } from '../i18n/fr'
import {
  ggufOffer,
  NOT_JUDGED,
  reason,
  remoteModel,
  safetensorsOffer,
  unusable,
  USABLE,
} from '../testing/fake-backend'
import { offerProblems, reasonText, repositoryStanding, warningTexts } from './verdict'

const plain = (text: string) => text.replace(/\s/g, ' ')

const EVERY_REASON: ReasonCode[] = [
  'companion_file',
  'incomplete_model',
  'missing_model_file',
  'damaged_file',
  'not_chat_model',
  'unsupported_architecture',
  'unsupported_quantization',
  'missing_chat_template',
  'unsupported_chat_template',
  'token_missing',
  'token_refused',
  'terms_not_accepted',
  'not_enough_memory',
]

beforeEach(() => {
  i18n.locale = 'en'
})

describe('reasonText', () => {
  it.each(EVERY_REASON)('says why a model is refused for %s, in both languages', (code) => {
    expect(reasonText(reason(code))).toBe(en.models.reasons[code])
    i18n.locale = 'fr'
    expect(reasonText(reason(code))).toBe(fr.models.reasons[code])
  })

  it.each([
    ['missing_model_file', 'tokenizer.json'],
    ['unsupported_architecture', 'lfm3'],
    ['unsupported_quantization', '142'],
  ] as const)('names what %s is about, in both languages', (code, name) => {
    for (const locale of ['en', 'fr'] as const) {
      i18n.locale = locale
      expect(reasonText(reason(code, { name }))).toContain(name)
    }
  })

  it('compares what a model needs with all the memory of the computer', () => {
    const tooLarge = reason('not_enough_memory', {
      neededBytes: 48_000_000_000,
      availableBytes: 32_000_000_000,
    })

    i18n.locale = 'fr'

    expect(plain(reasonText(tooLarge))).toBe(
      'Trop gros pour cet ordinateur : il lui faut au moins 48 Go de mémoire, et il y en a 32 Go en tout',
    )
  })
})

describe('warningTexts', () => {
  it('says in words what to know first, the memory left to its own badge', () => {
    const verdict: Verdict = {
      kind: 'usable',
      warnings: ['coarse_quantization', 'reasoning_model', 'tight_memory'],
    }

    expect(warningTexts(verdict)).toEqual([
      en.models.warnings.coarse_quantization,
      en.models.warnings.reasoning_model,
    ])
    expect(warningTexts({ kind: 'usable', warnings: ['very_coarse_quantization'] })).toEqual([
      en.models.warnings.very_coarse_quantization,
    ])
  })

  it('says nothing of a model without a warning, unusable or not judged', () => {
    for (const verdict of [USABLE, unusable('companion_file'), NOT_JUDGED]) {
      expect(warningTexts(verdict)).toEqual([])
    }
  })
})

describe('a repository found by a search', () => {
  const offering = (...offers: ReturnType<typeof ggufOffer>[]) =>
    remoteModel('someone/Model', { offers })

  it('is usable as soon as one of its formats is', () => {
    const both = offering(
      ggufOffer('qwen2'),
      safetensorsOffer('qwen3', unusable('unsupported_architecture', { name: 'qwen3' })),
    )

    expect(repositoryStanding(both)).toBe('usable')
    // The other format is told apart.
    expect(offerProblems(both)).toEqual([
      'Safetensors: ' + en.models.unsupportedArchitectureShort('qwen3'),
    ])
  })

  it('is not judged when no format is usable and one is not judged', () => {
    const unknown = offering(
      ggufOffer(null, NOT_JUDGED),
      safetensorsOffer(null, unusable('incomplete_model')),
    )

    expect(repositoryStanding(unknown)).toBe('not_judged')
  })

  it('is unusable when every format is, each reason said once', () => {
    const one = offering(ggufOffer('qwen2', unusable('companion_file')))
    const same = offering(
      ggufOffer('qwen2', unusable('token_missing')),
      safetensorsOffer('qwen2', unusable('token_missing')),
    )

    expect(repositoryStanding(one)).toBe('unusable')
    expect(offerProblems(one)).toEqual([en.models.reasons.companion_file])
    expect(repositoryStanding(same)).toBe('unusable')
    expect(offerProblems(same)).toEqual([en.models.reasons.token_missing])
  })
})
