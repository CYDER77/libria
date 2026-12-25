// The models screen, as the user goes through it: the library, the
// catalogue, the licence to accept and the downloads, against a fake
// worker and a fake Hugging Face.

import { cleanup, render, screen, waitFor, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'

import App from './App.svelte'
import type { FileChoice, RemoteModelView, RepositoryFiles } from './lib/api'
import { i18n } from './lib/i18n'
import { en } from './lib/i18n/en'
import { formatCount } from './lib/models/format'
import { reasonText } from './lib/models/verdict'
import {
  downloadedModel,
  FakeBackend,
  fileChoice,
  ggufOffer,
  importedModel,
  NOT_JUDGED,
  reason,
  remoteModel,
  safetensorsChoice,
  safetensorsOffer,
  safetensorsRepository,
  setAsideFile,
  unusable,
  USABLE,
} from './lib/testing/fake-backend'

const QWEN = remoteModel('Qwen/Qwen2.5-0.5B-Instruct-GGUF', {
  downloads: 1_234_567,
  offers: [ggufOffer('qwen2')],
})
/** A GGUF model of an architecture LibrIA does not know. */
const INKLING = remoteModel('unsloth/Inkling-2-Mini-GGUF', {
  offers: [
    ggufOffer('inkling2_loop', unusable('unsupported_architecture', { name: 'inkling2_loop' })),
  ],
})
/** A GGUF model Hugging Face says too little of. */
const UNREAD = remoteModel('someone/Unread-GGUF', { offers: [ggufOffer(null, NOT_JUDGED)] })
const GATED = remoteModel('meta-llama/Llama-3.2-1B-Instruct-GGUF', {
  gated: true,
  licence: 'llama3.2',
  offers: [ggufOffer('llama', unusable('token_missing'))],
})
const UNLICENSED = remoteModel('someone/Unlicensed-GGUF', { licence: null })
const SMALL = fileChoice('qwen2.5-0.5b-instruct-q4_k_m.gguf', 400_000_000, {
  quantization: 'Q4_K_M',
  quality: 'balanced',
  memoryFit: 'fits',
})
const MEDIUM = fileChoice('qwen2.5-0.5b-instruct-q8_0.gguf', 700_000_000, {
  quantization: 'Q8_0',
  quality: 'fine',
  memoryFit: 'tight',
})
const LARGE = fileChoice('qwen2.5-0.5b-instruct-f16.gguf', 1_300_000_000, {
  quantization: 'F16',
  quality: 'unquantized',
  memoryFit: 'too_large',
  memoryNeeded: 1_600_000_000,
})
/** A file Hugging Face says too little of to tell whether LibrIA runs it. */
const UNREAD_FILE = fileChoice('model-pq2_0.gguf', 500_000_000, {
  quantization: 'PQ2_0',
  quality: 'coarse',
  verdict: NOT_JUDGED,
  worthChecking: true,
})
/** A file said to keep 2 bits per weight, by its name. */
const COARSE = fileChoice('Qwen3.8-27B-UD-Q2_K_XL.gguf', 300_000_000, {
  quantization: 'Q2_K_XL',
  quality: 'coarse',
  verdict: { kind: 'usable', warnings: ['coarse_quantization'] },
  worthChecking: true,
})
/** A file larger than all the memory of the computer. */
const HUGE = fileChoice('qwen2.5-0.5b-instruct-bf16.gguf', 40_000_000_000, {
  memoryFit: 'too_large',
  verdict: unusable('not_enough_memory', {
    neededBytes: 40_000_000_000,
    availableBytes: 16_000_000_000,
  }),
})
/** A safetensors model LibrIA runs, and one whose architecture it cannot run. */
const QWEN_SAFETENSORS = safetensorsRepository('Qwen/Qwen2.5-1.5B-Instruct')
const MAMBA = safetensorsRepository('state-spaces/mamba-130m-hf', {
  offers: [safetensorsOffer('mamba', unusable('unsupported_architecture', { name: 'mamba' }))],
})
/** The name a safetensors model is shown by: its repository's. */
const QWEN_SAFETENSORS_NAME = 'Qwen2.5-1.5B-Instruct'
const WEIGHTS = safetensorsChoice(990_000_000)
/** Unquantized weights needing 12 GB, with 8 GB free. */
const HEAVY = safetensorsChoice(10_000_000_000, {
  memoryFit: 'too_large',
  memoryNeeded: 12_000_000_000,
})

let backend: FakeBackend

beforeEach(() => {
  i18n.locale = 'en'
  backend = new FakeBackend()
  backend.catalogue = [QWEN, GATED, UNLICENSED]
  for (const model of [QWEN, GATED, UNLICENSED]) {
    backend.repositoryFiles.set(model.repository, {
      availableMemory: 1_000_000_000,
      files: [SMALL, MEDIUM, LARGE],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
  }
})

function renderApp() {
  return render(App, { props: { backend } })
}

/** The text with its no-break spaces, which units sit behind, made plain. */
const plain = (text: string | null) => (text ?? '').replace(/\s/g, ' ')

function button(name: string): HTMLElement {
  return screen.getByRole('button', { name })
}

/** A matcher for an accessible name that contains `text`. */
const containing = (text: string) => (name: string) => name.includes(text)

/** The result of a search for `repository`, once shown. */
function result(repository: string): Promise<HTMLElement> {
  return screen.findByRole('button', { name: containing(repository) })
}

function tab(name: string): HTMLElement {
  return screen.getByRole('tab', { name })
}

/** Opens the models screen with the top bar's button, on the tab named. */
async function openModels(tabName: string = en.models.discover): Promise<void> {
  await userEvent.click(button(en.models.open))
  await userEvent.click(tab(tabName))
}

/** Opens a repository found in Discover. */
async function openRepository(repository = QWEN.repository): Promise<void> {
  await openModels()
  await userEvent.click(await result(repository))
  await screen.findByText(SMALL.name)
}

/** The row of `file` in the repository opened. */
function fileRow(file: string): HTMLElement {
  const row = screen.getByText(file).closest('li')
  if (row === null) {
    throw new Error(`no row for ${file}`)
  }
  return row
}

/** Makes `files` and `setAside` what QWEN's repository holds, with 1 GB of free memory. */
function listing({
  files,
  suggestion = { kind: 'not_known' },
  setAside = [],
}: Pick<RepositoryFiles, 'files'> & Partial<RepositoryFiles>): void {
  backend.repositoryFiles.set(QWEN.repository, {
    availableMemory: 1_000_000_000,
    files,
    suggestion,
    setAside,
  })
}

/** The group of the files LibrIA cannot use, in the repository opened. */
function unusableGroup(): HTMLElement {
  const group = document.querySelector<HTMLElement>('details.unusable')
  if (group === null) {
    throw new Error('no group of unusable files')
  }
  return group
}

/** Asks to download `file`, accepts the licence and confirms. */
async function download(file = SMALL.name): Promise<void> {
  await userEvent.click(button(en.models.downloadNamed(file)))
  const dialog = screen.getByRole('alertdialog')
  await userEvent.click(within(dialog).getByRole('checkbox'))
  await userEvent.click(within(dialog).getByRole('button', { name: en.models.download }))
}

describe('opening the models screen', () => {
  it('opens My models even when the library is empty, so that nothing goes online unasked', async () => {
    renderApp()

    await userEvent.click(button(en.model.choose))

    expect(tab(en.models.mine).getAttribute('aria-selected')).toBe('true')
    expect(await screen.findByText(en.models.noModels)).toBeDefined()
    expect(backend.searches).toEqual([])
  })

  it('searches Hugging Face only once Discover is opened', async () => {
    renderApp()
    await userEvent.click(button(en.model.choose))

    await userEvent.click(tab(en.models.discover))

    expect(await result(QWEN.repository)).toBeDefined()
    expect(backend.searches).toEqual([{ text: '', format: null, after: null }])
  })

  it('opens My models from the empty state when the library has models', async () => {
    backend.library = [importedModel('/home/user/a.gguf')]
    renderApp()

    await userEvent.click(button(en.model.choose))

    expect(tab(en.models.mine).getAttribute('aria-selected')).toBe('true')
    expect(await screen.findByText('a.gguf')).toBeDefined()
  })

  it('opens from the top bar, in place of the conversations, and goes back', async () => {
    renderApp()

    await userEvent.click(button(en.models.open))

    expect(screen.getByRole('heading', { name: en.models.title })).toBeDefined()
    expect(screen.queryByRole('textbox', { name: en.chat.message })).toBeNull()

    await userEvent.click(button(en.models.back))

    expect(screen.queryByRole('heading', { name: en.models.title })).toBeNull()
    expect(screen.getByRole('textbox', { name: en.chat.message })).toBeDefined()
  })

  it('goes back to the conversations on Escape', async () => {
    renderApp()
    await userEvent.click(button(en.models.open))

    await userEvent.keyboard('{Escape}')

    expect(screen.queryByRole('heading', { name: en.models.title })).toBeNull()
  })
})

describe('Discover', () => {
  it('shows the most downloaded repositories with their author, downloads and licence', async () => {
    renderApp()
    await openModels()

    const qwen = await result(QWEN.repository)

    expect(screen.getByRole('heading', { name: en.models.popular })).toBeDefined()
    expect(plain(qwen.textContent)).toContain(en.models.by('Qwen'))
    expect(plain(qwen.textContent)).toContain(en.models.downloads('1.2M'))
    expect(plain(qwen.textContent)).toContain('apache-2.0')
  })

  it('says when a repository declares no licence', async () => {
    renderApp()
    await openModels()

    const unlicensed = await result(UNLICENSED.repository)

    expect(unlicensed.textContent).toContain(en.models.noLicence)
  })

  it('searches what the user types once they stop, not at each key', async () => {
    renderApp()
    await openModels()
    await result(QWEN.repository)

    await userEvent.type(screen.getByRole('searchbox', { name: en.models.search }), 'llama')

    await waitFor(() => expect(backend.searches).toHaveLength(2))
    expect(backend.searches[1]).toEqual({ text: 'llama', format: null, after: null })
    expect(await screen.findByRole('heading', { name: en.models.results('llama') })).toBeDefined()
    expect(screen.queryByRole('button', { name: containing(QWEN.repository) })).toBeNull()
  })

  it('shows the formats each repository offers and their architecture', async () => {
    backend.catalogue = [QWEN, QWEN_SAFETENSORS]
    renderApp()
    await openModels()

    const gguf = await result(QWEN.repository)
    const safetensors = await result(QWEN_SAFETENSORS.repository)

    expect(gguf.textContent).toContain(en.models.formats.gguf)
    expect(gguf.textContent).toContain('qwen2')
    expect(safetensors.textContent).toContain(en.models.formats.safetensors)
  })

  it('greys the repositories LibrIA cannot use, with the reason, and still opens them', async () => {
    const cut = remoteModel('Qwen/Qwen4-235B-GGUF', {
      offers: [ggufOffer('qwen4', unusable('incomplete_model'))],
    })
    backend.catalogue = [QWEN, INKLING, GATED, MAMBA, cut]
    renderApp()
    await openModels()

    const usable = await result(QWEN.repository)
    expect(usable.classList.contains('unusable')).toBe(false)
    const reasons = [
      [INKLING, en.models.unsupportedArchitectureShort('inkling2_loop')],
      [GATED, en.models.reasons.token_missing],
      [MAMBA, en.models.unsupportedArchitectureShort('mamba')],
      [cut, en.models.reasons.incomplete_model],
    ] as const
    for (const [model, text] of reasons) {
      const row = await result(model.repository)
      expect(row.classList.contains('unusable')).toBe(true)
      expect(row.textContent).toContain(text)
    }

    await userEvent.click(await result(GATED.repository))

    expect(await screen.findByRole('heading', { name: GATED.repository })).toBeDefined()
  })

  it('marks a repository not judged, not greyed, and says nothing of a usable one', async () => {
    backend.catalogue = [QWEN, UNREAD]
    renderApp()
    await openModels()

    const unread = await result(UNREAD.repository)
    const usable = await result(QWEN.repository)

    expect(unread.textContent).toContain(en.models.notJudged)
    expect(unread.classList.contains('unusable')).toBe(false)
    expect(usable.textContent).not.toContain(en.models.notJudged)
  })

  it('tells the unusable format of a repository whose other format is usable', async () => {
    backend.catalogue = [
      remoteModel('Qwen/Both', {
        offers: [
          ggufOffer('qwen2'),
          safetensorsOffer('qwen3', unusable('unsupported_architecture', { name: 'qwen3' })),
        ],
      }),
    ]
    renderApp()
    await openModels()

    const both = await result('Qwen/Both')

    expect(both.classList.contains('unusable')).toBe(false)
    expect(both.textContent).toContain(en.models.unsupportedArchitectureShort('qwen3'))
  })

  it('searches the format chosen, then every format again', async () => {
    backend.catalogue = [QWEN, QWEN_SAFETENSORS]
    renderApp()
    await openModels()
    await result(QWEN.repository)

    await userEvent.click(screen.getByRole('radio', { name: en.models.formats.safetensors }))

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: containing(QWEN.repository) })).toBeNull(),
    )
    expect(backend.searches.at(-1)).toEqual({ text: '', format: 'safetensors', after: null })
    expect(await result(QWEN_SAFETENSORS.repository)).toBeDefined()

    await userEvent.click(screen.getByRole('radio', { name: en.models.allFormats }))

    expect(await result(QWEN.repository)).toBeDefined()
    expect(backend.searches.at(-1)).toEqual({ text: '', format: null, after: null })
  })

  it('says when no model matches', async () => {
    renderApp()
    await openModels()

    await userEvent.type(screen.getByRole('searchbox', { name: en.models.search }), 'zzz')

    expect(await screen.findByText(en.models.noResults('zzz'))).toBeDefined()
  })

  it('adds more results on demand', async () => {
    backend.pageSize = 2
    renderApp()
    await openModels()

    await userEvent.click(await screen.findByRole('button', { name: en.models.moreResults }))

    expect(await result(UNLICENSED.repository)).toBeDefined()
    expect(screen.queryByRole('button', { name: en.models.moreResults })).toBeNull()
  })

  it('says when Hugging Face cannot be reached, and tries again on demand', async () => {
    backend.searchFailure = 'offline'
    renderApp()
    await openModels()

    expect(await screen.findByText(en.errors.offline)).toBeDefined()

    backend.searchFailure = null
    await userEvent.click(button(en.models.tryAgain))

    expect(await result(QWEN.repository)).toBeDefined()
  })
})

describe('a repository', () => {
  it('lists its files with their quantization, size and memory hint', async () => {
    renderApp()
    await openRepository()

    expect(screen.getByText((text) => plain(text) === en.models.memoryHint('1 GB'))).toBeDefined()
    const small = fileRow(SMALL.name)
    expect(small.textContent).toContain('Q4_K_M')
    expect(plain(small.textContent)).toContain('400 MB')
    expect(within(small).getByText(en.models.fit.fits).getAttribute('title')).toBe(
      en.models.fitHint.fits,
    )
    expect(fileRow(MEDIUM.name).textContent).toContain(en.models.fit.tight)
    expect(fileRow(LARGE.name).textContent).toContain(en.models.fit.too_large)
  })

  it('gives no hint when the system did not say its memory', async () => {
    backend.repositoryFiles.set(QWEN.repository, {
      availableMemory: null,
      files: [{ ...SMALL, memoryFit: null }],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openRepository()

    expect(screen.getByText(en.models.memoryUnknown)).toBeDefined()
    expect(screen.queryByText(en.models.fit.fits)).toBeNull()
  })

  it('opens its page on Hugging Face', async () => {
    renderApp()
    await openRepository()

    await userEvent.click(button(en.models.viewOnHub))

    expect(backend.opened).toEqual([QWEN.pageUrl])
  })

  it('says why its files could not be listed', async () => {
    backend.filesFailure = 'timed_out'
    renderApp()
    await openModels()

    await userEvent.click(await result(QWEN.repository))

    expect(await screen.findByText(en.errors.timed_out)).toBeDefined()
  })

  it('goes back to the results', async () => {
    renderApp()
    await openRepository()

    await userEvent.click(button(en.models.backToResults))

    expect(screen.getByRole('button', { name: containing(GATED.repository) })).toBeDefined()
  })

  it('lists a safetensors model as one choice, named after its repository, with its files', async () => {
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [WEIGHTS],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN_SAFETENSORS.repository))

    await screen.findByText(QWEN_SAFETENSORS_NAME)
    const row = fileRow(QWEN_SAFETENSORS_NAME)
    expect(row.textContent).toContain(en.models.formats.safetensors)
    expect(row.textContent).toContain(en.models.quality.unquantized)
    expect(row.textContent).toContain(en.models.fileCount(4))
    expect(button(en.models.downloadNamed(QWEN_SAFETENSORS_NAME))).toBeDefined()
    expect(screen.getByText(en.models.safetensorsSlower)).toBeDefined()
  })

  it('lists a split model as one choice, with the size and the number of its parts', async () => {
    const part = (number: number) => `Q8_0/qwen-Q8_0-0000${number}-of-00003.gguf`
    const split = fileChoice(part(1), 3_000_000_000, {
      quantization: 'Q8_0',
      files: [
        ...fileChoice(part(1), 10_000_000).files,
        ...fileChoice(part(2), 1_600_000_000).files,
        ...fileChoice(part(3), 1_390_000_000).files,
      ],
    })
    listing({ files: [SMALL, split] })
    renderApp()
    await openRepository()

    const row = fileRow(split.name)
    expect(plain(row.textContent)).toContain('3 GB')
    expect(row.textContent).toContain(en.models.fileCount(3))
    expect(screen.queryByText(part(2))).toBeNull()

    await download(split.name)

    expect(backend.library.map(({ name }) => name)).toEqual([])
    expect(button(en.models.pauseNamed(split.name))).toBeDefined()
  })

  it('warns clearly when an unquantized model is too large for this machine', async () => {
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [HEAVY],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN_SAFETENSORS.repository))

    await screen.findByText(QWEN_SAFETENSORS_NAME)
    expect(plain(fileRow(QWEN_SAFETENSORS_NAME).textContent)).toContain(
      en.models.tooLargeUnquantized('12 GB', '8 GB'),
    )
  })

  it('warns of an unquantized GGUF file too large as well, not of a quantized one', async () => {
    const quantized = fileChoice('qwen2.5-0.5b-instruct-q8_0.gguf', 1_100_000_000, {
      quantization: 'Q8_0',
      memoryFit: 'too_large',
      memoryNeeded: 1_320_000_000,
    })
    backend.repositoryFiles.set(QWEN.repository, {
      availableMemory: 1_000_000_000,
      files: [SMALL, quantized, LARGE],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openRepository()

    expect(plain(fileRow(LARGE.name).textContent)).toContain(
      en.models.tooLargeUnquantized('1.6 GB', '1 GB'),
    )
    expect(plain(fileRow(quantized.name).textContent)).not.toContain(
      en.models.tooLargeUnquantized('1.3 GB', '1 GB'),
    )
    expect(fileRow(quantized.name).textContent).toContain(en.models.fit.too_large)
  })

  it('says in words what to know of a usable model, and marks one not judged', async () => {
    const reasoning = fileChoice('thinker-q2_k.gguf', 300_000_000, {
      verdict: { kind: 'usable', warnings: ['coarse_quantization', 'reasoning_model'] },
    })
    listing({ files: [reasoning, SMALL, UNREAD_FILE] })
    renderApp()
    await openRepository()

    const row = fileRow(reasoning.name)
    expect(row.textContent).toContain(en.models.warnings.coarse_quantization)
    expect(row.textContent).toContain(en.models.warnings.reasoning_model)
    expect(fileRow(SMALL.name).textContent).not.toContain(en.models.notJudged)
    expect(fileRow(UNREAD_FILE.name).textContent).toContain(en.models.notJudged)
    expect(button(en.models.downloadNamed(UNREAD_FILE.name))).toBeDefined()
  })

  it('says how much of its precision each file keeps', async () => {
    const unnamed = fileChoice('qwen.gguf', 500_000_000)
    listing({ files: [COARSE, SMALL, unnamed, MEDIUM, LARGE] })
    renderApp()
    await openRepository()

    const { quality } = en.models
    expect(fileRow(COARSE.name).textContent).toContain(quality.coarse)
    expect(fileRow(COARSE.name).textContent).toContain(en.models.warnings.coarse_quantization)
    expect(fileRow(SMALL.name).textContent).toContain(quality.balanced)
    expect(fileRow(MEDIUM.name).textContent).toContain(quality.fine)
    expect(fileRow(LARGE.name).textContent).toContain(quality.unquantized)
    for (const level of Object.values(quality)) {
      expect(fileRow(unnamed.name).textContent).not.toContain(level)
    }
  })

  it('marks the file suggested, and no other', async () => {
    listing({
      files: [COARSE, SMALL, MEDIUM],
      suggestion: { kind: 'model', name: SMALL.name },
    })
    renderApp()
    await openRepository()

    expect(fileRow(SMALL.name).textContent).toContain(en.models.suggested)
    expect(screen.getAllByText(en.models.suggested)).toHaveLength(1)
  })

  it('says that no file fits comfortably, with the memory the smallest wants', async () => {
    listing({
      files: [SMALL, MEDIUM],
      suggestion: { kind: 'none_fits', wantedMemory: 1_500_000_000 },
    })
    renderApp()
    await openRepository()

    expect(screen.queryByText(en.models.suggested)).toBeNull()
    expect(plain(document.body.textContent)).toContain(plain(en.models.noneFits('1.5 GB', '1 GB')))
    // They can still be downloaded.
    expect(button(en.models.downloadNamed(SMALL.name))).toBeDefined()
  })

  it('suggests nothing when nothing can be said', async () => {
    listing({ files: [SMALL], suggestion: { kind: 'not_known' } })
    renderApp()
    await openRepository()

    expect(screen.queryByText(en.models.suggested)).toBeNull()
    expect(plain(document.body.textContent)).not.toContain('comfortably')
  })

  it('groups the files LibrIA cannot use, each with its reason and no download', async () => {
    const projector = setAsideFile('mmproj-f16.gguf', 900_000_000, 'companion_file')
    const cut = setAsideFile('qwen-bf16-00001-of-00002.gguf', 60_000_000_000, 'incomplete_model')
    listing({ files: [SMALL, HUGE], setAside: [projector, cut] })
    renderApp()
    await openRepository()

    const group = unusableGroup()
    expect(group.textContent).toContain(en.models.unusableFiles(3))
    // Smallest first, whether set aside or judged unusable.
    const names = within(group)
      .getAllByRole('listitem')
      .map((row) => row.querySelector('.name')?.textContent)
    expect(names).toEqual([projector.name, HUGE.name, cut.name])
    expect(fileRow(projector.name).textContent).toContain(en.models.reasons.companion_file)
    expect(fileRow(cut.name).textContent).toContain(en.models.reasons.incomplete_model)
    expect(plain(fileRow(HUGE.name).textContent)).toContain(
      en.models.tooLargeForComputer('40 GB', '16 GB'),
    )
    expect(within(group).queryAllByRole('button')).toEqual([])
    expect(group.contains(screen.getByText(SMALL.name))).toBe(false)
  })

  it('folds the files LibrIA cannot use beyond five', async () => {
    const companions = (count: number) =>
      Array.from({ length: count }, (_, index) =>
        setAsideFile(`mmproj-${index}.gguf`, 1_000 + index, 'companion_file'),
      )
    listing({ files: [SMALL], setAside: companions(5) })
    renderApp()
    await openRepository()
    expect(unusableGroup().hasAttribute('open')).toBe(true)

    await userEvent.click(button(en.models.backToResults))
    listing({ files: [SMALL], setAside: companions(6) })
    await userEvent.click(await result(QWEN.repository))
    await screen.findByText(SMALL.name)

    expect(unusableGroup().hasAttribute('open')).toBe(false)
  })

  it('shows every file, with its reason, when LibrIA can use none of them', async () => {
    const quantizations = Array.from({ length: 13 }, (_, index) =>
      fileChoice(`Q${index}/qwen-Q${index}-00001-of-00003.gguf`, 70_000_000_000 + index, {
        memoryFit: 'too_large',
        verdict: HUGE.verdict,
      }),
    )
    listing({ files: quantizations })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN.repository))

    expect(await screen.findByText(en.models.noUsableFiles)).toBeDefined()
    expect(unusableGroup().hasAttribute('open')).toBe(true)
    expect(within(unusableGroup()).getAllByRole('listitem')).toHaveLength(13)
  })

  it('says when LibrIA can use none of its files', async () => {
    listing({ files: [HUGE] })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN.repository))

    expect(await screen.findByText(en.models.noUsableFiles)).toBeDefined()
    expect(unusableGroup().textContent).toContain(en.models.unusableFiles(1))
  })

  it('shows no group when LibrIA can use every file', async () => {
    renderApp()
    await openRepository()

    expect(document.querySelector('details')).toBeNull()
  })

  it('offers to resume what an earlier download left', async () => {
    backend.repositoryFiles.set(QWEN.repository, {
      availableMemory: 1_000_000_000,
      files: [{ ...SMALL, partialBytes: 140_000_000 }],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openRepository()

    expect(plain(fileRow(SMALL.name).textContent)).toContain(en.models.resumeAt('35%'))
  })
})

describe('a safetensors model', () => {
  /** The GGUF version of a model, published by its author, and another's. */
  const OFFICIAL = remoteModel('Qwen/Qwen2.5-1.5B-Instruct-GGUF', { downloads: 90_000 })
  const OTHER = remoteModel('bartowski/Qwen2.5-1.5B-Instruct-GGUF', { downloads: 40_000 })
  const GPTQ = unusable('unsupported_quantization', { name: 'gptq' })
  /** The same model, compressed in a way LibrIA cannot read. */
  const COMPRESSED = safetensorsRepository('Qwen/Qwen2.5-1.5B-Instruct-GPTQ-Int4', {
    offers: [safetensorsOffer('qwen2', GPTQ)],
  })

  /** Opens `model`, holding `file`, whose GGUF versions are `versions`. */
  async function openSafetensors(
    model: RemoteModelView,
    file: FileChoice,
    versions: RemoteModelView[] = [OFFICIAL, OTHER],
  ): Promise<void> {
    backend.catalogue = [model]
    backend.repositoryFiles.set(model.repository, {
      availableMemory: 8_000_000_000,
      files: [file],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    backend.versions.set(model.repository, versions)
    renderApp()
    await openModels()
    await userEvent.click(await result(model.repository))
  }

  /** The heading over the GGUF versions, or the summary they are folded under. */
  const heading = () => screen.queryByRole('heading', { name: en.models.ggufVersions })
  const folded = () => screen.queryByText(en.models.ggufVersions, { selector: 'summary' })

  it('LibrIA cannot use is refused before any download, with its GGUF versions in its place', async () => {
    await openSafetensors(COMPRESSED, safetensorsChoice(990_000_000, { verdict: GPTQ }))

    expect(await screen.findByText(en.models.noUsableFiles)).toBeDefined()
    expect(unusableGroup().textContent).toContain(en.models.unsupportedQuantizationShort('gptq'))
    expect(screen.queryByRole('button', { name: containing(en.models.download) })).toBeNull()
    expect(heading()).not.toBeNull()
    expect((await result(OFFICIAL.repository)).textContent).toContain(
      en.models.downloads(formatCount(OFFICIAL.downloads, 'en')),
    )
    expect(await result(OTHER.repository)).toBeDefined()
  })

  it('leads to the files of the GGUF version chosen', async () => {
    backend.repositoryFiles.set(OFFICIAL.repository, {
      availableMemory: 8_000_000_000,
      files: [SMALL],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    await openSafetensors(COMPRESSED, safetensorsChoice(990_000_000, { verdict: GPTQ }))

    await userEvent.click(await result(OFFICIAL.repository))
    await screen.findByText(SMALL.name)
    await download()

    expect(backend.downloadRequests.map(({ repository }) => repository)).toEqual([
      OFFICIAL.repository,
    ])
  })

  it('LibrIA can use has its GGUF versions as an option, folded', async () => {
    await openSafetensors(QWEN_SAFETENSORS, WEIGHTS)

    await screen.findByText(QWEN_SAFETENSORS_NAME)
    await waitFor(() => expect(folded()).not.toBeNull())
    expect(folded()?.closest('details')?.hasAttribute('open')).toBe(false)
    expect(heading()).toBeNull()
  })

  it('too large for the free memory shows its GGUF versions at once', async () => {
    await openSafetensors(QWEN_SAFETENSORS, HEAVY)

    expect(await result(OFFICIAL.repository)).toBeDefined()
    expect(heading()).not.toBeNull()
  })

  it('with restricted access shows its GGUF versions beside the way to get access', async () => {
    backend.filesFailure = 'token_missing'
    const gated = safetensorsRepository('meta-llama/Llama-3.2-1B-Instruct', {
      gated: true,
      offers: [safetensorsOffer('qwen2', unusable('token_missing'))],
    })
    await openSafetensors(gated, WEIGHTS)

    expect(await screen.findByText(en.errors.token_missing)).toBeDefined()
    expect(button(en.models.openSettings)).toBeDefined()
    expect(await result(OFFICIAL.repository)).toBeDefined()
  })

  it('without a GGUF version says so only when LibrIA cannot use it', async () => {
    await openSafetensors(COMPRESSED, safetensorsChoice(990_000_000, { verdict: GPTQ }), [])
    expect(await screen.findByText(en.models.noGgufVersion)).toBeDefined()
    cleanup()

    await openSafetensors(QWEN_SAFETENSORS, WEIGHTS, [])
    await screen.findByText(QWEN_SAFETENSORS_NAME)
    expect(screen.queryByText(en.models.noGgufVersion)).toBeNull()
    expect(folded()).toBeNull()
  })

  it('says why its GGUF versions could not be looked for, and tries again on demand', async () => {
    backend.versionsFailure = 'timed_out'
    await openSafetensors(COMPRESSED, safetensorsChoice(990_000_000, { verdict: GPTQ }))
    expect(await screen.findByText(en.errors.timed_out)).toBeDefined()

    backend.versionsFailure = null
    await userEvent.click(button(en.models.tryAgain))

    expect(await result(OFFICIAL.repository)).toBeDefined()
  })
})

describe('the licence', () => {
  it('must be accepted before any download', async () => {
    renderApp()
    await openRepository()

    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    const dialog = screen.getByRole('alertdialog', { name: en.models.licenceQuestion(SMALL.name) })
    expect(dialog.textContent).toContain(en.models.licenceIs('apache-2.0'))
    expect(dialog.textContent).toContain(en.models.notCovered)
    const confirm = within(dialog).getByRole('button', { name: en.models.download })
    expect(confirm.hasAttribute('disabled')).toBe(true)
    await userEvent.click(confirm)
    expect(backend.downloadRequests).toEqual([])

    await userEvent.click(
      within(dialog).getByRole('checkbox', { name: en.models.accept('apache-2.0') }),
    )
    await userEvent.click(confirm)

    expect(backend.downloadRequests.map(({ files }) => files[0].name)).toEqual([SMALL.name])
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('repeats the warnings of the model', async () => {
    const thinker = safetensorsChoice(10_000_000_000, {
      memoryFit: 'too_large',
      memoryNeeded: 12_000_000_000,
      verdict: { kind: 'usable', warnings: ['reasoning_model', 'tight_memory'] },
    })
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [thinker],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN_SAFETENSORS.repository))

    await userEvent.click(
      await screen.findByRole('button', { name: en.models.downloadNamed(QWEN_SAFETENSORS_NAME) }),
    )

    const dialog = screen.getByRole('alertdialog')
    expect(plain(dialog.textContent)).toContain(en.models.tooLargeUnquantized('12 GB', '8 GB'))
    expect(dialog.textContent).toContain(en.models.warnings.reasoning_model)
    // The listing told enough: nothing more is read on Hugging Face.
    expect(backend.checks).toEqual([])
  })

  /** Opens QWEN's repository and asks to download the file it does not say enough of. */
  async function askForUnreadFile(): Promise<HTMLElement> {
    listing({ files: [SMALL, UNREAD_FILE] })
    renderApp()
    await openRepository()
    await userEvent.click(button(en.models.downloadNamed(UNREAD_FILE.name)))
    return screen.getByRole('alertdialog')
  }

  it('waits for the check of a file not judged, then is asked as usual', async () => {
    const dialog = await askForUnreadFile()

    expect(within(dialog).getByRole('status').textContent).toContain(en.models.checkingFile)
    expect(backend.checks).toEqual([
      {
        repository: QWEN.repository,
        format: 'gguf',
        files: UNREAD_FILE.files,
        licence: 'apache-2.0',
      },
    ])
    await userEvent.click(within(dialog).getByRole('checkbox'))
    const confirm = within(dialog).getByRole('button', { name: en.models.download })
    expect(confirm.hasAttribute('disabled')).toBe(true)

    backend.finishCheck({ kind: 'usable', warnings: ['reasoning_model'] }, 'balanced')

    await waitFor(() => expect(confirm.hasAttribute('disabled')).toBe(false))
    expect(within(dialog).queryByRole('status')).toBeNull()
    expect(dialog.textContent).toContain(en.models.warnings.reasoning_model)
    await userEvent.click(confirm)
    expect(backend.downloadRequests.map(({ files }) => files[0].name)).toEqual([UNREAD_FILE.name])
  })

  it('corrects the name of a file finer than it says, once its header is read', async () => {
    listing({ files: [COARSE, SMALL] })
    renderApp()
    await openRepository()

    await userEvent.click(button(en.models.downloadNamed(COARSE.name)))
    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain(en.models.quality.coarse)
    expect(within(dialog).getByRole('status').textContent).toContain(en.models.checkingFile)

    backend.finishCheck(USABLE, 'balanced')

    await waitFor(() => expect(dialog.textContent).toContain(en.models.quality.balanced))
    expect(dialog.textContent).not.toContain(en.models.warnings.coarse_quantization)
    await userEvent.click(within(dialog).getByRole('button', { name: en.models.cancel }))
    // The list remembers it.
    expect(fileRow(COARSE.name).textContent).toContain(en.models.quality.balanced)
    expect(fileRow(COARSE.name).textContent).not.toContain(en.models.quality.coarse)
    expect(fileRow(COARSE.name).textContent).not.toContain(en.models.warnings.coarse_quantization)
  })

  it('keeps what the name says when the header tells nothing', async () => {
    listing({ files: [COARSE, SMALL] })
    renderApp()
    await openRepository()
    await userEvent.click(button(en.models.downloadNamed(COARSE.name)))
    const dialog = screen.getByRole('alertdialog')

    backend.finishCheckWithNothing()

    await waitFor(() => expect(within(dialog).queryByRole('status')).toBeNull())
    expect(dialog.textContent).toContain(en.models.quality.coarse)
    expect(dialog.textContent).toContain(en.models.warnings.coarse_quantization)
  })

  it('gives way to the reason when the check shows a file LibrIA cannot use', async () => {
    const dialog = await askForUnreadFile()

    backend.finishCheck(unusable('unsupported_quantization', { name: '142' }))

    expect(
      await screen.findByRole('alertdialog', { name: en.models.cannotUse(UNREAD_FILE.name) }),
    ).toBeDefined()
    expect(dialog.textContent).toContain(en.models.unsupportedQuantizationShort('142'))
    expect(within(dialog).queryByRole('checkbox')).toBeNull()
    expect(within(dialog).getAllByRole('button').map((each) => each.textContent?.trim())).toEqual([
      en.common.dismiss,
    ])

    await userEvent.click(button(en.common.dismiss))

    // The list remembers it.
    expect(unusableGroup().contains(screen.getByText(UNREAD_FILE.name))).toBe(true)
    expect(screen.queryByRole('button', { name: en.models.downloadNamed(UNREAD_FILE.name) })).toBeNull()
    expect(backend.downloadRequests).toEqual([])
  })

  it.each([
    ['the header does not tell either', () => backend.finishCheck(NOT_JUDGED)],
    ['the header is too long to read', () => backend.finishCheckWithNothing()],
    ['Hugging Face cannot be reached', () => backend.failCheck('offline')],
  ])('says the download will check the file when %s', async (_, end) => {
    const dialog = await askForUnreadFile()

    end()

    await waitFor(() =>
      expect(dialog.textContent).toContain(en.models.notJudgedExplanation.gguf),
    )
    await userEvent.click(within(dialog).getByRole('checkbox'))
    await userEvent.click(within(dialog).getByRole('button', { name: en.models.download }))
    expect(backend.downloadRequests).toHaveLength(1)
  })

  it('downloads every file of a safetensors model once accepted', async () => {
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [WEIGHTS],
      suggestion: { kind: 'not_known' },
      setAside: [],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN_SAFETENSORS.repository))
    await screen.findByText(QWEN_SAFETENSORS_NAME)

    await download(QWEN_SAFETENSORS_NAME)

    expect(backend.downloadRequests).toEqual([
      {
        repository: QWEN_SAFETENSORS.repository,
        format: 'safetensors',
        files: WEIGHTS.files,
        licence: 'apache-2.0',
      },
    ])
    await userEvent.click(tab(en.models.mine))
    const downloads = screen.getByRole('region', { name: en.models.downloadsTitle })
    expect(downloads.textContent).toContain(QWEN_SAFETENSORS_NAME)
    expect(downloads.textContent).toContain(en.models.fileCount(4))
    expect(button(en.models.pauseNamed(QWEN_SAFETENSORS_NAME))).toBeDefined()
  })

  it('is asked again for each download', async () => {
    renderApp()
    await openRepository()
    await download(SMALL.name)

    await userEvent.click(button(en.models.downloadNamed(MEDIUM.name)))

    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByRole('checkbox')).toHaveProperty('checked', false)
  })

  it('downloads nothing when cancelled', async () => {
    renderApp()
    await openRepository()
    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    await userEvent.click(button(en.models.cancel))

    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(backend.downloadRequests).toEqual([])
  })

  it('links to the model page, where the licence can be read', async () => {
    renderApp()
    await openRepository()
    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    await userEvent.click(button(en.models.readLicence))

    expect(backend.opened).toEqual([QWEN.pageUrl])
  })

  it('asks to read the model page when the repository declares no licence', async () => {
    renderApp()
    await openRepository(UNLICENSED.repository)

    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain(en.models.noLicenceDeclared)
    expect(within(dialog).getByRole('checkbox', { name: en.models.acceptNoLicence })).toBeDefined()
  })
})

describe('a download', () => {
  it('shows its progress in the file row, in My models and in the top bar', async () => {
    renderApp()
    await openRepository()
    await download()

    backend.progressDownload(100_000_000)

    const bar = await within(fileRow(SMALL.name)).findByRole('progressbar')
    await waitFor(() => expect((bar as HTMLProgressElement).value).toBe(100_000_000))
    expect(button(en.models.indicator('25%'))).toBeDefined()
    await userEvent.click(tab(en.models.mine))
    const downloads = screen.getByRole('region', { name: en.models.downloadsTitle })
    expect(plain(downloads.textContent)).toContain(en.models.progress('100 MB', '400 MB'))
  })

  it('goes on while the user chats, the top bar following it', async () => {
    renderApp()
    await openRepository()
    await download()
    await userEvent.click(button(en.models.back))

    backend.progressDownload(200_000_000)

    expect(await screen.findByRole('button', { name: en.models.indicator('50%') })).toBeDefined()
    await userEvent.click(button(en.models.indicator('50%')))
    expect(tab(en.models.mine).getAttribute('aria-selected')).toBe('true')
  })

  it('pauses, resumes and is cancelled from My models', async () => {
    renderApp()
    await openRepository()
    await download()
    await userEvent.click(tab(en.models.mine))

    await userEvent.click(button(en.models.pauseNamed(SMALL.name)))
    expect(screen.getByRole('region', { name: en.models.downloadsTitle }).textContent).toContain(
      en.models.paused,
    )
    await userEvent.click(button(en.models.resumeNamed(SMALL.name)))
    await userEvent.click(button(en.models.cancelNamed(SMALL.name)))

    const key = `${QWEN.repository}/${SMALL.name}`
    expect(backend.pauses).toEqual([key])
    expect(backend.resumes).toEqual([key])
    expect(backend.cancels).toEqual([key])
    expect(screen.queryByRole('region', { name: en.models.downloadsTitle })).toBeNull()
  })

  it('left by the last run waits paused in My models, without going online', async () => {
    backend.downloads = [
      {
        repository: QWEN.repository,
        file: SMALL.name,
        format: 'gguf',
        fileCount: 1,
        sizeBytes: SMALL.sizeBytes,
        downloadedBytes: 100_000_000,
        licence: QWEN.licence,
        state: 'paused',
        failure: null,
        refusal: null,
      },
    ]
    renderApp()

    await userEvent.click(button(en.model.choose))

    const downloads = await screen.findByRole('region', { name: en.models.downloadsTitle })
    expect(downloads.textContent).toContain(en.models.paused)
    await userEvent.click(button(en.models.resumeNamed(SMALL.name)))
    expect(backend.resumes).toEqual([`${QWEN.repository}/${SMALL.name}`])
    expect(backend.searches).toEqual([])
  })

  it('says why it failed, with the numbers, and is retried on demand', async () => {
    renderApp()
    await openRepository()
    await download()
    await userEvent.click(tab(en.models.mine))

    backend.failDownload({
      code: 'not_enough_disk_space',
      neededBytes: 4_700_000_000,
      availableBytes: 2_100_000_000,
    })

    const downloads = screen.getByRole('region', { name: en.models.downloadsTitle })
    await waitFor(() =>
      expect(plain(downloads.textContent)).toContain(en.models.notEnoughSpace('4.7 GB', '2.1 GB')),
    )
    expect(button(en.models.indicatorFailed)).toBeDefined()

    await userEvent.click(button(en.models.retryNamed(SMALL.name)))

    expect(backend.resumes).toEqual([`${QWEN.repository}/${SMALL.name}`])
  })

  it('refused by Hugging Face says why, and leads to where the user gets access', async () => {
    renderApp()
    await openRepository()
    await download()

    backend.failDownload({ code: 'terms_not_accepted' })

    const row = within(fileRow(SMALL.name))
    expect(await row.findByText(en.errors.terms_not_accepted)).toBeDefined()
    await userEvent.click(row.getByRole('button', { name: en.models.readTerms }))
    expect(backend.opened).toEqual([QWEN.pageUrl])

    // The same in My models, which only knows the repository's name.
    await userEvent.click(tab(en.models.mine))
    const downloads = within(screen.getByRole('region', { name: en.models.downloadsTitle }))
    await userEvent.click(downloads.getByRole('button', { name: en.models.readTerms }))
    await waitFor(() => expect(backend.opened).toEqual([QWEN.pageUrl, QWEN.pageUrl]))
  })

  it('refused for want of a token leads to the settings', async () => {
    renderApp()
    await openRepository()
    await download()
    await userEvent.click(tab(en.models.mine))

    backend.failDownload({ code: 'token_missing' })

    const downloads = within(screen.getByRole('region', { name: en.models.downloadsTitle }))
    await userEvent.click(await downloads.findByRole('button', { name: en.models.openSettings }))
    expect(screen.getByRole('heading', { name: en.settings.title })).toBeDefined()
  })

  it('stopped at its first bytes says why, and can only be removed', async () => {
    renderApp()
    await openRepository()
    await download()

    backend.refuseDownload('unsupported_quantization', { name: '142' })

    // In the repository, the file joins those LibrIA cannot use.
    const why = reasonText(reason('unsupported_quantization', { name: '142' }))
    await waitFor(() => expect(unusableGroup().textContent).toContain(why))
    expect(unusableGroup().contains(screen.getByText(SMALL.name))).toBe(true)

    await userEvent.click(tab(en.models.mine))
    const downloads = screen.getByRole('region', { name: en.models.downloadsTitle })
    expect(downloads.textContent).toContain(en.models.stopped)
    expect(downloads.textContent).toContain(why)
    expect(within(downloads).queryByRole('progressbar')).toBeNull()
    expect(within(downloads).getAllByRole('button').map((each) => each.textContent?.trim())).toEqual(
      [en.models.remove],
    )
    expect(button(en.models.indicatorFailed)).toBeDefined()

    await userEvent.click(within(downloads).getByRole('button'))

    expect(backend.cancels).toEqual([`${QWEN.repository}/${SMALL.name}`])
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: en.models.downloadsTitle })).toBeNull(),
    )
  })

  it('once complete, puts the model in My models', async () => {
    renderApp()
    await openRepository()
    await download()

    backend.completeDownload()

    expect(await within(fileRow(SMALL.name)).findByText(en.models.inLibrary)).toBeDefined()
    await userEvent.click(tab(en.models.mine))
    expect(screen.getByText(en.models.downloadedFrom(QWEN.repository), { exact: false })).toBeDefined()
  })
})

describe('My models', () => {
  it('lists each model with its size and where it came from', async () => {
    backend.library = [
      importedModel('/home/user/models/a.gguf', 2_000_000_000),
      downloadedModel(QWEN.repository, SMALL.name, { licence: null }),
    ]
    renderApp()
    await openModels(en.models.mine)

    const imported = (await screen.findByText('a.gguf')).closest('li')
    expect(plain(imported?.textContent ?? '')).toContain('2 GB')
    expect(imported?.textContent).toContain(en.models.importedFrom('/home/user/models'))
    const downloaded = screen.getByText(SMALL.name).closest('li')
    expect(downloaded?.textContent).toContain(en.models.downloadedFrom(QWEN.repository))
    expect(downloaded?.textContent).toContain(en.models.noLicence)
  })

  it('shows the format of each model', async () => {
    backend.library = [
      importedModel('/home/user/models/a.gguf'),
      downloadedModel(QWEN_SAFETENSORS.repository, 'model.safetensors'),
    ]
    renderApp()
    await openModels(en.models.mine)

    const gguf = (await screen.findByText('a.gguf')).closest('li')
    const safetensors = screen.getByText(QWEN_SAFETENSORS_NAME).closest('li')
    expect(gguf?.textContent).toContain(en.models.formats.gguf)
    expect(safetensors?.textContent).toContain(en.models.formats.safetensors)
  })

  it('uses a model: loads it and goes back to the conversations', async () => {
    backend.library = [importedModel('/home/user/models/a.gguf')]
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(await screen.findByRole('button', { name: en.models.useNamed('a.gguf') }))

    expect(backend.loads).toEqual(['/home/user/models/a.gguf'])
    expect(screen.queryByRole('heading', { name: en.models.title })).toBeNull()
    backend.finishLoading()
    expect(await screen.findByText(en.model.ready)).toBeDefined()
  })

  it('shows the model in use, which cannot be removed', async () => {
    backend.library = [importedModel('/home/user/models/a.gguf')]
    renderApp()
    await openModels(en.models.mine)
    await userEvent.click(await screen.findByRole('button', { name: en.models.useNamed('a.gguf') }))
    backend.finishLoading()
    await screen.findByText(en.model.ready)

    await openModels(en.models.mine)

    const library = screen.getByRole('region', { name: en.models.onThisComputer })
    const row = within(library).getByText('a.gguf').closest('li')
    expect(row?.textContent).toContain(en.models.inUse)
    expect(button(en.models.removeNamed('a.gguf')).hasAttribute('disabled')).toBe(true)
  })

  it('shows what the model in use runs with, and where each value comes from', async () => {
    backend.library = [
      importedModel('/home/user/models/qwen.gguf'),
      importedModel('/home/user/models/other.gguf'),
    ]
    backend.modelSettings = {
      contextTokens: 16_384,
      trainedTokens: 262_144,
      replyTokens: 8_192,
      sampling: [
        { setting: 'temperature', value: 0.5, source: 'user' },
        { setting: 'top_k', value: 20, source: 'model' },
        // As a 32-bit number crosses.
        { setting: 'top_p', value: 0.949999988079071, source: 'default' },
      ],
    }
    renderApp()
    await userEvent.click(screen.getByRole('button', { name: en.model.choose }))
    await userEvent.click(
      await screen.findByRole('button', { name: en.models.useNamed('qwen.gguf') }),
    )
    backend.finishLoading()
    await screen.findByText(en.model.ready)

    await userEvent.click(screen.getByRole('button', { name: en.models.open }))

    const details = await screen.findAllByRole('group', { name: en.models.runsWith })
    expect(details).toHaveLength(1)
    const shown = within(details[0])
    const valueOf = (name: string) => shown.getByText(name).nextElementSibling?.textContent.trim()
    const { settings, sources } = en.models
    expect(valueOf(en.models.contextWindow)).toBe(
      `${en.models.tokens('16,384')} · ${en.models.shortened('262,144')}`,
    )
    expect(valueOf(en.models.longestReply)).toBe(en.models.tokens('8,192'))
    expect(valueOf(settings.temperature)).toBe(`0.5 · ${sources.user}`)
    expect(valueOf(settings.top_k)).toBe(`20 · ${sources.model}`)
    expect(valueOf(settings.top_p)).toBe(`0.95 · ${sources.default}`)
    expect(shown.queryByText(settings.min_p)).toBeNull()
  })

  it('says a model whose file is gone cannot be used', async () => {
    backend.library = [{ ...importedModel('/home/user/models/a.gguf'), missing: true }]
    renderApp()
    await openModels(en.models.mine)

    expect(await screen.findByText(en.models.missing)).toBeDefined()
    expect(button(en.models.useNamed('a.gguf')).hasAttribute('disabled')).toBe(true)
  })

  it('removes a downloaded model once confirmed, saying its file will be deleted', async () => {
    const model = downloadedModel(QWEN.repository, SMALL.name, { sizeBytes: 400_000_000 })
    backend.library = [model]
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(await screen.findByRole('button', { name: en.models.removeNamed(SMALL.name) }))

    const dialog = screen.getByRole('alertdialog', { name: en.models.removeQuestion(SMALL.name) })
    expect(plain(dialog.textContent)).toContain(en.models.removeDeletes('400 MB'))
    expect(backend.removals).toEqual([])
    await userEvent.click(within(dialog).getByRole('button', { name: en.models.remove }))

    expect(backend.removals).toEqual([model.path])
    await waitFor(() => expect(screen.queryByText(SMALL.name)).toBeNull())
  })

  it('removes an imported model once confirmed, saying its file stays', async () => {
    backend.library = [importedModel('/home/user/models/a.gguf')]
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(await screen.findByRole('button', { name: en.models.removeNamed('a.gguf') }))

    expect(screen.getByRole('alertdialog').textContent).toContain(en.models.removeForgets)
    await userEvent.click(button(en.models.cancel))
    expect(backend.removals).toEqual([])
  })

  it('imports a file without loading it', async () => {
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(button(en.models.importFile))

    expect(await screen.findByText('qwen2.5-0.5b-instruct-q4_k_m.gguf')).toBeDefined()
    expect(backend.loads).toEqual([])
  })

  it('imports a safetensors model\'s folder without loading it', async () => {
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(button(en.models.importFolder))

    const row = (await screen.findByText('Qwen2.5-0.5B-Instruct')).closest('li')
    expect(row?.textContent).toContain(en.models.formats.safetensors)
    expect(backend.imports).toEqual([backend.folderAnswer])
    expect(backend.loads).toEqual([])
  })

  it('says why a file could not be imported', async () => {
    backend.importFailure = { code: 'unsupported_format' }
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(button(en.models.importFile))

    expect((await screen.findByRole('alert')).textContent).toContain(en.errors.unsupported_format)
  })

  it('names what a refused file is made of', async () => {
    backend.importFailure = { code: 'unsupported_quantization', name: '145' }
    renderApp()
    await openModels(en.models.mine)

    await userEvent.click(button(en.models.importFile))

    expect((await screen.findByRole('alert')).textContent).toContain(
      en.models.unsupportedQuantization('145'),
    )
  })
})

describe('from a fresh install', () => {
  it('goes to a first reply without leaving the app', async () => {
    renderApp()

    await userEvent.click(button(en.model.choose))
    await userEvent.click(tab(en.models.discover))
    await userEvent.click(await result(QWEN.repository))
    await screen.findByText(SMALL.name)
    await download()
    backend.progressDownload(200_000_000)
    backend.completeDownload()
    await userEvent.click(tab(en.models.mine))
    await userEvent.click(await screen.findByRole('button', { name: en.models.useNamed(SMALL.name) }))
    backend.finishLoading()
    await screen.findByText(en.model.ready)
    await userEvent.type(screen.getByRole('textbox', { name: en.chat.message }), 'Bonjour{Enter}')
    backend.emit('Bonjour !')
    backend.finishReply()

    expect(await screen.findByText('Bonjour !')).toBeDefined()
  })
})
