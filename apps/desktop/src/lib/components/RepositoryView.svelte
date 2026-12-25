<!--
  A repository opened in Discover: its name, licence, architecture and
  page on Hugging Face, then its models, smallest first: each GGUF file,
  and the safetensors model as one choice named after the repository, made
  of all its files. The one to choose is marked, or a sentence says that
  none fits comfortably. Each with its format, its quantization and how much
  of the model it keeps, its size, whether it fits in the free memory, what
  to know of it (that it reasons, that it is compressed enough to answer
  poorly, that nothing tells whether LibrIA can use it, that it is
  unquantized and too large), and what can be done with it now: download it (after accepting
  the licence, which the App asks), follow its download, resume what an
  earlier one left, or nothing, being in My models already. Last, the files
  LibrIA cannot use, greyed, each with its reason, folded when they are
  many. A safetensors model comes with its few most downloaded GGUF versions:
  shown at once when LibrIA cannot use it as it is, or it is too large for
  the free memory; an option, folded, otherwise. A gated repository that does not let the user in lists nothing: why,
  and where to get access, take the place of its models, unless LibrIA could
  run none of them anyway.
-->
<script lang="ts">
  import { accessRemedy, uselessWithAccess } from '../account/access'
  import type { FileChoice, RemoteModelView, SetAsideFile } from '../api'
  import { i18n } from '../i18n'
  import { wantsGgufVersions, type OpenedRepository } from '../models/catalogue.svelte'
  import { failureMessage } from '../models/failure'
  import { formatBytes, formatPercent } from '../models/format'
  import type { ModelsSession } from '../models/models.svelte'
  import { choiceName } from '../models/names'
  import {
    architectureNames,
    offerProblems,
    reasonText,
    tooLargeUnquantized,
    warningTexts,
  } from '../models/verdict'
  import AccessRemedy from './AccessRemedy.svelte'
  import RepositoryRow from './RepositoryRow.svelte'

  interface Props {
    opened: OpenedRepository
    models: ModelsSession
    /** Goes back to the results. */
    onBack: () => void
    /** Lists the files again, after a failure. */
    onRetry: () => void
    /** Opens `version`, a GGUF version of the model. */
    onOpenVersion: (version: RemoteModelView) => void
    /** Asks to accept the licence, then downloads `file`. */
    onDownload: (file: FileChoice) => void
    onOpenLink: (url: string) => void
    onOpenSettings: () => void
  }

  let {
    opened,
    models,
    onBack,
    onRetry,
    onOpenVersion,
    onDownload,
    onOpenLink,
    onOpenSettings,
  }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const model = $derived(opened.model)

  /**
   * The most files LibrIA cannot use shown at once; more are folded, unless
   * there is nothing else to show.
   */
  const MOST_UNFOLDED = 5

  /** The models to choose among, usable as far as is known. */
  const choices = $derived(
    (opened.files ?? []).filter(
      (file) => models.verdictOf(model.repository, file).kind !== 'unusable',
    ),
  )
  /** What LibrIA cannot use: what is no model to download, and the models judged so. */
  const unusable = $derived(
    [...opened.setAside, ...(opened.files ?? []).flatMap(refused)].sort(
      (one, other) => one.sizeBytes - other.sizeBytes,
    ),
  )
  /** The name of the file to choose, if there is one. */
  const suggested = $derived(
    opened.suggestion.kind === 'model' ? opened.suggestion.name : null,
  )
  /** Where the user gets access to the repository, when it did not let them in. */
  const remedy = $derived(opened.error === null ? null : accessRemedy(opened.error))
  const offersSafetensors = $derived(choices.some(({ format }) => format === 'safetensors'))

  /**
   * Whether the user is better off with a GGUF version: they have no access
   * to the model, LibrIA cannot use it, or it will most likely not load.
   */
  const needsGgufVersion = $derived(
    wantsGgufVersions(model) &&
      (remedy !== null || (opened.files !== null && choices.every(tooLargeUnquantized))),
  )

  /** `file` with the reason why LibrIA cannot use it, if there is one. */
  function refused(file: FileChoice): SetAsideFile[] {
    const verdict = models.verdictOf(model.repository, file)
    if (verdict.kind !== 'unusable') {
      return []
    }
    const { format, sizeBytes } = file
    return [{ name: choiceName(model.repository, file), format, sizeBytes, reason: verdict.reason }]
  }
</script>

{#snippet versionList(versions: RemoteModelView[])}
  <p class="muted">{m.ggufVersionsHint}</p>
  <ul class="files">
    {#each versions as version (version.repository)}
      <li class="version">
        <RepositoryRow model={version} onOpen={() => onOpenVersion(version)} />
      </li>
    {/each}
  </ul>
{/snippet}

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

  {#if remedy !== null && uselessWithAccess(model)}
    <p class="muted">{m.noUsableFiles}</p>
    {#each offerProblems(model) as problem (problem)}
      <p class="muted">{problem}</p>
    {/each}
  {:else if opened.error !== null}
    <div class="problem">
      <p>{i18n.m.errors[opened.error]}</p>
      <AccessRemedy
        code={opened.error}
        {onOpenSettings}
        onOpenPage={() => onOpenLink(model.pageUrl)}
      />
      <!-- Without another token, asking again gives the same answer. -->
      {#if remedy !== 'settings'}
        <button type="button" class="button" onclick={onRetry}>{m.tryAgain}</button>
      {/if}
    </div>
  {:else if opened.files === null}
    <p class="muted" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {m.readingFiles}
    </p>
  {:else if choices.length === 0}
    <p class="muted">{unusable.length === 0 ? m.noFiles : m.noUsableFiles}</p>
  {:else}
    <p class="muted">
      {opened.availableMemory === null
        ? m.memoryUnknown
        : m.memoryHint(formatBytes(opened.availableMemory, locale))}
    </p>
    {#if opened.suggestion.kind === 'none_fits' && opened.availableMemory !== null}
      <p class="none-fits">
        {m.noneFits(
          formatBytes(opened.suggestion.wantedMemory, locale),
          formatBytes(opened.availableMemory, locale),
        )}
      </p>
    {/if}
    {#if offersSafetensors}
      <p class="muted">{m.safetensorsSlower}</p>
    {/if}
    <ul class="files">
      {#each choices as file (file.name)}
        {@const status = models.statusOf(model.repository, file)}
        {@const name = choiceName(model.repository, file)}
        {@const verdict = models.verdictOf(model.repository, file)}
        {@const quality = models.qualityOf(model.repository, file)}
        <li class="file">
          <div class="about">
            <span class="name" class:folder={file.format === 'safetensors'}>{name}</span>
            <p class="facts">
              {#if file.name === suggested}
                <span class="badge suggested" title={m.suggestedHint}>{m.suggested}</span>
              {/if}
              <span class="badge">{m.formats[file.format]}</span>
              {#if file.quantization !== null}
                <span class="quantization">{file.quantization}</span>
              {/if}
              {#if quality !== null}
                <span title={m.qualityHint[quality]}>{m.quality[quality]}</span>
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
              {#if verdict.kind === 'not_judged'}
                <span class="badge" title={m.notJudgedHint}>{m.notJudged}</span>
              {/if}
            </p>
            {#each warningTexts(verdict) as warning (warning)}
              <p class="note">{warning}</p>
            {/each}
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

          {#if status.kind === 'download' && status.download.failure !== null}
            <div class="problem">
              <p class="failure">{failureMessage(status.download.failure)}</p>
              <AccessRemedy
                code={status.download.failure.code}
                {onOpenSettings}
                onOpenPage={() => onOpenLink(model.pageUrl)}
              />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if needsGgufVersion}
    <section class="versions" aria-labelledby="gguf-versions">
      <h3 id="gguf-versions">{m.ggufVersions}</h3>
      {#if opened.ggufVersionsError !== null}
        <div class="problem">
          <p>{i18n.m.errors[opened.ggufVersionsError]}</p>
          <button type="button" class="button" onclick={onRetry}>{m.tryAgain}</button>
        </div>
      {:else if opened.ggufVersions === null}
        <p class="muted" role="status">
          <span class="spinner" aria-hidden="true"></span>
          {m.lookingForVersions}
        </p>
      {:else if opened.ggufVersions.length === 0}
        <p class="muted">{m.noGgufVersion}</p>
      {:else}
        {@render versionList(opened.ggufVersions)}
      {/if}
    </section>
  {:else if choices.length > 0 && opened.ggufVersions !== null && opened.ggufVersions.length > 0}
    <!-- An option: nothing is said of versions that do not exist, or could not be looked for. -->
    <details class="versions">
      <summary>{m.ggufVersions}</summary>
      {@render versionList(opened.ggufVersions)}
    </details>
  {/if}

  {#if unusable.length > 0}
    <details class="unusable" open={choices.length === 0 || unusable.length <= MOST_UNFOLDED}>
      <summary>{m.unusableFiles(unusable.length)}</summary>
      <ul class="files">
        {#each unusable as file (file.name)}
          <li class="file">
            <div class="about">
              <span class="name" class:folder={file.format === 'safetensors'}>{file.name}</span>
              <p class="facts">
                <span class="badge">{m.formats[file.format]}</span>
                <span>{formatBytes(file.sizeBytes, locale)}</span>
              </p>
            </div>
            <p class="reason">{reasonText(file.reason)}</p>
          </li>
        {/each}
      </ul>
    </details>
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

  /* Under the model whose download failed, over the whole width. */
  .file .problem {
    flex-basis: 100%;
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

  .badge.suggested {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--accent-contrast);
  }

  .none-fits {
    margin: 0.25rem 0;
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--border);
    border-left: 3px solid var(--warning);
    border-radius: var(--radius);
    font-size: 0.875rem;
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

  .note {
    margin: 0.2rem 0 0;
    color: var(--text-muted);
    font-size: 0.8rem;
  }

  details {
    margin-top: 0.75rem;
  }

  summary {
    color: var(--text-muted);
    font-size: 0.875rem;
    cursor: pointer;
  }

  .versions {
    margin-top: 0.75rem;
  }

  h3 {
    margin: 0;
    font-size: 0.95rem;
    font-weight: 600;
  }

  .version + .version {
    border-top: 1px solid var(--border);
  }

  /* Greyed, and still legible: the reason is there to be read. */
  .unusable .about {
    opacity: 0.55;
  }

  .reason {
    flex: 1;
    min-width: 12rem;
    margin: 0;
    color: var(--text-muted);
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
