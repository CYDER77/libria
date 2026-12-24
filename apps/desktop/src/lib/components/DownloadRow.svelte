<!--
  One download of My models: the model (a GGUF file, or a safetensors
  model named after its repository, with its number of files), its
  progress over all its files, its speed and the time it has left while it
  runs, or why it failed, with where to get the access that is missing, and
  the buttons that pause, resume, retry or cancel it. Cancelling asks for no confirmation:
  what is lost is only a download, which can be asked again. One stopped at
  its first bytes, its model being one LibrIA cannot run, has nothing on
  disk: only why, and the button that takes it off the list.
-->
<script lang="ts">
  import type { DownloadView } from '../api'
  import { i18n } from '../i18n'
  import { failureMessage } from '../models/failure'
  import { formatBytes, formatDuration, formatSpeed } from '../models/format'
  import { choiceName } from '../models/names'
  import { reasonText } from '../models/verdict'
  import AccessRemedy from './AccessRemedy.svelte'

  interface Props {
    download: DownloadView
    /** Its bytes per second, when it runs and that is known. */
    speed: number | null
    /** The seconds it has left, when it runs and that is known. */
    remaining: number | null
    onPause: () => void
    onResume: () => void
    onCancel: () => void
    /** Opens the page of its repository on Hugging Face. */
    onOpenPage: () => void
    onOpenSettings: () => void
  }

  let {
    download,
    speed,
    remaining,
    onPause,
    onResume,
    onCancel,
    onOpenPage,
    onOpenSettings,
  }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const running = $derived(download.state === 'downloading')
  const name = $derived(
    choiceName(download.repository, { format: download.format, name: download.file }),
  )
</script>

<div class="download">
  <div class="title">
    <span class="name" class:folder={download.format === 'safetensors'}>{name}</span>
    <span class="badge">{m.formats[download.format]}</span>
    {#if download.fileCount > 1}
      <span class="repository">{m.fileCount(download.fileCount)}</span>
    {/if}
    <span class="repository">{download.repository}</span>
  </div>

  {#if download.refusal !== null}
    <div class="line">
      <p class="failure">
        <strong>{m.stopped}</strong>
        {reasonText(download.refusal)}
      </p>
      <div class="buttons">
        <button type="button" class="button" aria-label={m.removeNamed(name)} onclick={onCancel}>
          {m.remove}
        </button>
      </div>
    </div>
  {:else}
    {@render progress()}
  {/if}
</div>

{#snippet progress()}
  <progress max={download.sizeBytes} value={download.downloadedBytes} aria-label={name}
  ></progress>

  <div class="line">
    <p class="status">
      <span>
        {m.progress(
          formatBytes(download.downloadedBytes, locale),
          formatBytes(download.sizeBytes, locale),
        )}
      </span>
      {#if running && speed !== null}
        <span>· {formatSpeed(speed, locale)}</span>
      {/if}
      {#if running && remaining !== null}
        <span>· {m.remaining(formatDuration(remaining, locale))}</span>
      {/if}
      {#if download.state === 'queued'}
        <span>· {m.queued}</span>
      {:else if download.state === 'paused'}
        <span>· {m.paused}</span>
      {:else if download.state === 'failed'}
        <span class="failed">· {m.failed}</span>
      {/if}
    </p>

    <div class="buttons">
      {#if download.state === 'paused'}
        <button type="button" class="button" aria-label={m.resumeNamed(name)} onclick={onResume}>
          {m.resume}
        </button>
      {:else if download.state === 'failed'}
        <button type="button" class="button" aria-label={m.retryNamed(name)} onclick={onResume}>
          {m.retry}
        </button>
      {:else}
        <button type="button" class="button" aria-label={m.pauseNamed(name)} onclick={onPause}>
          {m.pause}
        </button>
      {/if}
      <button type="button" class="button" aria-label={m.cancelNamed(name)} onclick={onCancel}>
        {i18n.m.models.cancel}
      </button>
    </div>
  </div>

  {#if download.failure !== null}
    <div class="line">
      <p class="failure">{failureMessage(download.failure)}</p>
      <AccessRemedy code={download.failure.code} {onOpenSettings} {onOpenPage} />
    </div>
  {/if}
{/snippet}

<style>
  .download {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 0.75rem;
    min-width: 0;
  }

  .name {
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

  .repository {
    color: var(--text-muted);
    font-size: 0.8rem;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .status {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.35rem;
    margin: 0;
    color: var(--text-muted);
    font-size: 0.8rem;
    font-variant-numeric: tabular-nums;
  }

  .failed,
  .failure {
    color: var(--danger);
  }

  .buttons {
    display: flex;
    gap: 0.4rem;
  }

  .failure {
    margin: 0;
    font-size: 0.85rem;
  }
</style>
