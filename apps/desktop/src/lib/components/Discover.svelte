<!--
  The Discover tab: the field that searches Hugging Face as the user
  types, the format the repositories must offer, and the repositories
  found (the most downloaded ones while the field is empty). Or the
  repository opened, to choose one of its models.
-->
<script lang="ts">
  import { onMount } from 'svelte'

  import type { FileChoice, ModelFormat, RemoteModelView } from '../api'
  import { i18n } from '../i18n'
  import type { CatalogueSearch } from '../models/catalogue.svelte'
  import type { ModelsSession } from '../models/models.svelte'
  import RepositoryRow from './RepositoryRow.svelte'
  import RepositoryView from './RepositoryView.svelte'

  interface Props {
    catalogue: CatalogueSearch
    models: ModelsSession
    /** Asks to accept the licence of `model`, then downloads `file`. */
    onDownload: (model: RemoteModelView, file: FileChoice) => void
    onOpenLink: (url: string) => void
    onOpenSettings: () => void
  }

  let { catalogue, models, onDownload, onOpenLink, onOpenSettings }: Props = $props()

  const m = $derived(i18n.m.models)

  /** The choices of the format filter: every format, then each one. */
  const FORMAT_CHOICES: (ModelFormat | null)[] = [null, 'gguf', 'safetensors']

  // Not an `$effect`: what `start` reads must not make it run again.
  onMount(() => {
    void catalogue.start()
    return () => catalogue.hide()
  })
</script>

{#if catalogue.opened !== null}
  {@const opened = catalogue.opened}
  <RepositoryView
    {opened}
    {models}
    onBack={() => catalogue.close()}
    onRetry={() => catalogue.retryFiles()}
    onOpenVersion={(version) => catalogue.open(version)}
    onDownload={(file) => onDownload(opened.model, file)}
    {onOpenLink}
    {onOpenSettings}
  />
{:else}
  <div class="discover">
    <input
      class="search"
      type="search"
      aria-label={m.search}
      placeholder={m.searchPlaceholder}
      value={catalogue.text}
      oninput={(event) => catalogue.type(event.currentTarget.value)}
    />

    <fieldset class="formats">
      <legend>{m.formatFilter}</legend>
      {#each FORMAT_CHOICES as format (format)}
        <label class="format" class:chosen={catalogue.format === format}>
          <input
            type="radio"
            name="format"
            checked={catalogue.format === format}
            onchange={() => catalogue.chooseFormat(format)}
          />
          {format === null ? m.allFormats : m.formats[format]}
        </label>
      {/each}
    </fieldset>

    {#if catalogue.searchedText !== null}
      <h2>
        {catalogue.searchedText === '' ? m.popular : m.results(catalogue.searchedText)}
      </h2>
    {/if}

    {#if catalogue.error !== null}
      <div class="problem">
        <p>{i18n.m.errors[catalogue.error]}</p>
        <button type="button" class="button" onclick={() => catalogue.retry()}>{m.tryAgain}</button>
      </div>
    {:else if catalogue.searchedText !== null && catalogue.results.length === 0 && !catalogue.searching}
      <p class="muted">{m.noResults(catalogue.searchedText)}</p>
    {/if}

    {#if catalogue.results.length > 0}
      <ul class="results">
        {#each catalogue.results as model (model.repository)}
          <li>
            <RepositoryRow {model} onOpen={() => catalogue.open(model)} />
          </li>
        {/each}
      </ul>
    {/if}

    {#if catalogue.searching}
      <p class="muted" role="status">
        <span class="spinner" aria-hidden="true"></span>
        {m.searching}
      </p>
    {:else if catalogue.canLoadMore}
      <button type="button" class="button more" onclick={() => catalogue.loadMore()}>
        {m.moreResults}
      </button>
    {/if}
  </div>
{/if}

<style>
  .discover {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .search {
    width: 100%;
    padding: 0.55rem 0.85rem;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    background: var(--surface);
    font-size: 0.95rem;
  }

  .formats {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem;
    margin: 0;
    padding: 0;
    border: none;
    font-size: 0.85rem;
  }

  .formats legend {
    float: left;
    margin-right: 0.35rem;
    padding: 0;
    color: var(--text-muted);
  }

  .format {
    position: relative;
    display: inline-flex;
    align-items: center;
    padding: 0.25rem 0.75rem;
    border: 1px solid var(--border-strong);
    border-radius: 999px;
    background: var(--surface);
    cursor: pointer;
  }

  .format.chosen {
    border-color: var(--accent);
    color: var(--accent);
    font-weight: 560;
  }

  .format:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  /* The pill is the control; the radio button only carries its meaning. */
  .format input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }

  h2 {
    margin: 0.25rem 0 0;
    color: var(--text-muted);
    font-size: 0.8rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    overflow-wrap: anywhere;
  }

  .results {
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    list-style: none;
  }

  li + li {
    border-top: 1px solid var(--border);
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

  .muted {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0;
    color: var(--text-muted);
    font-size: 0.875rem;
  }

  .more {
    align-self: center;
  }
</style>
