<!--
  One download of My models: the file, its progress, its speed and the
  time it has left while it runs, or why it failed, and the buttons that
  pause, resume, retry or cancel it. Cancelling asks for no confirmation:
  what is lost is only a download, which can be asked again.
-->
<script lang="ts">
  import type { DownloadView } from '../api'
  import { i18n } from '../i18n'
  import { failureMessage } from '../models/failure'
  import { formatBytes, formatDuration, formatSpeed } from '../models/format'

  interface Props {
    download: DownloadView
    /** Its bytes per second, when it runs and that is known. */
    speed: number | null
    /** The seconds it has left, when it runs and that is known. */
    remaining: number | null
    onPause: () => void
    onResume: () => void
    onCancel: () => void
  }

  let { download, speed, remaining, onPause, onResume, onCancel }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const running = $derived(download.state === 'downloading')
</script>

<div class="download">
  <div class="title">
    <span class="name">{download.file}</span>
    <span class="repository">{download.repository}</span>
  </div>

  <progress max={download.sizeBytes} value={download.downloadedBytes} aria-label={download.file}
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
        <button type="button" class="button" aria-label={m.resumeNamed(download.file)} onclick={onResume}>
          {m.resume}
        </button>
      {:else if download.state === 'failed'}
        <button type="button" class="button" aria-label={m.retryNamed(download.file)} onclick={onResume}>
          {m.retry}
        </button>
      {:else}
        <button type="button" class="button" aria-label={m.pauseNamed(download.file)} onclick={onPause}>
          {m.pause}
        </button>
      {/if}
      <button type="button" class="button" aria-label={m.cancelNamed(download.file)} onclick={onCancel}>
        {i18n.m.models.cancel}
      </button>
    </div>
  </div>

  {#if download.failure !== null}
    <p class="failure">{failureMessage(download.failure)}</p>
  {/if}
</div>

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
