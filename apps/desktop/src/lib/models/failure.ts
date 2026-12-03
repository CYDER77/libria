// Why a download failed, in the UI's language. Most failures have a fixed
// message (`errors` in lib/i18n); two say more when the worker gave the
// numbers: the disk space missing, and how long Hugging Face asked to wait.

import type { DownloadFailure } from '../api'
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
