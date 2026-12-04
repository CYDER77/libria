// The warnings a model of the catalogue may need before it is downloaded,
// shared by the results, the repository and the licence dialog.

import type { FileChoice, RemoteModelView } from '../api'

/**
 * Whether `model` offers safetensors weights of an architecture this
 * version of LibrIA cannot run: they would download, then not load. Its
 * GGUF files, run by llama.cpp, are not concerned.
 */
export function architectureUnsupported(
  model: RemoteModelView,
): model is RemoteModelView & { architecture: string } {
  return (
    model.architectureSupported === false &&
    model.architecture !== null &&
    model.formats.includes('safetensors')
  )
}

/** Whether the model `file` of `model` is safetensors weights LibrIA cannot run. */
export function cannotRun(model: RemoteModelView, file: FileChoice): boolean {
  return file.format === 'safetensors' && architectureUnsupported(model)
}

/**
 * Whether `file` is an unquantized model too large for the free memory:
 * the largest form of a model, which will most likely not load.
 */
export function tooLargeUnquantized(file: FileChoice): boolean {
  return file.unquantized && file.memoryFit === 'too_large'
}
