<!--
  The thin bar at the top: the app's name, the model in use with a button
  to change it, and the language switch.
-->
<script lang="ts">
  import type { ModelState } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import LanguageSwitch from './LanguageSwitch.svelte'

  interface Props {
    /** Where the model stands, shown next to the app's name. */
    model: ModelState
    /** Whether to show the model: not while the empty state shows it. */
    showModel: boolean
    /** Whether another model can be chosen now. */
    canChooseModel: boolean
    /** Asks for a model file and loads it. */
    onChooseModel: () => void
  }

  let { model, showModel, canChooseModel, onChooseModel }: Props = $props()
</script>

<header class="top">
  <span class="brand">{i18n.m.app.name}</span>

  <div class="model">
    {#if showModel}
      {#if model.status === 'ready'}
        <span class="ready-mark" aria-hidden="true"></span>
        <span class="model-name" title={model.file}>{model.file}</span>
      {:else if model.status === 'loading'}
        <span class="spinner" aria-hidden="true"></span>
        <span class="model-name" role="status">{i18n.m.model.loading(model.file)}</span>
      {:else}
        <span class="model-name muted">{i18n.m.model.none}</span>
      {/if}
      <button type="button" class="quiet" disabled={!canChooseModel} onclick={onChooseModel}>
        {model.status === 'none' ? i18n.m.model.choose : i18n.m.model.change}
      </button>
    {/if}
  </div>

  <LanguageSwitch />
</header>

<style>
  .top {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    min-height: 3.25rem;
    padding: 0.5rem 1.25rem;
    border-bottom: 1px solid var(--border);
  }

  .brand {
    font-weight: 650;
    letter-spacing: 0.01em;
  }

  .model {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
    color: var(--text-muted);
    font-size: 0.875rem;
  }

  .model-name {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .muted {
    font-family: var(--font-ui);
  }

  .ready-mark {
    flex: none;
    width: 0.45rem;
    height: 0.45rem;
    border-radius: 50%;
    background: var(--accent);
  }

  .quiet {
    flex: none;
    padding: 0.2rem 0.65rem;
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: none;
    color: var(--text);
    font-size: 0.8rem;
    cursor: pointer;
  }

  .quiet:hover:not(:disabled) {
    border-color: var(--border-strong);
    background: var(--surface-sunken);
  }

  .quiet:disabled {
    color: var(--text-muted);
    cursor: default;
  }
</style>
