// The models screen, as the user goes through it: the library, the
// catalogue, the licence to accept and the downloads, against a fake
// worker and a fake Hugging Face.

import { render, screen, waitFor, within } from '@testing-library/svelte'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it } from 'vitest'

import App from './App.svelte'
import { i18n } from './lib/i18n'
import { en } from './lib/i18n/en'
import {
  downloadedModel,
  FakeBackend,
  fileChoice,
  importedModel,
  remoteModel,
  safetensorsChoice,
  safetensorsRepository,
} from './lib/testing/fake-backend'

const QWEN = remoteModel('Qwen/Qwen2.5-0.5B-Instruct-GGUF', {
  downloads: 1_234_567,
  architectures: [{ format: 'gguf', name: 'qwen2', support: 'supported' }],
})
/** GGUF models LibrIA cannot chat with: an architecture it does not know, an embedding model. */
const INKLING = remoteModel('unsloth/Inkling-2-Mini-GGUF', {
  architectures: [{ format: 'gguf', name: 'inkling2_loop', support: 'unsupported' }],
})
const EMBEDDING = remoteModel('nomic-ai/nomic-embed-text-v1.5-GGUF', {
  architectures: [{ format: 'gguf', name: 'nomic-bert', support: 'not_chat' }],
})
const GATED = remoteModel('meta-llama/Llama-3.2-1B-Instruct-GGUF', {
  gated: true,
  licence: 'llama3.2',
})
const UNLICENSED = remoteModel('someone/Unlicensed-GGUF', { licence: null })
const SMALL = fileChoice('qwen2.5-0.5b-instruct-q4_k_m.gguf', 400_000_000, {
  quantization: 'Q4_K_M',
  memoryFit: 'fits',
})
const MEDIUM = fileChoice('qwen2.5-0.5b-instruct-q8_0.gguf', 700_000_000, {
  quantization: 'Q8_0',
  memoryFit: 'tight',
})
const LARGE = fileChoice('qwen2.5-0.5b-instruct-f16.gguf', 1_300_000_000, {
  quantization: 'F16',
  unquantized: true,
  memoryFit: 'too_large',
  memoryNeeded: 1_600_000_000,
})
/** A safetensors model LibrIA runs, and one whose architecture it cannot run. */
const QWEN_SAFETENSORS = safetensorsRepository('Qwen/Qwen2.5-1.5B-Instruct')
const MAMBA = safetensorsRepository('state-spaces/mamba-130m-hf', {
  architectures: [{ format: 'safetensors', name: 'mamba', support: 'unsupported' }],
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

  it('marks restricted access, and a repository without licence', async () => {
    renderApp()
    await openModels()

    const gated = await result(GATED.repository)
    const unlicensed = await result(UNLICENSED.repository)

    expect(gated.textContent).toContain(en.models.gated)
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

  it('shows the formats each repository offers, and an architecture LibrIA cannot run', async () => {
    backend.catalogue = [QWEN, QWEN_SAFETENSORS, MAMBA]
    renderApp()
    await openModels()

    const gguf = await result(QWEN.repository)
    const safetensors = await result(QWEN_SAFETENSORS.repository)
    const mamba = await result(MAMBA.repository)

    expect(gguf.textContent).toContain(en.models.formats.gguf)
    expect(safetensors.textContent).toContain(en.models.formats.safetensors)
    expect(safetensors.textContent).not.toContain(en.models.architectureUnsupported('qwen2'))
    expect(mamba.textContent).toContain(en.models.architectureUnsupported('mamba'))
  })

  it('marks the GGUF models LibrIA cannot chat with, and names each architecture', async () => {
    backend.catalogue = [QWEN, INKLING, EMBEDDING]
    renderApp()
    await openModels()

    const qwen = await result(QWEN.repository)
    const inkling = await result(INKLING.repository)
    const embedding = await result(EMBEDDING.repository)

    expect(qwen.textContent).toContain('qwen2')
    expect(qwen.textContent).not.toContain(en.models.architectureUnsupported('qwen2'))
    expect(qwen.textContent).not.toContain(en.models.notChat('qwen2'))
    expect(inkling.textContent).toContain(en.models.architectureUnsupported('inkling2_loop'))
    expect(embedding.textContent).toContain(en.models.notChat('nomic-bert'))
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
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(QWEN_SAFETENSORS.repository))

    await screen.findByText(QWEN_SAFETENSORS_NAME)
    const row = fileRow(QWEN_SAFETENSORS_NAME)
    expect(row.textContent).toContain(en.models.formats.safetensors)
    expect(row.textContent).toContain(en.models.unquantized)
    expect(row.textContent).toContain(en.models.fileCount(4))
    expect(button(en.models.downloadNamed(QWEN_SAFETENSORS_NAME))).toBeDefined()
    expect(screen.getByText(en.models.safetensorsSlower)).toBeDefined()
  })

  it('warns clearly when an unquantized model is too large for this machine', async () => {
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [HEAVY],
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

  it('warns that an architecture LibrIA cannot run would download but not load', async () => {
    backend.catalogue = [MAMBA]
    backend.repositoryFiles.set(MAMBA.repository, {
      availableMemory: 8_000_000_000,
      files: [WEIGHTS],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(MAMBA.repository))

    await screen.findByText('mamba-130m-hf')
    expect(fileRow('mamba-130m-hf').textContent).toContain(
      en.models.architectureWarning.safetensors('mamba'),
    )
    expect(button(en.models.downloadNamed('mamba-130m-hf'))).toBeDefined()
  })

  it('warns that a GGUF file LibrIA cannot chat with would download in vain', async () => {
    backend.catalogue = [QWEN, INKLING, EMBEDDING]
    for (const model of [INKLING, EMBEDDING]) {
      backend.repositoryFiles.set(model.repository, {
        availableMemory: 1_000_000_000,
        files: [SMALL],
      })
    }
    renderApp()

    await openRepository(INKLING.repository)
    expect(fileRow(SMALL.name).textContent).toContain(
      en.models.architectureWarning.gguf('inkling2_loop'),
    )
    await userEvent.click(button(en.models.backToResults))
    await userEvent.click(await result(EMBEDDING.repository))
    await screen.findByText(SMALL.name)
    expect(fileRow(SMALL.name).textContent).toContain(en.models.notChatWarning('nomic-bert'))
    expect(button(en.models.downloadNamed(SMALL.name))).toBeDefined()
  })

  it('warns of nothing for a GGUF model LibrIA runs', async () => {
    renderApp()
    await openRepository()

    expect(fileRow(SMALL.name).textContent).not.toContain(
      en.models.architectureWarning.gguf('qwen2'),
    )
    expect(fileRow(SMALL.name).textContent).not.toContain(en.models.notChatWarning('qwen2'))
  })

  it('offers to resume what an earlier download left', async () => {
    backend.repositoryFiles.set(QWEN.repository, {
      availableMemory: 1_000_000_000,
      files: [{ ...SMALL, partialBytes: 140_000_000 }],
    })
    renderApp()
    await openRepository()

    expect(plain(fileRow(SMALL.name).textContent)).toContain(en.models.resumeAt('35%'))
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

  it('repeats the warnings of a model too large, of an architecture LibrIA cannot run', async () => {
    backend.catalogue = [MAMBA]
    backend.repositoryFiles.set(MAMBA.repository, {
      availableMemory: 8_000_000_000,
      files: [HEAVY],
    })
    renderApp()
    await openModels()
    await userEvent.click(await result(MAMBA.repository))

    await userEvent.click(await screen.findByRole('button', { name: en.models.downloadNamed('mamba-130m-hf') }))

    const dialog = screen.getByRole('alertdialog', {
      name: en.models.licenceQuestion('mamba-130m-hf'),
    })
    expect(plain(dialog.textContent)).toContain(en.models.tooLargeUnquantized('12 GB', '8 GB'))
    expect(dialog.textContent).toContain(en.models.architectureWarning.safetensors('mamba'))
  })

  it('repeats that LibrIA cannot chat with a GGUF model', async () => {
    backend.catalogue = [EMBEDDING]
    backend.repositoryFiles.set(EMBEDDING.repository, {
      availableMemory: 1_000_000_000,
      files: [SMALL],
    })
    renderApp()
    await openRepository(EMBEDDING.repository)

    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain(en.models.notChatWarning('nomic-bert'))
  })

  it('downloads every file of a safetensors model once accepted', async () => {
    backend.catalogue = [QWEN_SAFETENSORS]
    backend.repositoryFiles.set(QWEN_SAFETENSORS.repository, {
      availableMemory: 8_000_000_000,
      files: [WEIGHTS],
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

  it('warns of restricted access', async () => {
    renderApp()
    await openRepository(GATED.repository)

    await userEvent.click(button(en.models.downloadNamed(SMALL.name)))

    const dialog = screen.getByRole('alertdialog')
    expect(dialog.textContent).toContain(en.models.gatedWarning)
    expect(within(dialog).getByRole('checkbox', { name: en.models.accept('llama3.2') })).toBeDefined()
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

  it('says when the repository has restricted access', async () => {
    renderApp()
    await openRepository(GATED.repository)
    await download()

    backend.failDownload({ code: 'access_denied' })

    expect(await within(fileRow(SMALL.name)).findByText(en.errors.access_denied)).toBeDefined()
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
