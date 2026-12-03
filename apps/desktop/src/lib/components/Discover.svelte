<!--
  The Discover tab: the field that searches Hugging Face as the user
  types, and the repositories found (the most downloaded ones while the
  field is empty), each with its author, its downloads and its licence; or
  the repository opened, to choose one of its files.
-->
<script lang="ts">
  import { onMount } from 'svelte'

  import type { FileChoice, RemoteModelView } from '../api'
  import { i18n } from '../i18n'
  import type { CatalogueSearch } from '../models/catalogue.svelte'
  import { formatCount } from '../models/format'
  import type { ModelsSession } from '../models/models.svelte'
  import RepositoryView from './RepositoryView.svelte'

  interface Props {
    catalogue: CatalogueSearch
    models: ModelsSession
    /** Asks to accept the licence of `model`, then downloads `file`. */
    onDownload: (model: RemoteModelView, file: FileChoice) => void
    onOpenLink: (url: string) => void
  }

  let { catalogue, models, onDownload, onOpenLink }: Props = $props()

  const m = $derived(i18n.m.models)

  // Not an `$effect`: what `start` reads must not make it run again.
  onMount(() => {
    void catalogue.start()
  })
</script>

{#if catalogue.opened !== null}
  {@const opened = catalogue.opened}
  <RepositoryView
    {opened}
    {models}
    onBack={() => catalogue.close()}
    onRetry={() => catalogue.retryFiles()}
    onDownload={(file) => onDownload(opened.model, file)}
    {onOpenLink}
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
            <button type="button" class="result" onclick={() => catalogue.open(model)}>
              <span class="title">
                <span class="name">{model.repository}</span>
                {#if model.gated}
                  <span class="badge warning" title={m.gatedHint}>{m.gated}</span>
                {/if}
              </span>
              <span class="meta">
                <span>{m.by(model.author)}</span>
                <span>· {m.downloads(formatCount(model.downloads, i18n.locale))}</span>
                <span>· {model.licence ?? m.noLicence}</span>
              </span>
            </button>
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

  .result {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    width: 100%;
    padding: 0.65rem 1rem;
    border: none;
    background: none;
    text-align: left;
    cursor: pointer;
  }

  .result:hover {
    background: var(--surface-sunken);
  }

  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }

  .name {
    font-weight: 560;
    overflow-wrap: anywhere;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.35rem;
    color: var(--text-muted);
    font-size: 0.8rem;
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
