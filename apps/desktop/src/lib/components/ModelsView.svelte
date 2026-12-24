<!--
  The models screen, in place of the conversations: its two tabs, My
  models (the library and the downloads) and Discover (the Hugging Face
  catalogue), and the way back to the conversations. Loading a model and
  the confirmations are the App's, which owns the chat and the dialogs.
-->
<script lang="ts">
  import type { FileChoice, LocalModelView, RemoteModelView } from '../api'
  import type { ModelState } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import type { CatalogueSearch } from '../models/catalogue.svelte'
  import type { ModelsSession, ModelsTab } from '../models/models.svelte'
  import Discover from './Discover.svelte'
  import MyModels from './MyModels.svelte'

  interface Props {
    models: ModelsSession
    catalogue: CatalogueSearch
    /** The tab shown. */
    tab: ModelsTab
    /** The model loaded, or loading. */
    model: ModelState
    /** Whether a model can be loaded now. */
    canChooseModel: boolean
    onTab: (tab: ModelsTab) => void
    /** Goes back to the conversations. */
    onBack: () => void
    onUse: (model: LocalModelView) => void
    onRemove: (model: LocalModelView) => void
    onDownload: (model: RemoteModelView, file: FileChoice) => void
    onOpenLink: (url: string) => void
    /** Opens the page of a repository, by its name, on Hugging Face. */
    onOpenPage: (repository: string) => void
    onOpenSettings: () => void
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let {
    models,
    catalogue,
    tab,
    model,
    canChooseModel,
    onTab,
    onBack,
    onUse,
    onRemove,
    onDownload,
    onOpenLink,
    onOpenPage,
    onOpenSettings,
    onCopy,
  }: Props = $props()

  const m = $derived(i18n.m.models)
  const tabs: readonly ModelsTab[] = ['mine', 'discover']
</script>

<section class="models" aria-labelledby="models-title">
  <div class="column">
    <button type="button" class="link back" onclick={onBack}>
      <span aria-hidden="true">←</span>
      {m.back}
    </button>
    <h1 id="models-title">{m.title}</h1>

    <div class="tabs" role="tablist" aria-labelledby="models-title">
      {#each tabs as name (name)}
        <button
          type="button"
          role="tab"
          id="models-tab-{name}"
          aria-selected={tab === name}
          aria-controls="models-panel"
          onclick={() => onTab(name)}
        >
          {name === 'mine' ? m.mine : m.discover}
        </button>
      {/each}
    </div>

    <div class="panel" id="models-panel" role="tabpanel" aria-labelledby="models-tab-{tab}">
      {#if tab === 'mine'}
        <MyModels
          {models}
          {model}
          {canChooseModel}
          {onUse}
          {onRemove}
          {onOpenPage}
          {onOpenSettings}
          {onCopy}
        />
      {:else}
        <Discover {catalogue} {models} {onDownload} {onOpenLink} {onOpenSettings} />
      {/if}
    </div>
  </div>
</section>

<style>
  .models {
    min-height: 0;
    overflow-y: auto;
  }

  .column {
    width: 100%;
    max-width: var(--column);
    margin: 0 auto;
    padding: 1.25rem 1.5rem 3rem;
  }

  .back {
    font-size: 0.875rem;
    text-decoration: none;
  }

  h1 {
    margin: 0.5rem 0 0.75rem;
    font-size: 1.5rem;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .tabs {
    display: flex;
    gap: 0.25rem;
    margin-bottom: 1.25rem;
    border-bottom: 1px solid var(--border);
  }

  [role='tab'] {
    margin-bottom: -1px;
    padding: 0.45rem 0.9rem;
    border: none;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--text-muted);
    font-size: 0.9rem;
    font-weight: 560;
    cursor: pointer;
  }

  [role='tab']:hover {
    color: var(--text);
  }

  [role='tab'][aria-selected='true'] {
    border-bottom-color: var(--accent);
    color: var(--text);
  }
</style>
