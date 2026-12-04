// The name a model of the catalogue is shown by, before and while it is
// downloaded: the same name the library gives it once on disk.

import type { ModelFormat } from '../api'

/**
 * The name the model `choice` of `repository` ("owner/name") is shown by:
 * a GGUF file's own name; for a safetensors model, made of several files
 * in a folder named after its repository, the repository's own name.
 */
export function choiceName(
  repository: string,
  choice: { format: ModelFormat; name: string },
): string {
  if (choice.format === 'gguf') {
    return choice.name
  }
  return repository.slice(repository.indexOf('/') + 1)
}
