// The warnings a model of the catalogue may need before it is downloaded,
// shared by the results, the repository and the licence dialog.

import type { ArchitectureView, FileChoice, RemoteModelView } from '../api'
import type { Messages } from '../i18n'

/**
 * The architectures of `model` LibrIA cannot chat with, one per format:
 * its files in that format would download, then not load, or load and not
 * chat. An architecture the catalogue does not name is not among them:
 * nothing is known against it.
 */
export function unusableArchitectures(model: RemoteModelView): ArchitectureView[] {
  return model.architectures.filter(({ support }) => support !== 'supported')
}

/** The names of `model`'s architectures, each once: its formats often share one. */
export function architectureNames(model: RemoteModelView): string[] {
  return [...new Set(model.architectures.map(({ name }) => name))]
}

/**
 * Why LibrIA could not chat with the model `file` of `model`, in the words
 * of `m`; null when it can, as far as the catalogue says.
 */
export function architectureWarning(
  model: RemoteModelView,
  file: FileChoice,
  m: Messages['models'],
): string | null {
  const architecture = unusableArchitectures(model).find(({ format }) => format === file.format)
  if (architecture === undefined) {
    return null
  }
  return architecture.support === 'not_chat'
    ? m.notChatWarning(architecture.name)
    : m.architectureWarning[architecture.format](architecture.name)
}

/**
 * Whether `file` is an unquantized model too large for the free memory:
 * the largest form of a model, which will most likely not load.
 */
export function tooLargeUnquantized(file: FileChoice): boolean {
  return file.unquantized && file.memoryFit === 'too_large'
}
