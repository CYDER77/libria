import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { RemoteModelView, RepositoryFiles, SearchPage } from '../api'
import {
  FakeBackend,
  fileChoice,
  ggufOffer,
  remoteModel,
  safetensorsOffer,
  safetensorsRepository,
  setAsideFile,
} from '../testing/fake-backend'
import { CatalogueSearch, SEARCH_DELAY_MS } from './catalogue.svelte'

const QWEN = remoteModel('Qwen/Qwen2.5-0.5B-Instruct-GGUF')
const LLAMA = remoteModel('bartowski/Llama-3.2-1B-Instruct-GGUF')
const QWEN_SAFETENSORS = safetensorsRepository('Qwen/Qwen2.5-0.5B-Instruct')
const FILES: RepositoryFiles = {
  availableMemory: 8_000_000_000,
  files: [fileChoice('qwen2.5-0.5b-instruct-q4_k_m.gguf', 400_000_000)],
  suggestion: { kind: 'not_known' },
  setAside: [setAsideFile('mmproj-f16.gguf', 900_000_000, 'companion_file')],
}

let backend: FakeBackend
let catalogue: CatalogueSearch

beforeEach(() => {
  vi.useFakeTimers()
  backend = new FakeBackend()
  backend.catalogue = [QWEN, LLAMA]
  backend.repositoryFiles.set(QWEN.repository, FILES)
  catalogue = new CatalogueSearch(backend)
})

afterEach(() => {
  catalogue.dispose()
  vi.useRealTimers()
})

/** Lets the time pass, and the promises it settles run. */
const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms)

/** A promise the test settles, with its settling functions. */
function held<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((settle) => {
    resolve = settle
  })
  return { promise, resolve }
}

describe('searching', () => {
  it('shows the most downloaded repositories at once when started', async () => {
    await catalogue.start()

    expect(backend.searches).toEqual([{ text: '', format: null, after: null }])
    expect(catalogue.results).toEqual([QWEN, LLAMA])
    expect(catalogue.searchedText).toBe('')
  })

  it('searches once the user has stopped typing for a moment', async () => {
    await catalogue.start()

    catalogue.type('q')
    await wait(100)
    catalogue.type('qw')
    await wait(SEARCH_DELAY_MS - 1)
    expect(backend.searches).toHaveLength(1)

    await wait(1)

    expect(backend.searches.slice(1)).toEqual([{ text: 'qw', format: null, after: null }])
    expect(catalogue.results).toEqual([QWEN])
    expect(catalogue.searchedText).toBe('qw')
  })

  it('ignores the blanks around the text, and does not search the same text twice', async () => {
    await catalogue.start()

    catalogue.type('  qwen ')
    await wait(SEARCH_DELAY_MS)
    catalogue.type('qwen')
    await wait(SEARCH_DELAY_MS)

    expect(backend.searches.slice(1)).toEqual([{ text: 'qwen', format: null, after: null }])
  })

  it('shows the text typed at once, before searching it', async () => {
    catalogue.type('lla')

    expect(catalogue.text).toBe('lla')
    expect(backend.searches).toEqual([])
  })

  it('adds the next page of results when asked', async () => {
    backend.catalogue = Array.from({ length: 25 }, (_, n) => remoteModel(`Qwen/Model-${n}`))
    await catalogue.start()
    expect(catalogue.results).toHaveLength(20)
    expect(catalogue.canLoadMore).toBe(true)

    await catalogue.loadMore()

    expect(backend.searches.at(-1)).toEqual({ text: '', format: null, after: '20' })
    expect(catalogue.results).toHaveLength(25)
    expect(catalogue.canLoadMore).toBe(false)
  })

  it('keeps only the answer of the latest search', async () => {
    const late = held<SearchPage>()
    const answers = [late.promise, Promise.resolve({ models: [LLAMA], next: null })]
    backend.searchModels = (text, format, after) => {
      backend.searches.push({ text, format, after })
      return answers.shift() ?? Promise.reject('internal')
    }

    void catalogue.start()
    catalogue.type('llama')
    await wait(SEARCH_DELAY_MS)
    late.resolve({ models: [QWEN], next: null })
    await wait(0)

    expect(catalogue.results).toEqual([LLAMA])
    expect(catalogue.searching).toBe(false)
  })

  it('reports a failed search, and tries again when asked', async () => {
    backend.searchFailure = 'offline'

    await catalogue.start()

    expect(catalogue.error).toBe('offline')
    expect(catalogue.results).toEqual([])

    backend.searchFailure = null
    await catalogue.retry()

    expect(catalogue.error).toBeNull()
    expect(catalogue.results).toEqual([QWEN, LLAMA])
  })

  it('searches again at once in the format chosen, for the same text', async () => {
    backend.catalogue = [QWEN, QWEN_SAFETENSORS, LLAMA]
    await catalogue.start()
    catalogue.type('qwen')
    await wait(SEARCH_DELAY_MS)

    await catalogue.chooseFormat('safetensors')

    expect(catalogue.format).toBe('safetensors')
    expect(backend.searches.at(-1)).toEqual({ text: 'qwen', format: 'safetensors', after: null })
    expect(catalogue.results).toEqual([QWEN_SAFETENSORS])
  })

  it('keeps the format chosen for the text typed next and the next page', async () => {
    backend.catalogue = Array.from({ length: 25 }, (_, n) =>
      safetensorsRepository(`Qwen/Model-${n}`),
    )
    await catalogue.start()
    await catalogue.chooseFormat('safetensors')

    await catalogue.loadMore()
    catalogue.type('model')
    await wait(SEARCH_DELAY_MS)

    expect(backend.searches.slice(-2)).toEqual([
      { text: '', format: 'safetensors', after: '20' },
      { text: 'model', format: 'safetensors', after: null },
    ])
  })

  it('does not search again when the format chosen is the one shown', async () => {
    await catalogue.start()

    await catalogue.chooseFormat(null)

    expect(backend.searches).toHaveLength(1)
  })

  it('searches nothing once disposed', async () => {
    catalogue.type('qwen')

    catalogue.dispose()
    await wait(SEARCH_DELAY_MS)

    expect(backend.searches).toEqual([])
  })
})

describe('a repository', () => {
  it('lists its files with the memory the hints are for', async () => {
    const opening = catalogue.open(QWEN)
    expect(catalogue.opened).toEqual({
      model: QWEN,
      files: null,
      suggestion: { kind: 'not_known' },
      setAside: [],
      availableMemory: null,
      error: null,
      ggufVersions: null,
      ggufVersionsError: null,
    })

    await opening

    expect(backend.fileListings).toEqual([QWEN.repository])
    expect(catalogue.opened).toEqual({
      model: QWEN,
      files: FILES.files,
      suggestion: FILES.suggestion,
      setAside: FILES.setAside,
      availableMemory: FILES.availableMemory,
      error: null,
      ggufVersions: null,
      ggufVersionsError: null,
    })
  })

  it('reports a listing that failed, and tries again when asked', async () => {
    backend.filesFailure = 'timed_out'

    await catalogue.open(QWEN)
    expect(catalogue.opened?.error).toBe('timed_out')

    backend.filesFailure = null
    await catalogue.retryFiles()

    expect(catalogue.opened?.files).toEqual(FILES.files)
  })

  it('is closed for good: a listing that answers late does not reopen it', async () => {
    const late = held<RepositoryFiles>()
    backend.listModelFiles = () => late.promise
    const opening = catalogue.open(QWEN)

    catalogue.close()
    late.resolve(FILES)
    await opening

    expect(catalogue.opened).toBeNull()
  })
})

describe('the GGUF versions of a safetensors model', () => {
  beforeEach(() => {
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, FILES)
    backend.versions.set(QWEN_SAFETENSORS.repository, [QWEN])
  })

  it('are looked for as its files are listed, without waiting for them', async () => {
    const late = held<RepositoryFiles>()
    backend.listModelFiles = () => late.promise
    const opening = catalogue.open(QWEN_SAFETENSORS)
    await wait(0)

    expect(catalogue.opened?.ggufVersions).toEqual([QWEN])
    expect(catalogue.opened?.files).toBeNull()

    late.resolve(FILES)
    await opening

    expect(catalogue.opened?.ggufVersions).toEqual([QWEN])
    expect(catalogue.opened?.files).toEqual(FILES.files)
  })

  it('are found even when its files cannot be listed, as those of a gated model', async () => {
    backend.filesFailure = 'token_missing'

    await catalogue.open(QWEN_SAFETENSORS)

    expect(catalogue.opened?.error).toBe('token_missing')
    expect(catalogue.opened?.ggufVersions).toEqual([QWEN])
  })

  it('leave its files listed when they cannot be looked for', async () => {
    backend.versionsFailure = 'timed_out'

    await catalogue.open(QWEN_SAFETENSORS)

    expect(catalogue.opened?.files).toEqual(FILES.files)
    expect(catalogue.opened?.ggufVersions).toBeNull()
    expect(catalogue.opened?.ggufVersionsError).toBe('timed_out')
  })

  it('are not looked for when the repository holds GGUF files itself', async () => {
    const both = remoteModel('someone/Both', {
      offers: [ggufOffer('qwen2'), safetensorsOffer('qwen2')],
    })
    backend.repositoryFiles.set(both.repository, FILES)

    await catalogue.open(QWEN)
    await catalogue.open(both)

    expect(backend.versionSearches).toEqual([])
  })

  it('that answer late do not show on the repository opened since', async () => {
    const late = held<RemoteModelView[]>()
    backend.ggufVersions = () => late.promise
    const opening = catalogue.open(QWEN_SAFETENSORS)

    await catalogue.open(QWEN)
    late.resolve([LLAMA])
    await opening

    expect(catalogue.opened?.model).toEqual(QWEN)
    expect(catalogue.opened?.ggufVersions).toBeNull()
  })
})

describe('once the access of the user changed', () => {
  const GATED = remoteModel('meta-llama/Llama-3.2-1B', { gated: true })

  beforeEach(() => {
    backend.repositoryFiles.set(GATED.repository, FILES)
  })

  it('asks for the gated repositories again, but only once shown', async () => {
    backend.catalogue = [QWEN, GATED]
    await catalogue.start()
    backend.filesFailure = 'token_missing'
    await catalogue.open(GATED)
    expect(catalogue.opened?.error).toBe('token_missing')
    catalogue.hide()
    backend.filesFailure = null

    catalogue.accessChanged()
    await wait(0)
    expect(backend.searches).toHaveLength(1)
    expect(backend.fileListings).toHaveLength(1)

    await catalogue.start()
    expect(backend.searches).toHaveLength(2)
    expect(catalogue.opened?.error).toBeNull()
    expect(catalogue.opened?.files).toEqual(FILES.files)

    // Once is enough.
    catalogue.hide()
    await catalogue.start()
    expect(backend.searches).toHaveLength(2)
    expect(backend.fileListings).toHaveLength(2)
  })

  it('asks at once when it changes while shown', async () => {
    backend.catalogue = [GATED]
    await catalogue.start()

    catalogue.accessChanged()
    await wait(0)

    expect(backend.searches).toHaveLength(2)
  })

  it('asks for nothing when nothing shown is gated', async () => {
    await catalogue.start()
    await catalogue.open(QWEN)

    catalogue.accessChanged()
    await wait(0)

    expect(backend.searches).toHaveLength(1)
    expect(backend.fileListings).toHaveLength(1)
  })
})
