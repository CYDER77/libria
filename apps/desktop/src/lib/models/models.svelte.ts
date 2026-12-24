// The models screens' state and actions, kept out of the components so
// that they can be tested without rendering anything: the library of model
// files and the downloads, as the worker gives them. It talks to the
// outside world only through a Backend.
//
// The worker is the reference. It pushes the whole list of downloads after
// each change, and says when a download adds a model to the library, which
// is then read again. The page only adds what the worker does not measure:
// each download's speed.

import { SvelteMap, SvelteSet } from 'svelte/reactivity'

import {
  failureOf,
  type CheckedFile,
  type DownloadRequest,
  type DownloadView,
  type ErrorCode,
  type Failure,
  type FileChoice,
  type LocalModelView,
  type Quality,
  type RemoteModelView,
  type Verdict,
} from '../api'
import type { Backend } from '../backend'
import { RateMeter, remainingSeconds } from './rate'

/**
 * Where a file of the catalogue stands on this computer: in the library,
 * being downloaded (or waiting, paused, failed, refused), partly downloaded by an
 * earlier run of the app, or not there at all.
 */
export type FileStatus =
  | { kind: 'in_library' }
  | { kind: 'download'; download: DownloadView }
  | { kind: 'partial'; fraction: number }
  | { kind: 'available' }

/**
 * What the top bar says of the downloads: how far the running one has
 * gone, or that one failed while none runs.
 */
export type Indicator = { kind: 'progress'; fraction: number } | { kind: 'failed' }

/** Names a file of the catalogue: "owner/name/file". */
function keyOf(repository: string, file: string): string {
  return `${repository}/${file}`
}

/** What the worker is asked to check or to download: `file` of `model`, every file it is made of. */
function requestOf(model: RemoteModelView, file: FileChoice): DownloadRequest {
  return {
    repository: model.repository,
    format: file.format,
    files: file.files,
    licence: model.licence,
  }
}

/** The library and the downloads, as the models screens see them. */
export class ModelsSession {
  #backend: Backend
  #clock: () => number
  #library = $state<LocalModelView[]>([])
  #downloads = $state<DownloadView[]>([])
  /** The speed of each running download, by key, when known. */
  #speeds = $state<Record<string, number | null>>({})
  #meters = new Map<string, RateMeter>()
  /**
   * The files whose partial download is known to be gone since their
   * files were listed: cancelled, or complete then removed.
   */
  #discarded = new SvelteSet<string>()
  /**
   * What the own first bytes of each file read since the app started told
   * of it, before a download or during one: it outdoes the listing. Null
   * when they told nothing.
   */
  #checked = new SvelteMap<string, CheckedFile | null>()
  /** The files being checked. */
  #checking = new SvelteSet<string>()
  #error = $state<Failure | null>(null)
  #stopListening: (() => void)[] = []
  #disposed = false

  /** A session reaching the worker through `backend`, timing downloads with `clock` (ms). */
  constructor(backend: Backend, clock: () => number = () => Date.now()) {
    this.#backend = backend
    this.#clock = clock
  }

  /** Every model of the library, in the order added. */
  get library(): readonly LocalModelView[] {
    return this.#library
  }

  /** Every download not ended, in the order asked. */
  get downloads(): readonly DownloadView[] {
    return this.#downloads
  }

  /** The last failure, until dismissed or a new action starts. */
  get failure(): Failure | null {
    return this.#error
  }

  /** The code of that failure. */
  get error(): ErrorCode | null {
    return this.#error?.code ?? null
  }

  /** What the top bar says of the downloads; null when there is nothing to say. */
  get indicator(): Indicator | null {
    const running = this.#downloads.find(({ state }) => state === 'downloading')
    if (running !== undefined) {
      return { kind: 'progress', fraction: fractionOf(running.downloadedBytes, running.sizeBytes) }
    }
    if (this.#downloads.some(({ state }) => state === 'failed' || state === 'refused')) {
      return { kind: 'failed' }
    }
    return null
  }

  /** Listens to the worker's downloads and library, then reads both. */
  async start(): Promise<void> {
    try {
      const stops = await Promise.all([
        this.#backend.onDownloadsChange((downloads) => this.#onDownloads(downloads)),
        this.#backend.onLibraryChange(() => void this.#refresh()),
      ])
      if (this.#disposed) {
        stops.forEach((stop) => stop())
      } else {
        this.#stopListening = stops
      }
      this.#onDownloads(await this.#backend.listDownloads())
    } catch (rejection) {
      this.#error = failureOf(rejection)
    }
    await this.#refresh()
  }

  /** Stops listening to the worker. */
  dispose(): void {
    this.#disposed = true
    this.#stopListening.forEach((stop) => stop())
    this.#stopListening = []
  }

  async #refresh(): Promise<void> {
    try {
      this.#library = await this.#backend.listModels()
    } catch (rejection) {
      this.#error ??= failureOf(rejection)
    }
  }

  #onDownloads(downloads: DownloadView[]): void {
    this.#downloads = downloads
    const speeds: Record<string, number | null> = {}
    const meters = new Map<string, RateMeter>()
    for (const download of downloads) {
      if (download.refusal !== null) {
        this.#checked.set(keyOf(download.repository, download.file), {
          verdict: { kind: 'unusable', reason: download.refusal },
          quality: null,
        })
      }
      // A download that does not run has no speed; once it runs again, its
      // speed is measured afresh.
      if (download.state === 'downloading') {
        const key = keyOf(download.repository, download.file)
        const meter = this.#meters.get(key) ?? new RateMeter()
        meter.add(download.downloadedBytes, this.#clock())
        meters.set(key, meter)
        speeds[key] = meter.bytesPerSecond
      }
    }
    this.#meters = meters
    this.#speeds = speeds
  }

  /** Asks the user for a GGUF file and adds it to the library where it is, without loading it. */
  async importFile(): Promise<void> {
    await this.#import(() => this.#backend.chooseModelFile())
  }

  /**
   * Asks the user for a safetensors model's folder and adds it to the
   * library where it is, without loading it.
   */
  async importFolder(): Promise<void> {
    await this.#import(() => this.#backend.chooseModelFolder())
  }

  /** Imports the path `choose` resolves with, unless the user cancelled. */
  async #import(choose: () => Promise<string | null>): Promise<void> {
    this.#error = null
    try {
      const path = await choose()
      if (path !== null) {
        await this.#backend.importModel(path)
      }
    } catch (rejection) {
      this.#error = failureOf(rejection)
    }
    await this.#refresh()
  }

  /** Takes `model` out of the library; a downloaded one's files are deleted. */
  async remove(model: LocalModelView): Promise<void> {
    this.#error = null
    try {
      await this.#backend.removeModel(model.path)
      if (model.origin.kind === 'downloaded') {
        this.#discarded.add(keyOf(model.origin.repository, model.origin.file))
      }
    } catch (rejection) {
      this.#error = failureOf(rejection)
    }
    await this.#refresh()
  }

  /**
   * Downloads the model `file` of `model`, every file it is made of,
   * whose licence the user has accepted.
   */
  async download(model: RemoteModelView, file: FileChoice): Promise<void> {
    await this.#act(() => this.#backend.startDownload(requestOf(model, file)))
  }

  /**
   * Has the first bytes of the model `file` of `model` read, before the user
   * downloads it, when they may tell more than its listing and were not read
   * already. A check that fails is no error to show: the download will check
   * the file.
   */
  async check(model: RemoteModelView, file: FileChoice): Promise<void> {
    const key = keyOf(model.repository, file.name)
    if (!file.worthChecking || this.#checked.has(key) || this.#checking.has(key)) {
      return
    }
    this.#checking.add(key)
    try {
      this.#checked.set(key, await this.#backend.checkModelFile(requestOf(model, file)))
    } catch (rejection) {
      console.warn('a file could not be checked before its download', rejection)
    } finally {
      this.#checking.delete(key)
    }
  }

  /** Whether the first bytes of `file` of `repository` are being read. */
  isChecking(repository: string, file: FileChoice): boolean {
    return this.#checking.has(keyOf(repository, file.name))
  }

  /** Whether LibrIA can run `file` of `repository`, by its own first bytes once they were read. */
  verdictOf(repository: string, file: FileChoice): Verdict {
    return this.#checked.get(keyOf(repository, file.name))?.verdict ?? file.verdict
  }

  /**
   * How much of the model's precision `file` of `repository` keeps: by the
   * bits its weights really take once its first bytes were read, as its name
   * says until then. Null when nothing tells.
   */
  qualityOf(repository: string, file: FileChoice): Quality | null {
    return this.#checked.get(keyOf(repository, file.name))?.quality ?? file.quality
  }

  /** Pauses `download`, keeping what arrived. */
  async pause(download: DownloadView): Promise<void> {
    await this.#act(() => this.#backend.pauseDownload(download.repository, download.file))
  }

  /** Queues the paused or failed `download` again. */
  async resume(download: DownloadView): Promise<void> {
    await this.#act(() => this.#backend.resumeDownload(download.repository, download.file))
  }

  /** Cancels `download` and deletes what arrived. */
  async cancel(download: DownloadView): Promise<void> {
    const cancelled = await this.#act(() =>
      this.#backend.cancelDownload(download.repository, download.file),
    )
    if (cancelled) {
      this.#discarded.add(keyOf(download.repository, download.file))
    }
  }

  /** Runs `action`, reporting its failure; resolves with whether it succeeded. */
  async #act(action: () => Promise<void>): Promise<boolean> {
    this.#error = null
    try {
      await action()
      return true
    } catch (rejection) {
      this.#error = failureOf(rejection)
      return false
    }
  }

  /** The bytes per second `download` receives, when it runs and that is known. */
  speedOf(download: DownloadView): number | null {
    return this.#speeds[keyOf(download.repository, download.file)] ?? null
  }

  /** The seconds `download` has left at its speed, when that is known. */
  remainingOf(download: DownloadView): number | null {
    return remainingSeconds(download.sizeBytes, download.downloadedBytes, this.speedOf(download))
  }

  /** Where `file` of `repository` stands on this computer. */
  statusOf(repository: string, file: FileChoice): FileStatus {
    const inLibrary = this.#library.some(
      ({ origin, missing }) =>
        !missing &&
        origin.kind === 'downloaded' &&
        origin.repository === repository &&
        origin.file === file.name,
    )
    if (inLibrary) {
      return { kind: 'in_library' }
    }
    const download = this.#downloads.find(
      (download) => download.repository === repository && download.file === file.name,
    )
    if (download !== undefined) {
      return { kind: 'download', download }
    }
    if (file.partialBytes > 0 && !this.#discarded.has(keyOf(repository, file.name))) {
      return { kind: 'partial', fraction: fractionOf(file.partialBytes, file.sizeBytes) }
    }
    return { kind: 'available' }
  }

  /** Hides the last failure. */
  dismissError(): void {
    this.#error = null
  }
}

/** `part` as a share of `whole`, from 0 to 1. */
function fractionOf(part: number, whole: number): number {
  return whole === 0 ? 0 : Math.min(part / whole, 1)
}

/** The two tabs of the models screen: the user's models, and the catalogue. */
export type ModelsTab = 'mine' | 'discover'
