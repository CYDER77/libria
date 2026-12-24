import { beforeEach, describe, expect, it } from 'vitest'

import type { FileChoice } from '../api'
import {
  downloadedModel,
  FakeBackend,
  fileChoice,
  importedModel,
  NOT_JUDGED,
  remoteModel,
  safetensorsChoice,
  safetensorsRepository,
  unusable,
  USABLE,
} from '../testing/fake-backend'
import { ModelsSession } from './models.svelte'

/** Lets pending promise callbacks run. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

const QWEN = remoteModel('Qwen/Qwen2.5-0.5B-Instruct-GGUF')
const SMALL = fileChoice('qwen2.5-0.5b-instruct-q4_k_m.gguf', 400_000_000, {
  quantization: 'Q4_K_M',
})
const LARGE = fileChoice('qwen2.5-0.5b-instruct-f16.gguf', 1_000_000_000, {
  quantization: 'F16',
})

let backend: FakeBackend
/** The time the session reads, in milliseconds; tests move it on. */
let now: number
let models: ModelsSession

beforeEach(async () => {
  backend = new FakeBackend()
  now = 0
  models = new ModelsSession(backend, () => now)
})

async function started(): Promise<ModelsSession> {
  await models.start()
  return models
}

async function download(file: FileChoice = SMALL): Promise<void> {
  await models.download(QWEN, file)
}

describe('the library', () => {
  it('is read at the start, with the downloads not ended', async () => {
    backend.library = [importedModel('/home/user/a.gguf')]
    backend.downloads = [
      {
        repository: QWEN.repository,
        file: SMALL.name,
        format: 'gguf',
        fileCount: 1,
        sizeBytes: SMALL.sizeBytes,
        downloadedBytes: 100,
        licence: 'apache-2.0',
        state: 'paused',
        failure: null,
        refusal: null,
      },
    ]

    await started()

    expect(models.library.map(({ path }) => path)).toEqual(['/home/user/a.gguf'])
    expect(models.downloads.map(({ state }) => state)).toEqual(['paused'])
  })

  it('imports a file chosen in the dialog without loading it', async () => {
    await started()

    await models.importFile()

    expect(backend.imports).toEqual([backend.dialogAnswer])
    expect(backend.loads).toEqual([])
    expect(models.library.map(({ path }) => path)).toEqual([backend.dialogAnswer])
  })

  it('imports nothing when the dialog is cancelled', async () => {
    await started()
    backend.dialogAnswer = null

    await models.importFile()

    expect(backend.imports).toEqual([])
  })

  it('imports a safetensors folder chosen in the folder dialog without loading it', async () => {
    await started()

    await models.importFolder()

    expect(backend.imports).toEqual([backend.folderAnswer])
    expect(backend.loads).toEqual([])
    expect(models.library.map(({ format }) => format)).toEqual(['safetensors'])
  })

  it('imports no folder when the folder dialog is cancelled', async () => {
    await started()
    backend.folderAnswer = null

    await models.importFolder()

    expect(backend.imports).toEqual([])
  })

  it('reports a refused import', async () => {
    await started()
    backend.importFailure = { code: 'unsupported_format' }

    await models.importFile()

    expect(models.error).toBe('unsupported_format')
    expect(models.library).toEqual([])
  })

  it('removes a model and reads the library again', async () => {
    backend.library = [importedModel('/home/user/a.gguf'), importedModel('/home/user/b.gguf')]
    await started()

    await models.remove(models.library[0])

    expect(backend.removals).toEqual(['/home/user/a.gguf'])
    expect(models.library.map(({ path }) => path)).toEqual(['/home/user/b.gguf'])
  })

  it('reports a refused removal and keeps the model listed', async () => {
    backend.library = [importedModel('/home/user/a.gguf')]
    backend.removeFailure = 'model_loaded'
    await started()

    await models.remove(models.library[0])

    expect(models.error).toBe('model_loaded')
    expect(models.library).toHaveLength(1)
  })

  it('reads the library again when a download adds a model to it', async () => {
    await started()
    await download()

    backend.completeDownload()
    await flush()

    expect(models.library.map(({ name }) => name)).toEqual([SMALL.name])
    expect(models.downloads).toEqual([])
  })
})

describe('downloads', () => {
  it('asks for the file the catalogue gave, with the licence the user accepted', async () => {
    await started()

    await download()

    expect(backend.downloadRequests).toEqual([
      {
        repository: QWEN.repository,
        format: 'gguf',
        files: SMALL.files,
        licence: 'apache-2.0',
      },
    ])
  })

  it('asks for every file of a safetensors model, as one download', async () => {
    const repository = safetensorsRepository('Qwen/Qwen2.5-0.5B-Instruct')
    const choice = safetensorsChoice(1_000_000_000)
    await started()

    await models.download(repository, choice)

    expect(backend.downloadRequests).toEqual([
      {
        repository: repository.repository,
        format: 'safetensors',
        files: choice.files,
        licence: 'apache-2.0',
      },
    ])
    expect(models.downloads.map(({ fileCount }) => fileCount)).toEqual([4])
  })

  it('follow the worker: one runs, the others wait their turn', async () => {
    await started()

    await download(SMALL)
    await download(LARGE)

    expect(models.downloads.map(({ state }) => state)).toEqual(['downloading', 'queued'])
  })

  it('show each progress the worker reports', async () => {
    await started()
    await download()

    backend.progressDownload(100_000_000)

    expect(models.downloads[0].downloadedBytes).toBe(100_000_000)
  })

  it('give the speed over the last reports, and the time left at that speed', async () => {
    await started()
    await download()

    backend.progressDownload(0)
    expect(models.speedOf(models.downloads[0])).toBeNull()
    now = 2_000
    backend.progressDownload(20_000_000)

    expect(models.speedOf(models.downloads[0])).toBe(10_000_000)
    expect(models.remainingOf(models.downloads[0])).toBe(38)
  })

  it('measure the speed again after a pause', async () => {
    await started()
    await download()
    backend.progressDownload(0)
    now = 1_000
    backend.progressDownload(10_000_000)

    await models.pause(models.downloads[0])
    expect(models.speedOf(models.downloads[0])).toBeNull()
    now = 60_000
    await models.resume(models.downloads[0])
    backend.progressDownload(10_000_000)

    expect(models.speedOf(models.downloads[0])).toBeNull()
  })

  it('pause, resume and cancel the download named', async () => {
    await started()
    await download()
    const key = `${QWEN.repository}/${SMALL.name}`

    await models.pause(models.downloads[0])
    expect(models.downloads[0].state).toBe('paused')
    await models.resume(models.downloads[0])
    expect(models.downloads[0].state).toBe('downloading')
    await models.cancel(models.downloads[0])

    expect(backend.pauses).toEqual([key])
    expect(backend.resumes).toEqual([key])
    expect(backend.cancels).toEqual([key])
    expect(models.downloads).toEqual([])
  })

  it('stop listening once disposed', async () => {
    await started()

    models.dispose()
    await download()

    expect(models.downloads).toEqual([])
  })
})

describe('the state of a file of the catalogue', () => {
  it('is in the library once downloaded from that repository', async () => {
    backend.library = [downloadedModel(QWEN.repository, SMALL.name)]
    await started()

    expect(models.statusOf(QWEN.repository, SMALL)).toEqual({ kind: 'in_library' })
    expect(models.statusOf(QWEN.repository, LARGE)).toEqual({ kind: 'available' })
    expect(models.statusOf('Other/Repo', SMALL)).toEqual({ kind: 'available' })
  })

  it('is not in the library when its downloaded file is missing', async () => {
    backend.library = [{ ...downloadedModel(QWEN.repository, SMALL.name), missing: true }]
    await started()

    expect(models.statusOf(QWEN.repository, SMALL)).toEqual({ kind: 'available' })
  })

  it('follows its download while there is one', async () => {
    await started()
    await download()

    expect(models.statusOf(QWEN.repository, SMALL)).toEqual({
      kind: 'download',
      download: models.downloads[0],
    })
  })

  it('offers to resume what an earlier download left, until it is cancelled', async () => {
    await started()
    const partial = { ...SMALL, partialBytes: 100_000_000 }

    expect(models.statusOf(QWEN.repository, partial)).toEqual({ kind: 'partial', fraction: 0.25 })

    await models.download(QWEN, partial)
    await models.cancel(models.downloads[0])

    expect(models.statusOf(QWEN.repository, partial)).toEqual({ kind: 'available' })
  })
})

describe('the download indicator', () => {
  it('shows nothing without a download in progress', async () => {
    await started()

    expect(models.indicator).toBeNull()
  })

  it('shows how far the running download has gone', async () => {
    await started()
    await download()

    backend.progressDownload(100_000_000)

    expect(models.indicator).toEqual({ kind: 'progress', fraction: 0.25 })
  })

  it('says when a download failed and none runs', async () => {
    await started()
    await download()

    backend.failDownload({ code: 'offline' })

    expect(models.indicator).toEqual({ kind: 'failed' })
  })
})

describe('the verdict on a file', () => {
  const UNREAD = fileChoice('model-pq2_0.gguf', 500_000_000, {
    quality: 'coarse',
    verdict: NOT_JUDGED,
    worthChecking: true,
  })
  const REFUSED = unusable('unsupported_quantization', { name: '142' })

  it('is the one of the listing, asked nowhere else, when it tells', async () => {
    await started()

    await models.check(QWEN, SMALL)

    expect(backend.checks).toEqual([])
    expect(models.verdictOf(QWEN.repository, SMALL)).toEqual(USABLE)
  })

  it('is the one of the check, asked once, when the listing did not tell', async () => {
    await started()

    const checked = models.check(QWEN, UNREAD)
    expect(models.isChecking(QWEN.repository, UNREAD)).toBe(true)
    backend.finishCheck(REFUSED)
    await checked
    await models.check(QWEN, UNREAD)

    expect(models.isChecking(QWEN.repository, UNREAD)).toBe(false)
    expect(models.verdictOf(QWEN.repository, UNREAD)).toEqual(REFUSED)
    expect(backend.checks).toHaveLength(1)
  })

  it('comes with the quality of the check, which outdoes the name', async () => {
    await started()
    expect(models.qualityOf(QWEN.repository, UNREAD)).toBe('coarse')

    const checked = models.check(QWEN, UNREAD)
    backend.finishCheck(USABLE, 'balanced')
    await checked

    expect(models.verdictOf(QWEN.repository, UNREAD)).toEqual(USABLE)
    expect(models.qualityOf(QWEN.repository, UNREAD)).toBe('balanced')
  })

  it('stays the one of the listing, asked once, when the header tells nothing', async () => {
    await started()

    const checked = models.check(QWEN, UNREAD)
    backend.finishCheckWithNothing()
    await checked
    await models.check(QWEN, UNREAD)

    expect(models.verdictOf(QWEN.repository, UNREAD)).toEqual(NOT_JUDGED)
    expect(models.qualityOf(QWEN.repository, UNREAD)).toBe('coarse')
    expect(backend.checks).toHaveLength(1)
  })

  it('is asked again after a check that failed, without an error to show', async () => {
    await started()

    const checked = models.check(QWEN, UNREAD)
    backend.failCheck('timed_out')
    await checked

    expect(models.isChecking(QWEN.repository, UNREAD)).toBe(false)
    expect(models.verdictOf(QWEN.repository, UNREAD)).toEqual(NOT_JUDGED)
    expect(models.failure).toBeNull()
    void models.check(QWEN, UNREAD)
    expect(backend.checks).toHaveLength(2)
  })

  it('is the reason a download was stopped for, kept once the download is removed', async () => {
    await started()
    await download(SMALL)

    backend.refuseDownload('unsupported_quantization', { name: '142' })
    expect(models.indicator).toEqual({ kind: 'failed' })
    await models.cancel(models.downloads[0])

    expect(models.downloads).toEqual([])
    expect(models.verdictOf(QWEN.repository, SMALL)).toEqual(REFUSED)
  })
})
