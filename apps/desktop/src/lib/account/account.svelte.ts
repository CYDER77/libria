// The settings screen's state and actions on the user's Hugging Face
// account, kept out of the component so that they can be tested without
// rendering. The token goes to the worker once, when the user saves it, and
// never comes back: only its account does.
//
// Showing the account asks only the system's keychain. Hugging Face is asked
// when the user saves a token, or has the one kept checked again.

import { errorCode, type AccountView, type ErrorCode, type TokenPages } from '../api'
import type { Backend } from '../backend'

/** What is being done with the token. */
export type TokenActivity = 'reading' | 'saving' | 'checking' | 'deleting'

/** What the user asked of the token that failed, and why. */
export interface TokenFailure {
  during: 'save' | 'check' | 'delete'
  code: ErrorCode
}

/** The user's Hugging Face account, as the settings screen sees it. */
export class AccountSession {
  #backend: Backend
  #onChange: () => void
  #account = $state<AccountView | null>(null)
  #pages = $state<TokenPages | null>(null)
  #activity = $state<TokenActivity | null>(null)
  #unreadable = $state<ErrorCode | null>(null)
  #failure = $state<TokenFailure | null>(null)
  #refused = $state(false)
  #accepted = $state(false)

  /**
   * An account reached through `backend`; `onChange` is called each time what
   * it gives access to may have changed.
   */
  constructor(backend: Backend, onChange: () => void = () => {}) {
    this.#backend = backend
    this.#onChange = onChange
  }

  /** The account of the token kept, as it was when last checked; null without one. */
  get account(): AccountView | null {
    return this.#account
  }

  /** Where the user makes and revokes tokens; null until known. */
  get pages(): TokenPages | null {
    return this.#pages
  }

  /** What is being done, if anything. */
  get activity(): TokenActivity | null {
    return this.#activity
  }

  /** Why the keychain could not be read: no token can be kept meanwhile. */
  get unreadable(): ErrorCode | null {
    return this.#unreadable
  }

  /** What the user asked last and failed. */
  get failure(): TokenFailure | null {
    return this.#failure
  }

  /** Whether Hugging Face refused the token kept, last time it was asked. */
  get refused(): boolean {
    return this.#refused
  }

  /** Whether Hugging Face has just accepted the token kept. */
  get accepted(): boolean {
    return this.#accepted
  }

  /** Reads the account from the keychain, as the screen opens. */
  async open(): Promise<void> {
    await this.#act('reading', async () => {
      try {
        this.#pages = await this.#backend.tokenPages()
        this.#account = await this.#backend.account()
        this.#unreadable = null
      } catch (rejection) {
        this.#account = null
        this.#unreadable = errorCode(rejection)
      }
    })
  }

  /** Has `token` checked and kept; resolves with whether it was. */
  async save(token: string): Promise<boolean> {
    return this.#act('saving', async () => {
      try {
        this.#account = await this.#backend.saveToken(token)
      } catch (rejection) {
        this.#failure = { during: 'save', code: errorCode(rejection) }
        return
      }
      this.#refused = false
      this.#onChange()
    })
  }

  /** Asks Hugging Face whether it still accepts the token kept. */
  async check(): Promise<void> {
    await this.#act('checking', async () => {
      try {
        this.#account = await this.#backend.checkToken()
      } catch (rejection) {
        const code = errorCode(rejection)
        if (code === 'token_refused') {
          this.#refused = true
        } else {
          this.#failure = { during: 'check', code }
        }
        return
      }
      this.#refused = false
      this.#accepted = this.#account !== null
      this.#onChange()
    })
  }

  /** Deletes the token kept. */
  async remove(): Promise<void> {
    await this.#act('deleting', async () => {
      try {
        await this.#backend.deleteToken()
      } catch (rejection) {
        this.#failure = { during: 'delete', code: errorCode(rejection) }
        return
      }
      this.#account = null
      this.#refused = false
      this.#onChange()
    })
  }

  /**
   * Runs `action`, unless another runs, in place of what the last one said;
   * resolves with whether it ran without a failure.
   */
  async #act(activity: TokenActivity, action: () => Promise<void>): Promise<boolean> {
    if (this.#activity !== null) {
      return false
    }
    this.#activity = activity
    this.#failure = null
    this.#accepted = false
    try {
      await action()
    } finally {
      this.#activity = null
    }
    return this.#failure === null
  }
}
