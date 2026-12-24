import { beforeEach, describe, expect, it, vi } from 'vitest'

import { FakeBackend, TOKEN_PAGES } from '../testing/fake-backend'
import { AccountSession } from './account.svelte'

const NICO = { name: 'nico', readsGated: true }
const KEPT = { token: 'hf_one', account: NICO }

let backend: FakeBackend
let changed: ReturnType<typeof vi.fn<() => void>>
let session: AccountSession

beforeEach(() => {
  backend = new FakeBackend()
  backend.accounts.set('hf_one', NICO)
  changed = vi.fn<() => void>()
  session = new AccountSession(backend, changed)
})

describe('opening the settings', () => {
  it('shows the account kept without asking Hugging Face', async () => {
    backend.keptToken = KEPT

    const opening = session.open()
    expect(session.activity).toBe('reading')
    await opening

    expect(session.account).toEqual(NICO)
    expect(session.pages).toEqual(TOKEN_PAGES)
    expect(session.activity).toBeNull()
    expect(backend.tokenChecks).toBe(0)
    expect(changed).not.toHaveBeenCalled()
  })

  it('says why the keychain cannot be read, and reads it again on demand', async () => {
    backend.keptToken = KEPT
    backend.keychainFailure = 'keychain_locked'
    await session.open()

    expect(session.unreadable).toBe('keychain_locked')
    expect(session.account).toBeNull()
    // The pages of Hugging Face are known all the same.
    expect(session.pages).toEqual(TOKEN_PAGES)

    backend.keychainFailure = null
    await session.open()

    expect(session.unreadable).toBeNull()
    expect(session.account).toEqual(NICO)
  })
})

describe('saving a token', () => {
  it('keeps the one Hugging Face accepts, and tells that the access changed', async () => {
    await session.open()

    const saving = session.save('hf_one')
    expect(session.activity).toBe('saving')

    expect(await saving).toBe(true)
    expect(session.account).toEqual(NICO)
    expect(session.failure).toBeNull()
    expect(session.activity).toBeNull()
    expect(changed).toHaveBeenCalledTimes(1)
  })

  it.each(['token_refused', 'offline', 'keychain_failure'] as const)(
    'keeps nothing on %s, and says why',
    async (code) => {
      await session.open()
      if (code === 'keychain_failure') {
        backend.keychainFailure = code
      } else {
        backend.accountsFailure = code
      }

      expect(await session.save('hf_one')).toBe(false)

      expect(session.failure).toEqual({ during: 'save', code })
      expect(session.account).toBeNull()
      expect(changed).not.toHaveBeenCalled()
    },
  )

  it('does one thing at a time', async () => {
    await session.open()

    const first = session.save('hf_one')
    expect(await session.save('hf_one')).toBe(false)
    await first

    expect(backend.tokenChecks).toBe(1)
  })
})

describe('checking the token kept', () => {
  beforeEach(async () => {
    backend.keptToken = KEPT
    await session.open()
  })

  it('gives the account as it is now', async () => {
    const renamed = { name: 'nico', readsGated: false }
    backend.accounts.set('hf_one', renamed)

    await session.check()

    expect(session.account).toEqual(renamed)
    expect(session.accepted).toBe(true)
    // What the token may do was perhaps changed on Hugging Face.
    expect(changed).toHaveBeenCalledTimes(1)
  })

  it('tells one refused, whose account stays known, until another is saved', async () => {
    backend.accounts.clear()

    await session.check()

    expect(session.refused).toBe(true)
    expect(session.accepted).toBe(false)
    expect(session.account).toEqual(NICO)
    // The refusal is told by itself, not as a failure of the check.
    expect(session.failure).toBeNull()

    backend.accounts.set('hf_two', NICO)
    await session.save('hf_two')

    expect(session.refused).toBe(false)
  })

  it('says when Hugging Face could not be asked, and keeps the account', async () => {
    backend.accountsFailure = 'offline'

    await session.check()

    expect(session.failure).toEqual({ during: 'check', code: 'offline' })
    expect(session.refused).toBe(false)
    expect(session.account).toEqual(NICO)
  })

  it('forgets what it last said once the settings are opened again', async () => {
    await session.check()
    await session.open()
    expect(session.accepted).toBe(false)

    backend.accountsFailure = 'offline'
    await session.check()
    await session.open()
    expect(session.failure).toBeNull()
  })
})

describe('deleting the token', () => {
  beforeEach(async () => {
    backend.keptToken = KEPT
    await session.open()
  })

  it('forgets the account, and tells that the access changed', async () => {
    await session.remove()

    expect(backend.keptToken).toBeNull()
    expect(session.account).toBeNull()
    expect(changed).toHaveBeenCalledTimes(1)
  })

  it('says why it failed, and keeps the account', async () => {
    backend.keychainFailure = 'keychain_locked'

    await session.remove()

    expect(session.failure).toEqual({ during: 'delete', code: 'keychain_locked' })
    expect(session.account).toEqual(NICO)
    expect(changed).not.toHaveBeenCalled()
  })
})
