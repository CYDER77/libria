// What the user can do about a gated repository that does not let them in:
// give LibrIA a token, or accept the terms on the repository's page.

import type { ErrorCode, RemoteModelView } from '../api'

/** Where the user gets access: LibrIA's settings, or the model's page on Hugging Face. */
export type AccessRemedy = 'settings' | 'model_page'

/** Where `code` sends the user, or null when it is not about access. */
export function accessRemedy(code: ErrorCode): AccessRemedy | null {
  switch (code) {
    case 'token_missing':
    case 'token_refused':
      return 'settings'
    case 'terms_not_accepted':
      return 'model_page'
    default:
      return null
  }
}

/**
 * Whether LibrIA could run nothing of `model` even with access to it: no
 * use, then, in asking the user to accept its terms.
 */
export function uselessWithAccess({ offers }: RemoteModelView): boolean {
  return offers.every(
    ({ verdict }) => verdict.kind === 'unusable' && accessRemedy(verdict.reason.code) === null,
  )
}
