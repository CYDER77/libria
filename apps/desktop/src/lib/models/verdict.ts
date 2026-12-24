// Whether LibrIA can run a model of the catalogue, in the UI's language:
// why it cannot, what to know first when it can, and what a repository
// found by a search comes to over the formats it offers. The verdicts
// themselves are the worker's.

import type { FileChoice, Reason, RemoteModelView, Verdict } from '../api'
import { i18n } from '../i18n'
import { formatBytes } from './format'

/** Why LibrIA cannot run a model, in a few words. */
export function reasonText({ code, name, neededBytes, availableBytes }: Reason): string {
  const { m, locale } = i18n
  if (code === 'not_enough_memory' && neededBytes !== null && availableBytes !== null) {
    return m.models.tooLargeForComputer(
      formatBytes(neededBytes, locale),
      formatBytes(availableBytes, locale),
    )
  }
  if (name !== null) {
    switch (code) {
      case 'missing_model_file':
        return m.models.missingFileShort(name)
      case 'unsupported_architecture':
        return m.models.unsupportedArchitectureShort(name)
      case 'unsupported_quantization':
        return m.models.unsupportedQuantizationShort(name)
    }
  }
  return m.models.reasons[code]
}

/**
 * What the user should know before running a usable model, in words. The
 * memory free now is not among it: each file says whether it fits.
 */
export function warningTexts(verdict: Verdict): string[] {
  if (verdict.kind !== 'usable') {
    return []
  }
  return verdict.warnings
    .filter((warning) => warning !== 'tight_memory')
    .map((warning) => i18n.m.models.warnings[warning])
}

/**
 * What `model` comes to: usable as soon as one of its formats is, unusable
 * when all of them are, not judged otherwise.
 */
export function repositoryStanding({ offers }: RemoteModelView): Verdict['kind'] {
  if (offers.some(({ verdict }) => verdict.kind === 'usable')) {
    return 'usable'
  }
  return offers.every(({ verdict }) => verdict.kind === 'unusable') ? 'unusable' : 'not_judged'
}

/**
 * Why LibrIA cannot run what `model` offers, each reason once. When the
 * formats differ, each reason names its own.
 */
export function offerProblems(model: RemoteModelView): string[] {
  const { m } = i18n
  const problems = model.offers.flatMap(({ format, verdict }) =>
    verdict.kind === 'unusable' ? [{ format, text: reasonText(verdict.reason) }] : [],
  )
  const shared =
    problems.length === model.offers.length &&
    problems.every(({ text }) => text === problems[0].text)
  return shared
    ? problems.slice(0, 1).map(({ text }) => text)
    : problems.map(({ format, text }) => m.models.reasonIn(m.models.formats[format], text))
}

/** The names of `model`'s architectures, each once: its formats often share one. */
export function architectureNames({ offers }: RemoteModelView): string[] {
  return [...new Set(offers.flatMap(({ architecture }) => architecture ?? []))]
}

/**
 * Whether `file` is an unquantized model too large for the free memory:
 * the largest form of a model, which will most likely not load now.
 */
export function tooLargeUnquantized(file: FileChoice): boolean {
  return file.quality === 'unquantized' && file.memoryFit === 'too_large'
}
