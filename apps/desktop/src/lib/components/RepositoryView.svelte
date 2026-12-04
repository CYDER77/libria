<!--
  A repository opened in Discover: its name, licence, architecture and
  page on Hugging Face, then its models, smallest first: each GGUF file,
  and the safetensors model as one choice named after the repository, made
  of all its files. Each with its format, its quantization, its size,
  whether it fits in the free memory, a warning when it is unquantized and
  too large, or of an architecture LibrIA cannot run, and what can be done
  with it now: download it (after accepting the licence, which the App
  asks), follow its download, resume what an earlier one left, or nothing,
  being in My models already.
-->
<script lang="ts">
  import type { FileChoice } from '../api'
  import { i18n } from '../i18n'
  import type { OpenedRepository } from '../models/catalogue.svelte'
  import { failureMessage } from '../models/failure'
  import { formatBytes, formatPercent } from '../models/format'
  import type { ModelsSession } from '../models/models.svelte'
  import { choiceName } from '../models/names'
  import { architectureNames, architectureWarning, tooLargeUnquantized } from '../models/warnings'

  interface Props {
    opened: OpenedRepository
    models: ModelsSession
    /** Goes back to the results. */
    onBack: () => void
    /** Lists the files again, after a failure. */
    onRetry: () => void
    /** Asks to accept the licence, then downloads `file`. */
    onDownload: (file: FileChoice) => void
    onOpenLink: (url: string) => void
  }

  let { opened, models, onBack, onRetry, onDownload, onOpenLink }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const model = $derived(opened.model)
  const offersSafetensors = $derived(
    opened.files?.some(({ format }) => format === 'safetensors') ?? false,
  )
</script>

<div class="repository">
  <div class="nav">
    <button type="button" class="link back" onclick={onBack}>
      <span aria-hidden="true">←</span>
      {m.backToResults}
    </button>
    <button type="button" class="link" onclick={() => onOpenLink(model.pageUrl)}>
      {m.viewOnHub}
      <span aria-hidden="true">↗</span>
    </button>
  </div>

  <h2>{model.repository}</h2>
  <p class="meta">
    <span>{model.licence === null ? m.noLicence : m.licence(model.licence)}</span>
    {#if architectureNames(model).length > 0}
      <span>· {m.architecture(architectureNames(model).join(', '))}</span>
    {/if}
    {#if model.gated}
      <span class="badge warning" title={m.gatedHint}>{m.gated}</span>
    {/if}
  </p>

  {#if opened.error !== null}
    <div class="problem">
      <p>{i18n.m.errors[opened.error]}</p>
      <button type="button" class="button" onclick={onRetry}>{m.tryAgain}</button>
    </div>
  {:else if opened.files === null}
    <p class="muted" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {m.readingFiles}
    </p>
  {:else if opened.files.length === 0}
    <p class="muted">{m.noFiles}</p>
  {:else}
    <p class="muted">
      {opened.availableMemory === null
        ? m.memoryUnknown
        : m.memoryHint(formatBytes(opened.availableMemory, locale))}
    </p>
    {#if offersSafetensors}
      <p class="muted">{m.safetensorsSlower}</p>
    {/if}
    <ul class="files">
      {#each opened.files as file (file.name)}
        {@const status = models.statusOf(model.repository, file)}
        {@const name = choiceName(model.repository, file)}
        {@const cannotChat = architectureWarning(model, file, m)}
        <li class="file">
          <div class="about">
            <span class="name" class:folder={file.format === 'safetensors'}>{name}</span>
            <p class="facts">
              <span class="badge">{m.formats[file.format]}</span>
              {#if file.quantization !== null}
                <span class="quantization">{file.quantization}</span>
              {:else if file.unquantized}
                <span title={m.unquantizedHint}>{m.unquantized}</span>
              {/if}
              <span>{formatBytes(file.sizeBytes, locale)}</span>
              {#if file.files.length > 1}
                <span>· {m.fileCount(file.files.length)}</span>
              {/if}
              {#if file.memoryFit !== null}
                <span
                  class="badge"
                  class:good={file.memoryFit === 'fits'}
                  class:warning={file.memoryFit === 'tight'}
                  class:danger={file.memoryFit === 'too_large'}
                  title={m.fitHint[file.memoryFit]}>{m.fit[file.memoryFit]}</span
                >
              {/if}
            </p>
          </div>

          <div class="action">
            {#if status.kind === 'in_library'}
              <span class="badge good">{m.inLibrary}</span>
            {:else if status.kind === 'partial'}
              <button
                type="button"
                class="button"
                aria-label={m.resumeNamed(name)}
                onclick={() => onDownload(file)}
              >
                {m.resumeAt(formatPercent(status.fraction, locale))}
              </button>
            {:else if status.kind === 'available'}
              <button
                type="button"
                class="button primary"
                aria-label={m.downloadNamed(name)}
                onclick={() => onDownload(file)}
              >
                {m.download}
              </button>
            {:else}
              {@const download = status.download}
              <div class="progress">
                {#if download.state === 'downloading'}
                  <progress
                    max={download.sizeBytes}
                    value={download.downloadedBytes}
                    aria-label={name}
                  ></progress>
                  <span class="percent">
                    {formatPercent(download.downloadedBytes / download.sizeBytes, locale)}
                  </span>
                {:else if download.state === 'queued'}
                  <span class="muted">{m.queued}</span>
                {:else if download.state === 'failed'}
                  <span class="failed">{m.failed}</span>
                {/if}
              </div>
              {#if download.state === 'paused'}
                <button
                  type="button"
                  class="button"
                  aria-label={m.resumeNamed(name)}
                  onclick={() => models.resume(download)}
                >
                  {m.resumeAt(formatPercent(download.downloadedBytes / download.sizeBytes, locale))}
                </button>
              {:else if download.state === 'failed'}
                <button
                  type="button"
                  class="button"
                  aria-label={m.retryNamed(name)}
                  onclick={() => models.resume(download)}
                >
                  {m.retry}
                </button>
              {:else}
                <button
                  type="button"
                  class="button"
                  aria-label={m.pauseNamed(name)}
                  onclick={() => models.pause(download)}
                >
                  {m.pause}
                </button>
              {/if}
              <button
                type="button"
                class="button"
                aria-label={m.cancelNamed(name)}
                onclick={() => models.cancel(download)}
              >
                {m.cancel}
              </button>
            {/if}
          </div>

          {#if tooLargeUnquantized(file) && opened.availableMemory !== null}
            <p class="caution">
              {m.tooLargeUnquantized(
                formatBytes(file.memoryNeeded, locale),
                formatBytes(opened.availableMemory, locale),
              )}
            </p>
          {/if}
          {#if cannotChat !== null}
            <p class="caution">{cannotChat}</p>
          {/if}

          {#if status.kind === 'download' && status.download.failure !== null}
            <p class="failure">{failureMessage(status.download.failure)}</p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .repository {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .nav {
    display: flex;
    justify-content: space-between;
    gap: 1rem;
    font-size: 0.875rem;
  }

  .back {
    text-decoration: none;
  }

  h2 {
    margin: 0.5rem 0 0;
    font-size: 1.15rem;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .meta,
  .facts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem 0.6rem;
    margin: 0;
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  .muted {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0.25rem 0;
    color: var(--text-muted);
    font-size: 0.875rem;
  }

  .problem {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1rem;
    color: var(--danger);
  }

  .problem p {
    margin: 0;
  }

  .files {
    margin: 0.5rem 0 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    list-style: none;
  }

  .file {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    padding: 0.7rem 1rem;
  }

  .file + .file {
    border-top: 1px solid var(--border);
  }

  .about {
    flex: 1;
    min-width: 12rem;
  }

  .name {
    display: block;
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.85rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* A safetensors model is named after its repository, not a file. */
  .name.folder {
    font-family: inherit;
    font-size: 0.9rem;
    font-weight: 560;
  }

  .quantization {
    color: var(--text);
    font-family: var(--font-mono);
    font-size: 0.8rem;
  }

  .action {
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }

  .progress {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .progress progress {
    width: 6rem;
  }

  .percent {
    min-width: 2.75rem;
    color: var(--text-muted);
    font-size: 0.8rem;
    font-variant-numeric: tabular-nums;
  }

  .failed,
  .failure {
    color: var(--danger);
    font-size: 0.85rem;
  }

  .failure,
  .caution {
    flex-basis: 100%;
    margin: 0;
  }

  .caution {
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--danger-border);
    border-left: 3px solid var(--danger);
    border-radius: var(--radius);
    background: var(--danger-bg);
    color: var(--danger);
    font-size: 0.85rem;
    font-weight: 500;
  }
</style>
