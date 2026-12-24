// Why a download, a load or an import failed, in the UI's language. Most
// failures have a fixed message (`errors` in lib/i18n); some say more when
// the worker told it: the space or memory missing, how long Hugging Face
// asked to wait, what a model is made of.

import type { DownloadFailure, Failure } from '../api'
import type { ThinkingAdvice } from '../chat/thinking'
import { i18n } from '../i18n'
import { formatBytes, formatDuration } from './format'

/** The message telling the user why `failure` stopped a download, and what to do. */
export function failureMessage({
  code,
  neededBytes,
  availableBytes,
  retryAfterSeconds,
}: DownloadFailure): string {
  const { m, locale } = i18n
  if (code === 'not_enough_disk_space' && neededBytes !== null && availableBytes !== null) {
    return m.models.notEnoughSpace(
      formatBytes(neededBytes, locale),
      formatBytes(availableBytes, locale),
    )
  }
  if (code === 'rate_limited' && retryAfterSeconds !== null) {
    return m.models.rateLimitedFor(formatDuration(retryAfterSeconds, locale))
  }
  return m.errors[code]
}

/**
 * The message telling the user why what they asked failed, and what to do.
 * Some models stop before their first word when they do not think, or think
 * little: `advice` is what to change against it.
 */
export function errorMessage(
  { code, name, neededBytes, availableBytes, details }: Failure,
  { advice = null }: { advice?: ThinkingAdvice | null } = {},
): string {
  const { m, locale } = i18n
  if (code === 'empty_reply' && advice !== null) {
    return advice === 'think' ? m.chat.emptyWithoutThinking : m.chat.emptyWithLittleEffort
  }
  if (code === 'not_enough_memory' && neededBytes !== null && availableBytes !== null) {
    return m.models.notEnoughMemory(
      formatBytes(neededBytes, locale),
      formatBytes(availableBytes, locale),
    )
  }
  if (code === 'engine_failure' && details !== null) {
    return m.models.loadFailed
  }
  if (name !== null) {
    switch (code) {
      case 'missing_model_file':
        return m.models.missingFile(name)
      case 'unsupported_architecture':
        return m.models.unsupportedArchitecture(name)
      case 'unsupported_quantization':
        return m.models.unsupportedQuantization(name)
    }
  }
  return m.errors[code]
}
