// The Discover tab's state and actions: searching the catalogue as the
// user types, in the format chosen, and opening a repository to choose one
// of its models. Kept out of the components so that it can be tested
// without rendering.
//
// Each search and each listing goes over the network and may answer late:
// only the answer to the latest request is kept, so an old answer never
// replaces a newer one.

import {
  errorCode,
  type ErrorCode,
  type FileChoice,
  type ModelFormat,
  type RemoteModelView,
  type SetAsideFile,
  type Suggestion,
} from '../api'
import type { Backend } from '../backend'

/**
 * How long the user must stop typing before the text is searched: a
 * search per key would make Hugging Face limit the app's requests.
 */
export const SEARCH_DELAY_MS = 300

/** A repository opened to choose a file, while its files are listed and after. */
export interface OpenedRepository {
  model: RemoteModelView
  /** Null until listed, or when the listing failed. */
  files: FileChoice[] | null
  /** Which of them to choose. */
  suggestion: Suggestion
  /** What cannot be downloaded as a model, with why; empty until listed. */
  setAside: SetAsideFile[]
  /** The memory the hints are for; null until listed, or when the system did not say. */
  availableMemory: number | null
  /** Why the listing failed. */
  error: ErrorCode | null
  /**
   * The GGUF versions of its safetensors model; null until known, when they
   * could not be looked for, or when it holds GGUF files itself.
   */
  ggufVersions: RemoteModelView[] | null
  /** Why they could not be looked for. */
  ggufVersionsError: ErrorCode | null
}

/** Whether GGUF versions of `model` are looked for: not when it holds GGUF files itself. */
export function wantsGgufVersions({ offers }: RemoteModelView): boolean {
  return offers.length > 0 && offers.every(({ format }) => format === 'safetensors')
}

/** The catalogue as the Discover tab sees it. */
export class CatalogueSearch {
  #backend: Backend
  #text = $state('')
  /** The format searched; null for any. */
  #format = $state<ModelFormat | null>(null)
  /** The text of the results shown; null before the first answer. */
  #searchedText = $state<string | null>(null)
  #results = $state<RemoteModelView[]>([])
  #next = $state<string | null>(null)
  #searching = $state(false)
  #error = $state<ErrorCode | null>(null)
  #opened = $state<OpenedRepository | null>(null)
  #timer: ReturnType<typeof setTimeout> | undefined
  /** The text of the latest search asked, to ask it only once. */
  #requestedText: string | null = null
  /** Whether the tab shows. */
  #shown = false
  /** Whether the user's access changed since the tab was last shown. */
  #accessIsOld = false
  /** Counts the searches, so that only the latest answer is kept. */
  #searches = 0
  /** Counts the listings, so that only the latest answer is kept. */
  #listings = 0

  constructor(backend: Backend) {
    this.#backend = backend
  }

  /** The text in the search field, as typed. */
  get text(): string {
    return this.#text
  }

  /** The format the repositories found offer; null for any. */
  get format(): ModelFormat | null {
    return this.#format
  }

  /** The repositories found, in the catalogue's order: the most downloaded first. */
  get results(): readonly RemoteModelView[] {
    return this.#results
  }

  /** The text the results are for ("" for the most downloaded); null before any. */
  get searchedText(): string | null {
    return this.#searchedText
  }

  /** Whether a search, or the next page, is on its way. */
  get searching(): boolean {
    return this.#searching
  }

  /** Whether the catalogue has more results to give. */
  get canLoadMore(): boolean {
    return this.#next !== null && !this.#searching
  }

  /** Why the last search failed. */
  get error(): ErrorCode | null {
    return this.#error
  }

  /** The repository opened, if any. */
  get opened(): OpenedRepository | null {
    return this.#opened
  }

  /**
   * Shows the most downloaded repositories, unless a search was already
   * made; called each time the tab shows.
   */
  async start(): Promise<void> {
    this.#shown = true
    const accessIsOld = this.#accessIsOld
    this.#accessIsOld = false
    if (this.#requestedText === null) {
      await this.#search(this.#text.trim())
    } else if (accessIsOld) {
      await this.#askGatedAgain()
    }
  }

  /** Takes `text` as typed; it is searched once the user stops typing. */
  type(text: string): void {
    this.#text = text
    clearTimeout(this.#timer)
    this.#timer = setTimeout(() => {
      const wanted = text.trim()
      if (wanted !== this.#requestedText || this.#error !== null) {
        void this.#search(wanted)
      }
    }, SEARCH_DELAY_MS)
  }

  /** Searches the text typed again, at once, in `format` (null for any), unless it is the one shown. */
  async chooseFormat(format: ModelFormat | null): Promise<void> {
    if (format === this.#format) {
      return
    }
    this.#format = format
    clearTimeout(this.#timer)
    await this.#search(this.#text.trim())
  }

  /** Searches the text typed again, at once. */
  async retry(): Promise<void> {
    clearTimeout(this.#timer)
    await this.#search(this.#text.trim())
  }

  async #search(text: string): Promise<void> {
    this.#searches += 1
    const search = this.#searches
    this.#requestedText = text
    this.#searching = true
    this.#error = null
    try {
      const page = await this.#backend.searchModels(text, this.#format, null)
      if (search === this.#searches) {
        this.#results = page.models
        this.#next = page.next
      }
    } catch (rejection) {
      if (search === this.#searches) {
        this.#results = []
        this.#next = null
        this.#error = errorCode(rejection)
      }
    } finally {
      if (search === this.#searches) {
        this.#searchedText = text
        this.#searching = false
      }
    }
  }

  /** Adds the next page of results. */
  async loadMore(): Promise<void> {
    const after = this.#next
    const text = this.#searchedText
    if (after === null || text === null || this.#searching) {
      return
    }
    this.#searches += 1
    const search = this.#searches
    this.#searching = true
    this.#error = null
    try {
      const page = await this.#backend.searchModels(text, this.#format, after)
      if (search === this.#searches) {
        this.#results = [...this.#results, ...page.models]
        this.#next = page.next
      }
    } catch (rejection) {
      // The results already shown stay; the next page can be asked again.
      if (search === this.#searches) {
        this.#error = errorCode(rejection)
      }
    } finally {
      if (search === this.#searches) {
        this.#searching = false
      }
    }
  }

  /** Opens `model`: lists its files and, beside, looks for its GGUF versions. */
  async open(model: RemoteModelView): Promise<void> {
    this.#listings += 1
    const listing = this.#listings
    this.#opened = {
      model,
      files: null,
      suggestion: { kind: 'not_known' },
      setAside: [],
      availableMemory: null,
      error: null,
      ggufVersions: null,
      ggufVersionsError: null,
    }
    await Promise.all([
      this.#listFiles(model, listing),
      wantsGgufVersions(model) ? this.#findGgufVersions(model, listing) : null,
    ])
  }

  async #listFiles({ repository }: RemoteModelView, listing: number): Promise<void> {
    try {
      this.#complete(listing, await this.#backend.listModelFiles(repository))
    } catch (rejection) {
      this.#complete(listing, { error: errorCode(rejection) })
    }
  }

  async #findGgufVersions({ repository }: RemoteModelView, listing: number): Promise<void> {
    try {
      this.#complete(listing, { ggufVersions: await this.#backend.ggufVersions(repository) })
    } catch (rejection) {
      this.#complete(listing, { ggufVersionsError: errorCode(rejection) })
    }
  }

  /** Adds `answer` to the repository opened, unless another was opened since. */
  #complete(listing: number, answer: Partial<OpenedRepository>): void {
    if (listing === this.#listings && this.#opened !== null) {
      this.#opened = { ...this.#opened, ...answer }
    }
  }

  /** Opens the repository opened again, after a failure. */
  async retryFiles(): Promise<void> {
    if (this.#opened !== null) {
      await this.open(this.#opened.model)
    }
  }

  /** Goes back to the results. */
  close(): void {
    this.#listings += 1
    this.#opened = null
  }

  /** Tells that the tab no longer shows. */
  hide(): void {
    this.#shown = false
  }

  /**
   * Tells that the user gave, changed or deleted the token of their
   * account: what Hugging Face said of the gated repositories is old. They
   * are asked for again once the tab shows, since nothing goes online
   * before.
   */
  accessChanged(): void {
    if (this.#shown) {
      void this.#askGatedAgain()
    } else {
      this.#accessIsOld = true
    }
  }

  /** Asks again for the results, and for the repository opened, when there is a gated one. */
  async #askGatedAgain(): Promise<void> {
    await Promise.all([
      this.#results.some(({ gated }) => gated) ? this.#search(this.#text.trim()) : null,
      this.#opened?.model.gated ? this.retryFiles() : null,
    ])
  }

  /** Drops the search waiting for the user to stop typing. */
  dispose(): void {
    clearTimeout(this.#timer)
  }
}
