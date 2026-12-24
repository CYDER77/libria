<!--
  The My models tab: the buttons that import a GGUF file or a safetensors
  model's folder, the downloads not ended, and the models on this
  computer, each with its format, where it came from and the buttons that
  use or remove it, and what the one in use runs with. The model in use cannot be removed, nor one whose file
  or folder is gone be used. Removing asks for a confirmation,
  which the App shows.
-->
<script lang="ts">
  import type { LocalModelView } from '../api'
  import type { ModelState } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import { formatBytes } from '../models/format'
  import type { ModelsSession } from '../models/models.svelte'
  import DownloadRow from './DownloadRow.svelte'
  import ErrorBanner from './ErrorBanner.svelte'
  import ModelSettings from './ModelSettings.svelte'

  interface Props {
    models: ModelsSession
    /** The model loaded, or loading, which cannot be removed. */
    model: ModelState
    /** Whether a model can be loaded now. */
    canChooseModel: boolean
    /** Loads `model` and goes back to the conversations. */
    onUse: (model: LocalModelView) => void
    /** Asks to confirm the removal of `model`. */
    onRemove: (model: LocalModelView) => void
    /** Opens the page of a repository, by its name, on Hugging Face. */
    onOpenPage: (repository: string) => void
    onOpenSettings: () => void
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let {
    models,
    model,
    canChooseModel,
    onUse,
    onRemove,
    onOpenPage,
    onOpenSettings,
    onCopy,
  }: Props = $props()

  const m = $derived(i18n.m.models)
  const loadedPath = $derived(model.status === 'none' ? null : model.path)

  /** Where `entry` came from, and its licence when downloaded. */
  function origin(entry: LocalModelView): string[] {
    if (entry.origin.kind === 'imported') {
      // Windows separates folders with a backslash.
      const end = Math.max(entry.path.lastIndexOf('/'), entry.path.lastIndexOf('\\'))
      const folder = entry.path.slice(0, end) || entry.path.slice(0, 1)
      return [m.importedFrom(folder)]
    }
    const licence = entry.origin.licence
    return [
      m.downloadedFrom(entry.origin.repository),
      licence === null ? m.noLicence : m.licence(licence),
    ]
  }
</script>

<div class="mine">
  <div class="actions">
    <button type="button" class="button" onclick={() => models.importFile()}>{m.importFile}</button>
    <button type="button" class="button" onclick={() => models.importFolder()}>
      {m.importFolder}
    </button>
  </div>

  {#if models.failure !== null}
    <ErrorBanner failure={models.failure} onDismiss={() => models.dismissError()} {onCopy} />
  {/if}

  {#if models.downloads.length > 0}
    <section aria-labelledby="downloads-title">
      <h2 id="downloads-title">{m.downloadsTitle}</h2>
      <ul class="list">
        {#each models.downloads as download (`${download.repository}/${download.file}`)}
          <li class="row">
            <DownloadRow
              {download}
              speed={models.speedOf(download)}
              remaining={models.remainingOf(download)}
              onPause={() => models.pause(download)}
              onResume={() => models.resume(download)}
              onCancel={() => models.cancel(download)}
              onOpenPage={() => onOpenPage(download.repository)}
              {onOpenSettings}
            />
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <section aria-labelledby="local-title">
    <h2 id="local-title">{m.onThisComputer}</h2>
    {#if models.library.length === 0}
      <p class="empty">{m.noModels}</p>
    {:else}
      <ul class="list">
        {#each models.library as entry (entry.path)}
          {@const inUse = entry.path === loadedPath}
          <li class="row model">
            <div class="about">
              <div class="title">
                <span class="name">{entry.name}</span>
                <span class="badge">{m.formats[entry.format]}</span>
                {#if inUse}
                  <span class="badge good">{m.inUse}</span>
                {/if}
                {#if entry.missing}
                  <span class="badge danger">{m.missing}</span>
                {/if}
              </div>
              <p class="meta">
                <span>{formatBytes(entry.sizeBytes, i18n.locale)}</span>
                {#each origin(entry) as part (part)}
                  <span>· {part}</span>
                {/each}
              </p>
            </div>
            <div class="buttons">
              {#if !inUse}
                <button
                  type="button"
                  class="button primary"
                  aria-label={m.useNamed(entry.name)}
                  disabled={!canChooseModel || entry.missing}
                  onclick={() => onUse(entry)}
                >
                  {m.use}
                </button>
              {/if}
              <button
                type="button"
                class="button"
                aria-label={m.removeNamed(entry.name)}
                title={inUse ? m.inUseCannotRemove : undefined}
                disabled={inUse}
                onclick={() => onRemove(entry)}
              >
                {m.remove}
              </button>
            </div>
            {#if inUse && model.status === 'ready' && model.settings !== null}
              <ModelSettings settings={model.settings} />
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
</div>

<style>
  .mine {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 0.5rem;
  }

  h2 {
    margin: 0 0 0.5rem;
    color: var(--text-muted);
    font-size: 0.8rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }

  .list {
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    list-style: none;
  }

  .row {
    padding: 0.75rem 1rem;
  }

  .row + .row {
    border-top: 1px solid var(--border);
  }

  .model {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
  }

  .about {
    flex: 1;
    min-width: 0;
  }

  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  .name {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.85rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.35rem;
    margin: 0.15rem 0 0;
    color: var(--text-muted);
    font-size: 0.8rem;
    overflow-wrap: anywhere;
  }

  .buttons {
    display: flex;
    gap: 0.4rem;
  }

  .empty {
    margin: 0;
    color: var(--text-muted);
  }
</style>
