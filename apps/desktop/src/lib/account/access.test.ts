import { describe, expect, it } from 'vitest'

import type { Offer } from '../api'
import {
  ggufOffer,
  NOT_JUDGED,
  remoteModel,
  safetensorsOffer,
  unusable,
  USABLE,
} from '../testing/fake-backend'
import { accessRemedy, uselessWithAccess } from './access'

describe('accessRemedy', () => {
  it('sends the user to the settings for a token, and to the model page for its terms', () => {
    expect(accessRemedy('token_missing')).toBe('settings')
    expect(accessRemedy('token_refused')).toBe('settings')
    expect(accessRemedy('terms_not_accepted')).toBe('model_page')
  })

  it('has nothing to say of the other failures', () => {
    expect(accessRemedy('offline')).toBeNull()
    expect(accessRemedy('repository_not_found')).toBeNull()
  })
})

describe('uselessWithAccess', () => {
  const offering = (...offers: Offer[]) =>
    remoteModel('meta-llama/Llama', { gated: true, offers })

  it('is so when every format is unusable for another reason than access', () => {
    const mamba = unusable('unsupported_architecture', { name: 'mamba' })

    expect(uselessWithAccess(offering(ggufOffer('mamba', mamba)))).toBe(true)
    expect(
      uselessWithAccess(offering(ggufOffer('mamba', mamba), safetensorsOffer('mamba', mamba))),
    ).toBe(true)
  })

  it('is not so as long as one format may run', () => {
    const mamba = ggufOffer('mamba', unusable('unsupported_architecture', { name: 'mamba' }))

    for (const verdict of [
      USABLE,
      NOT_JUDGED,
      unusable('token_missing'),
      unusable('token_refused'),
      unusable('terms_not_accepted'),
    ]) {
      expect(uselessWithAccess(offering(mamba, safetensorsOffer('llama', verdict)))).toBe(false)
    }
  })
})
